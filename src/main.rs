use std::{env, io, net::SocketAddrV4, path::Path};

use axum_server::tls_rustls::RustlsConfig;
use dropmesh::{HostUi, Offer, serve};

struct Terminal;

impl HostUi for Terminal {
    fn ready(&self, origin: &str, invite: &str) {
        println!("Open {origin} then enter this one-use invitation within two minutes:");
        println!("{invite}");
        println!("Press Ctrl+C to end sharing.");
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
    let [address, cert, key, source, output] = args.as_slice() else {
        return Err("Usage: dropmesh IP:PORT CERT.pem KEY.pem OFFER_FILE RECEIVE_AS".into());
    };
    let address: SocketAddrV4 = address.to_str().ok_or("Invalid IP")?.parse()?;
    let destination = env::current_dir()?.join(output);
    let directory = destination
        .parent()
        .ok_or("Missing destination directory")?;
    let tls = RustlsConfig::from_pem_file(cert, key).await?;
    let offer = Offer::prepare(source.as_ref(), directory)?;
    let server = serve(
        address,
        tls,
        offer,
        destination,
        Default::default(),
        Terminal,
    );
    tokio::select! {
        result = server => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}
