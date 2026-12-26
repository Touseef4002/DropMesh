#[cfg(target_os = "android")]
mod android;
mod nearby;
mod peer;

pub use peer::{Action, fingerprint, transfer};
mod transfer;
mod upload;

pub use nearby::nearby;
pub use transfer::Offer;

use std::{
    io,
    net::{SocketAddrV4, TcpListener},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, Method, StatusCode as Status, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post, put},
};
use axum_server::tls_rustls::RustlsConfig;
use futures_util::stream::try_unfold;
use tokio::{sync::Mutex, task::spawn_blocking};
use transfer::{CHUNK, Manifest, byte_range};
use upload::Upload;

pub trait HostUi: Send + Sync + 'static {
    fn ready(&self, origin: &str, invite: &str);
    fn approve(&self, prompt: &str) -> bool;
    fn pairing(&self, _code: &str) {}
    fn connected(&self) {}
    fn confirmed(&self) {}
    fn progress(&self, _verified: u64, _size: u64) {}
    fn cancelled(&self) {}
    fn failed(&self) {}
    fn saved(&self, destination: &std::path::Path);
}

type Host = Arc<Session>;

struct Session {
    ui: Arc<dyn HostUi>,
    handle: axum_server::Handle<std::net::SocketAddr>,
    origin: String,
    invite: String,
    expires: Instant,
    attempts: AtomicU8,
    advertisement: std::sync::Mutex<Option<nearby::Nearby>>,
    cookie: String,
    connected: AtomicBool,
    offer: Offer,
    destination: PathBuf,
    upload: Arc<Mutex<Upload>>,
}

fn secret() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    format!("{:032x}", u128::from_le_bytes(bytes))
}

async fn approve(host: &Host, prompt: String) -> Result<(), Status> {
    ask(host.ui.clone(), prompt).await
}

async fn ask(ui: Arc<dyn HostUi>, prompt: String) -> Result<(), Status> {
    let (send, reply) = tokio::sync::oneshot::channel();
    // A pending user decision must not hold the runtime open on shutdown.
    std::thread::spawn(move || {
        let _ = send.send(ui.approve(&prompt));
    });
    if reply.await.unwrap_or(false) {
        Ok(())
    } else {
        Err(Status::FORBIDDEN)
    }
}

fn withdraw(host: &Session) {
    let registration = host.advertisement.lock().unwrap().take();
    drop(registration);
}

async fn join(State(host): State<Host>, body: String) -> Result<impl IntoResponse, Status> {
    if Instant::now() >= host.expires || host.attempts.load(Ordering::Relaxed) == 0 {
        return Err(Status::GONE);
    }
    let (invite, code) = body.split_once(':').ok_or(Status::BAD_REQUEST)?;
    if invite != host.invite || code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        if host
            .attempts
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            == Ok(1)
        {
            withdraw(&host);
        }
        return Err(Status::FORBIDDEN);
    }
    if host.attempts.swap(0, Ordering::Relaxed) == 0 {
        return Err(Status::GONE);
    }
    withdraw(&host);
    approve(&host, format!("Pair browser showing {code}?")).await?;
    if Instant::now() >= host.expires {
        return Err(Status::GONE);
    }
    host.connected.store(true, Ordering::Release);
    host.ui.connected();
    Ok([(
        header::SET_COOKIE,
        format!("{}; Path=/; Secure; HttpOnly; SameSite=Strict", host.cookie),
    )])
}

async fn guard(State(host): State<Host>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    if req.method() != Method::GET
        && req.method() != Method::HEAD
        && !headers
            .get(header::ORIGIN)
            .is_some_and(|v| v == host.origin.as_str())
    {
        return Status::FORBIDDEN.into_response();
    }
    if req.uri().path().starts_with("/api/") {
        let valid = headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').any(|c| c.trim() == host.cookie));
        if !valid || !host.connected.load(Ordering::Acquire) {
            return Status::UNAUTHORIZED.into_response();
        }
    }
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(header::CONTENT_SECURITY_POLICY, "default-src 'self'; font-src data:; img-src data:; script-src 'self' 'wasm-unsafe-eval'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'".parse().unwrap());
    response
}

