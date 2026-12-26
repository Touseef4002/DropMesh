use std::{
    io,
    net::SocketAddrV4,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};

use axum::{
    body::{Body, Bytes, to_bytes},
    http::{HeaderMap, Request, StatusCode as Status, header},
};
use hyper::client::conn::http1::{self, SendRequest};
use hyper_util::rt::TokioIo;
use tokio::{net::TcpStream, time::timeout};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        self, ClientConfig, DigitallySignedStruct, SignatureScheme,
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::{verify_tls12_signature, verify_tls13_signature},
        pki_types::{CertificateDer, ServerName, UnixTime},
    },
};

use crate::{
    HostUi, Offer, Upload, ask,
    transfer::{CHUNK, Manifest},
    upload::Plan,
};

// Use the same ring provider as the host on Windows and Android.
#[allow(deprecated)]
fn default_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub enum Action {
    Send(Offer),
    Receive(PathBuf),
}

pub fn fingerprint(der: &[u8]) -> String {
    let hash = blake3::hash(der).to_string();
    format!(
        "{} {} {} {} {} {}",
        &hash[..4],
        &hash[4..8],
        &hash[8..12],
        &hash[12..16],
        &hash[16..20],
        &hash[20..24]
    )
}

// Reject the probe handshake. Only the subsequent connection may use the approved leaf.
#[derive(Debug, Default)]
struct Pin {
    observed: OnceLock<CertificateDer<'static>>,
    approved: Option<CertificateDer<'static>>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if self
            .approved
            .as_ref()
            .is_some_and(|cert| cert.as_ref() == leaf.as_ref())
        {
            return Ok(ServerCertVerified::assertion());
        }
        let _ = self.observed.set(leaf.clone().into_owned());
        Err(rustls::Error::General(
            "Unconfirmed host certificate".into(),
        ))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            sig,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            sig,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

async fn connect(
    addr: SocketAddrV4,
    pin: Arc<Pin>,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let tls = ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(pin)
        .with_no_client_auth();
    Ok(timeout(Duration::from_secs(10), async {
        let stream = TcpStream::connect(addr).await?;
        TlsConnector::from(Arc::new(tls))
            .connect(ServerName::from(*addr.ip()), stream)
            .await
    })
    .await??)
}

struct Peer {
    http: SendRequest<Body>,
    addr: SocketAddrV4,
    cookie: String,
}

fn storage(status: Status) -> io::Error {
    io::Error::other(format!("Transfer failed ({status})"))
}

impl Peer {
    async fn request(
        &mut self,
        mut req: Request<Body>,
        limit: usize,
    ) -> Result<(Status, HeaderMap, Bytes)> {
        let headers = req.headers_mut();
        headers.insert(header::HOST, self.addr.to_string().parse()?);
        headers.insert(header::ORIGIN, format!("https://{}", self.addr).parse()?);
        if !self.cookie.is_empty() {
            headers.insert(header::COOKIE, self.cookie.parse()?);
        }
        timeout(Duration::from_secs(120), async {
            let (parts, body) = self.http.send_request(req).await?.into_parts();
            if !parts.status.is_success() {
                return Err(storage(parts.status).into());
            }
            let bytes = to_bytes(Body::new(body), limit).await?;
            Ok((parts.status, parts.headers, bytes))
        })
        .await?
    }

    async fn receive(&mut self, path: PathBuf, ui: Arc<dyn HostUi>) -> Result<()> {
        let (status, _, json) = self
            .request(Request::get("/api/offer").body(Body::empty())?, 2048)
            .await?;
        let manifest: Manifest = serde_json::from_slice(&json)?;
        if status != Status::OK || !manifest.valid() {
            return Err("Invalid offer".into());
        }
        let size = manifest.size;
        ask(
            ui.clone(),
            format!("Receive {:?} ({size} bytes)?", manifest.name),
        )
        .await
        .map_err(storage)?;
        let mut upload = Upload::open(path.clone())?;
        if path.try_exists()? {
            upload.confirm_saved(&manifest).map_err(storage)?;
        } else {
            let plan = upload.begin(manifest).map_err(storage)?;
            for offset in plan.missing {
                let (status, headers, bytes) = self
                    .request(
                        Request::get(format!("/api/chunk/{offset}")).body(Body::empty())?,
                        CHUNK,
                    )
                    .await?;
                if status != Status::OK {
                    return Err("Missing chunk".into());
                }
                let hash = headers.get("x-blake3").ok_or("Missing digest")?.to_str()?;
                let complete = upload
                    .append(&plan.id, offset, hash, &bytes)
                    .map_err(storage)?;
                ui.progress(
                    if complete {
                        size
                    } else {
                        upload.progress().map_err(storage)?.0
                    },
                    size,
                );
            }
        }
        ui.saved(&path);
        Ok(())
    }

