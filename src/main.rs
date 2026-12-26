use std::{env, io, net::SocketAddrV4, path::Path};

use axum_server::tls_rustls::RustlsConfig;
use dropmesh::{HostUi, Offer, serve};

#[cfg(windows)]
mod desktop;

use tokio_rustls::rustls::pki_types::{CertificateDer, pem::PemObject};

struct Terminal(String);

impl HostUi for Terminal {
    fn ready(&self, origin: &str, invite: &str) {
        println!("Open {origin} then enter this one-use invitation within two minutes:");
        println!("{invite}");
        println!("Host fingerprint {}. Press Ctrl+C to end sharing.", self.0);
    }

    fn approve(&self, prompt: &str) -> bool {
        println!("{prompt} Type yes to approve.");
        let mut answer = String::new();
        io::stdin().read_line(&mut answer).is_ok() && answer.trim() == "yes"
    }

    fn saved(&self, destination: &Path) {
        println!("Saved and verified {destination:?}");
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if let [mode, local] = args.as_slice()
        && mode == "--nearby"
    {
        for address in dropmesh::nearby(local.to_str().ok_or("Invalid IP")?.parse()?)? {
            println!("{address}");
        }
        return Ok(());
    }
    #[cfg(windows)]
    if let [mode, address, direction, file] = args.as_slice()
        && mode == "--join"
    {
        let address = address.to_str().ok_or("Invalid endpoint")?.parse()?;
        let path = env::current_dir()?.join(file);
        let mut invite = String::new();
        io::stdin().read_line(&mut invite)?;
        let action = match direction.to_str() {
            Some("receive") => dropmesh::Action::Receive(path),
            Some("send") => dropmesh::Action::Send(Offer::prepare(&path, &env::temp_dir())?),
            _ => return Err("Choose send or receive".into()),
        };
        let (stop, closed) = tokio::sync::oneshot::channel();
        let ui = desktop::Desktop::new(String::new(), move || {
            let _ = stop.send(());
        });
        tokio::select! {
            result = dropmesh::transfer(address, invite.trim(), action, ui) => result?,
            _ = closed => return Err("Stopped".into()),
        }
        println!("complete");
        return Ok(());
    }
    let desktop = cfg!(windows) && args.first().is_some_and(|s| s == "--desktop");
    let [address, cert, key, source, output] = &args[usize::from(desktop)..] else {
        return Err("Usage: dropmesh IP:PORT CERT.pem KEY.pem OFFER_FILE RECEIVE_AS".into());
    };
    let address: SocketAddrV4 = address.to_str().ok_or("Invalid IP")?.parse()?;
    let destination = env::current_dir()?.join(output);
    let directory = destination
        .parent()
        .ok_or("Missing destination directory")?;
    let pem = std::fs::read(cert)?;
    let fingerprint = dropmesh::fingerprint(&CertificateDer::from_pem_slice(&pem)?);
    let tls = RustlsConfig::from_pem(pem, std::fs::read(key)?).await?;
    let offer = Offer::prepare(source.as_ref(), directory)?;
    #[cfg(windows)]
    if desktop {
        let handle = axum_server::Handle::new();
        let stop = handle.clone();
        let ui = desktop::Desktop::new(fingerprint, move || stop.shutdown());
        return Ok(serve(address, tls, offer, destination, handle, ui).await?);
    }
    let server = serve(
        address,
        tls,
        offer,
        destination,
        Default::default(),
        Terminal(fingerprint),
    );
    tokio::select! {
        result = server => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}