async fn receive(
    State(host): State<Host>,
    Json(manifest): Json<Manifest>,
) -> Result<Response, Status> {
    if !manifest.valid() {
        return Err(Status::BAD_REQUEST);
    }
    let mut upload = host
        .upload
        .clone()
        .try_lock_owned()
        .map_err(|_| Status::CONFLICT)?;
    let confirm = host
        .destination
        .try_exists()
        .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
    let action = if confirm {
        "Confirm previously saved"
    } else {
        "Receive"
    };
    approve(
        &host,
        format!("{action} {:?} ({} bytes)?", manifest.name, manifest.size),
    )
    .await?;
    spawn_blocking(move || {
        if confirm {
            upload
                .confirm_saved(&manifest)
                .inspect_err(|_| host.ui.failed())?;
            host.ui.confirmed();
            return Ok(Status::OK.into_response());
        }
        let plan = upload.begin(manifest).inspect_err(|_| host.ui.failed())?;
        if plan.missing.is_empty() {
            host.ui.saved(&host.destination);
            return Ok(Status::CREATED.into_response());
        }
        let (verified, size) = upload.progress()?;
        host.ui.progress(verified, size);
        Ok((Status::ACCEPTED, Json(plan)).into_response())
    })
    .await
    .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
}

async fn cancel(State(host): State<Host>, headers: HeaderMap) -> Result<Status, Status> {
    let mut upload = host
        .upload
        .clone()
        .try_lock_owned()
        .map_err(|_| Status::CONFLICT)?;
    if host
        .destination
        .try_exists()
        .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
    {
        return Err(Status::CONFLICT);
    }
    if let Some(id) = headers.get("x-transfer-id") {
        if !upload.authorized(id.to_str().map_err(|_| Status::BAD_REQUEST)?) {
            return Err(Status::FORBIDDEN);
        }
    } else {
        approve(&host, "Discard the previous incomplete upload?".into()).await?;
    }
    spawn_blocking(move || upload.clear())
        .await
        .map_err(|_| Status::INTERNAL_SERVER_ERROR)??;
    host.ui.cancelled();
    Ok(Status::NO_CONTENT)
}

async fn chunk(
    State(host): State<Host>,
    Path(offset): Path<u64>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Status> {
    let field = |key: &str| {
        headers
            .get(key)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
            .ok_or(Status::BAD_REQUEST)
    };
    let hash = field("x-blake3")?;
    let id = field("x-transfer-id")?;
    let mut upload = host
        .upload
        .clone()
        .try_lock_owned()
        .map_err(|_| Status::CONFLICT)?;
    if !upload.authorized(&id) {
        return Err(Status::FORBIDDEN);
    }
    let body = to_bytes(body, CHUNK)
        .await
        .map_err(|_| Status::PAYLOAD_TOO_LARGE)?;
    spawn_blocking(move || {
        if !upload
            .append(&id, offset, &hash, &body)
            .inspect_err(|_| host.ui.failed())?
        {
            let (verified, size) = upload.progress()?;
            host.ui.progress(verified, size);
            return Ok((
                Status::ACCEPTED,
                [("x-expires", upload.expires()?.to_string())],
            )
                .into_response());
        }
        host.ui.saved(&host.destination);
        Ok(Status::CREATED.into_response())
    })
    .await
    .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
}

async fn get_chunk(State(host): State<Host>, Path(offset): Path<u64>) -> Result<Response, Status> {
    let bytes = spawn_blocking(move || host.offer.chunk(offset))
        .await
        .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
        .map_err(|_| Status::RANGE_NOT_SATISFIABLE)?;
    Ok(([("x-blake3", blake3::hash(&bytes).to_string())], bytes).into_response())
}

async fn download(State(host): State<Host>, headers: HeaderMap) -> Result<Response, Status> {
    let offer = &host.offer;
    let size = offer.manifest.size;
    let etag = format!("\"{}\"", offer.manifest.digest);
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"dropmesh.bin\"",
        )
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, &etag);
    let (offset, length) = if let Some(range) = headers.get(header::RANGE)
        && headers
            .get(header::IF_RANGE)
            .is_none_or(|v| v == etag.as_str())
    {
        let Some((first, last)) = range.to_str().ok().and_then(|s| byte_range(s, size)) else {
            return Ok(response
                .status(Status::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Body::empty())
                .unwrap());
        };
        response = response.status(Status::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {first}-{last}/{size}"),
        );
        (first, last - first + 1)
    } else {
        (0, size)
    };
    let stream = try_unfold((host, offset, length), |(host, offset, left)| async move {
        if left == 0 {
            return Ok::<_, io::Error>(None);
        }
        let (host, bytes) = spawn_blocking(move || {
            let bytes = host.offer.read_at(offset, left)?;
            Ok::<_, io::Error>((host, bytes))
        })
        .await??;
        let n = bytes.len() as u64;
        Ok(Some((bytes, (host, offset + n, left - n))))
    });
    Ok(response
        .header(header::CONTENT_LENGTH, length)
        .body(Body::from_stream(stream))
        .unwrap())
}