    async fn send(&mut self, offer: Offer, ui: Arc<dyn HostUi>) -> Result<()> {
        let size = offer.manifest.size;
        let req = Request::post("/api/offer")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&offer.manifest)?))?;
        let (status, _, json) = self.request(req, 4096).await?;
        if matches!(status, Status::OK | Status::CREATED) {
            return Ok(());
        }
        let plan: Plan = serde_json::from_slice(&json)?;
        if status != Status::ACCEPTED
            || plan.missing.is_empty()
            || plan.missing.windows(2).any(|w| w[0] >= w[1])
            || plan
                .missing
                .iter()
                .any(|&n| n >= size.max(1) || !n.is_multiple_of(CHUNK as u64))
            || !token(&plan.id)
        {
            return Err("Invalid transfer plan".into());
        }
        let mut verified = size
            - plan
                .missing
                .iter()
                .map(|offset| (size - offset).min(CHUNK as u64))
                .sum::<u64>();
        for offset in plan.missing {
            let chunk = offer.chunk(offset)?;
            verified += chunk.len() as u64;
            let req = Request::put(format!("/api/chunk/{offset}"))
                .header("x-transfer-id", &plan.id)
                .header("x-blake3", blake3::hash(&chunk).to_string())
                .body(Body::from(chunk))?;
            let (status, _, _) = self.request(req, 0).await?;
            if status
                != if verified == size {
                    Status::CREATED
                } else {
                    Status::ACCEPTED
                }
            {
                return Err("Unexpected chunk confirmation".into());
            }
            ui.progress(verified, size);
        }
        Ok(())
    }
}

fn token(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub async fn transfer(
    addr: SocketAddrV4,
    invite: &str,
    action: Action,
    ui: impl HostUi,
) -> Result<()> {
    if !(addr.ip().is_private() || addr.ip().is_loopback())
        || matches!(addr.port(), 0 | 443)
        || !token(invite)
    {
        return Err("Invalid local endpoint or invitation".into());
    }
    let ui = Arc::new(ui);
    let probe = Arc::new(Pin::default());
    let _ = connect(addr, probe.clone()).await;
    let leaf = probe.observed.get().ok_or("Cannot read host certificate")?;
    ask(
        ui.clone(),
        format!("Match host fingerprint {}", fingerprint(leaf)),
    )
    .await
    .map_err(storage)?;
    let tls = connect(
        addr,
        Arc::new(Pin {
            approved: Some(leaf.clone()),
            ..Pin::default()
        }),
    )
    .await?;
    let (http, conn) = http1::handshake(TokioIo::new(tls)).await?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let mut peer = Peer {
        http,
        addr,
        cookie: String::new(),
    };
    let code = format!(
        "{:06}",
        getrandom::u32().map_err(io::Error::other)? % 1_000_000
    );
    ui.pairing(&code);
    let req = Request::post("/join").body(Body::from(format!("{invite}:{code}")))?;
    let (status, headers, _) = peer.request(req, 0).await?;
    let cookie = headers
        .get(header::SET_COOKIE)
        .ok_or("Missing session")?
        .to_str()?
        .split(';')
        .next()
        .unwrap();
    if status != Status::OK || !cookie.strip_prefix("__Host-dropmesh=").is_some_and(token) {
        return Err("Invalid session".into());
    }
    peer.cookie = cookie.to_owned();
    ui.connected();
    let result = match action {
        Action::Receive(path) => peer.receive(path, ui).await,
        Action::Send(offer) => peer.send(offer, ui).await,
    };
    let _ = timeout(
        Duration::from_secs(2),
        peer.request(Request::post("/api/disconnect").body(Body::empty())?, 0),
    )
    .await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_confirmed_leaf_is_accepted() {
        let pin = Pin {
            approved: Some(CertificateDer::from(vec![1, 2, 3])),
            ..Pin::default()
        };
        let verify = |pin: &Pin, der: Vec<u8>| {
            pin.verify_server_cert(
                &CertificateDer::from(der),
                &[],
                &ServerName::from(std::net::Ipv4Addr::LOCALHOST),
                &[],
                UnixTime::now(),
            )
        };
        assert!(verify(&Pin::default(), vec![1, 2, 3]).is_err());
        assert!(verify(&pin, vec![1, 2, 3]).is_ok());
        assert!(verify(&pin, vec![1, 2, 4]).is_err());
    }
}