fn app(host: Host) -> Router {
    let js = |source: &'static str| ([(header::CONTENT_TYPE, "text/javascript")], source);
    Router::new()
        .route("/", get(|| async { Html(include_str!("../web/index.html")) }))
        .route("/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css")], concat!(include_str!("../web/font.css"), include_str!("../web/style.css"))) }))
        .route("/OFL.txt", get(|| async { include_str!("../web/OFL.txt") }))
        .route("/app.js", get(move || async move { js(include_str!("../web/app.js")) }))
        .route("/worker.js", get(move || async move { js(include_str!("../web/worker.js")) }))
        .route("/blake3.js", get(move || async move { js(include_str!("../node_modules/hash-wasm/dist/blake3.umd.min.js")) }))
        .route("/license", get(|| async { include_str!("../node_modules/hash-wasm/LICENSE") }))
        .route("/join", post(join))
        .route("/api/offer", get(|State(host): State<Host>| async move { Json(&host.offer.manifest).into_response() }).post(receive).delete(cancel))
        .route("/api/download", get(download))
        .route("/api/disconnect", post(|State(host): State<Host>| async move {
            host.connected.store(false, Ordering::Release);
            host.handle.graceful_shutdown(Some(Duration::from_millis(100)));
            ([(header::SET_COOKIE, "__Host-dropmesh=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict")], Status::NO_CONTENT)
        }))
        .layer(DefaultBodyLimit::max(2048))
        .route("/api/chunk/{offset}", put(chunk).get(get_chunk))
        .layer(middleware::from_fn_with_state(host.clone(), guard))
        .with_state(host)
}

pub async fn serve(
    address: SocketAddrV4,
    tls: RustlsConfig,
    offer: Offer,
    destination: PathBuf,
    handle: axum_server::Handle<std::net::SocketAddr>,
    ui: impl HostUi,
) -> io::Result<()> {
    if !(address.ip().is_private() || address.ip().is_loopback()) || address.port() == 443 {
        return Err(io::Error::other(
            "Use a private or loopback IPv4 address and a non-default port",
        ));
    }
    if !destination.parent().is_some_and(|dir| dir.is_dir()) {
        return Err(io::Error::other(
            "Choose a new output file in an existing local directory",
        ));
    }
    let upload = Arc::new(Mutex::new(Upload::open(destination.clone())?));
    let listener = TcpListener::bind(address)?;
    let endpoint = SocketAddrV4::new(*address.ip(), listener.local_addr()?.port());
    let origin = format!("https://{endpoint}");
    // Discovery is optional. An unavailable multicast socket must not block manual pairing.
    let advertisement = nearby::Nearby::advertise(endpoint).ok();
    let host = Arc::new(Session {
        ui: Arc::new(ui),
        handle: handle.clone(),
        origin,
        invite: secret(),
        expires: Instant::now() + Duration::from_secs(120),
        attempts: AtomicU8::new(5),
        advertisement: std::sync::Mutex::new(advertisement),
        cookie: format!("__Host-dropmesh={}", secret()),
        connected: AtomicBool::new(false),
        offer,
        destination,
        upload,
    });
    let host_expiry = host.expires;
    let pending = Arc::downgrade(&host);
    tokio::spawn(async move {
        tokio::time::sleep_until(host_expiry.into()).await;
        if let Some(session) = pending.upgrade() {
            withdraw(&session);
        }
    });
    let checkpoints = Arc::downgrade(&host.upload);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let Some(upload) = checkpoints.upgrade() else {
                break;
            };
            if let Ok(mut store) = upload.try_lock_owned() {
                let _ = spawn_blocking(move || store.expire()).await;
            }
        }
    });
    host.ui.ready(&host.origin, &host.invite);
    axum_server::from_tcp_rustls(listener, tls)?
        .handle(handle)
        .serve(app(host).into_make_service())
        .await
}
