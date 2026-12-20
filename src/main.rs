mod transfer;

use std::{
    env, io,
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
use tempfile::NamedTempFile;
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    sync::Mutex,
    task::spawn_blocking,
};
use tokio_util::io::ReaderStream;
use transfer::{CHUNK, Manifest, Offer, Upload, byte_range};

type Host = Arc<Session>;

struct Session {
    handle: axum_server::Handle<std::net::SocketAddr>,
    origin: String,
    invite: String,
    expires: Instant,
    attempts: AtomicU8,
    cookie: String,
    connected: AtomicBool,
    offer: Offer,
    destination: PathBuf,
    upload: Mutex<Option<Upload>>,
}

fn secret() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    format!("{:032x}", u128::from_le_bytes(bytes))
}

async fn approve(prompt: String) -> Result<(), Status> {
    let (send, reply) = tokio::sync::oneshot::channel();
    // Waiting for terminal input must not hold the runtime open on shutdown.
    std::thread::spawn(move || {
        println!("{prompt} Type yes to approve.");
        let mut answer = String::new();
        let _ = send.send(io::stdin().read_line(&mut answer).is_ok() && answer.trim() == "yes");
    });
    if reply.await.unwrap_or(false) {
        Ok(())
    } else {
        Err(Status::FORBIDDEN)
    }
}

async fn join(State(host): State<Host>, body: String) -> Result<impl IntoResponse, Status> {
    if Instant::now() >= host.expires || host.attempts.load(Ordering::Relaxed) == 0 {
        return Err(Status::GONE);
    }
    let (invite, code) = body.split_once(':').ok_or(Status::BAD_REQUEST)?;
    if invite != host.invite || code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        let _ = host
            .attempts
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
        return Err(Status::FORBIDDEN);
    }
    if host.attempts.swap(0, Ordering::Relaxed) == 0 {
        return Err(Status::GONE);
    }
    approve(format!("Pair browser showing {code}?")).await?;
    if Instant::now() >= host.expires {
        return Err(Status::GONE);
    }
    host.connected.store(true, Ordering::Release);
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
) -> Result<Status, Status> {
    if !manifest.valid() {
        return Err(Status::BAD_REQUEST);
    }
    let mut slot = host.upload.try_lock().map_err(|_| Status::CONFLICT)?;
    if host.destination.exists() {
        return Err(Status::CONFLICT);
    }
    approve(format!(
        "Receive {:?} ({} bytes) as {:?}?",
        manifest.name, manifest.size, host.destination
    ))
    .await?;
    let staged = NamedTempFile::new_in(host.destination.parent().unwrap())
        .map_err(|_| Status::INSUFFICIENT_STORAGE)?;
    *slot = Some(Upload {
        manifest,
        staged,
        offset: 0,
    });
    Ok(Status::ACCEPTED)
}

async fn chunk(
    State(host): State<Host>,
    Path(offset): Path<u64>,
    headers: HeaderMap,
    body: Body,
) -> Result<Status, Status> {
    let hash = headers
        .get("x-blake3")
        .and_then(|v| v.to_str().ok())
        .ok_or(Status::BAD_REQUEST)?;
    let mut slot = host.upload.try_lock().map_err(|_| Status::CONFLICT)?;
    let mut job = slot.take().ok_or(Status::FORBIDDEN)?;
    let body = to_bytes(body, CHUNK)
        .await
        .map_err(|_| Status::PAYLOAD_TOO_LARGE)?;
    if !job.append(offset, hash, &body)? {
        *slot = Some(job);
        return Ok(Status::ACCEPTED);
    }
    let destination = host.destination.clone();
    spawn_blocking(move || job.finish(&destination))
        .await
        .map_err(|_| Status::INTERNAL_SERVER_ERROR)??;
    println!("Saved and verified {:?}", host.destination);
    Ok(Status::CREATED)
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
    let mut file = tokio::fs::File::from_std(
        offer
            .snapshot
            .reopen()
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?,
    );
    file.seek(io::SeekFrom::Start(offset))
        .await
        .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
    Ok(response
        .header(header::CONTENT_LENGTH, length)
        .body(Body::from_stream(ReaderStream::new(file.take(length))))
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
        .route("/api/offer", get(|State(host): State<Host>| async move { Json(&host.offer.manifest).into_response() }).post(receive))
        .route("/api/download", get(download))
        .route("/api/disconnect", post(|State(host): State<Host>| async move {
            host.connected.store(false, Ordering::Release);
            host.handle.graceful_shutdown(Some(Duration::from_millis(100)));
            ([(header::SET_COOKIE, "__Host-dropmesh=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict")], Status::NO_CONTENT)
        }))
        .layer(DefaultBodyLimit::max(2048))
        .route("/api/chunk/{offset}", put(chunk))
        .layer(middleware::from_fn_with_state(host.clone(), guard))
        .with_state(host)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [address, cert, key, source, output] = args.as_slice() else {
        return Err("Usage: dropmesh IP:PORT CERT.pem KEY.pem OFFER_FILE RECEIVE_AS".into());
    };
    let address: SocketAddrV4 = address.to_str().ok_or("Invalid IP")?.parse()?;
    if !(address.ip().is_private() || address.ip().is_loopback()) || address.port() == 443 {
        return Err("Use a private or loopback IPv4 address and a non-default port".into());
    }
    let destination = env::current_dir()?.join(output);
    if destination.try_exists()? || !destination.parent().is_some_and(|dir| dir.is_dir()) {
        return Err("Choose a new output file in an existing local directory".into());
    }
    let tls = RustlsConfig::from_pem_file(cert, key).await?;
    let offer = Offer::prepare(source.as_ref(), destination.parent().unwrap())?;
    let listener = TcpListener::bind(address)?;
    let origin = format!("https://{}", listener.local_addr()?);
    let handle = axum_server::Handle::new();
    let host = Arc::new(Session {
        handle: handle.clone(),
        origin,
        invite: secret(),
        expires: Instant::now() + Duration::from_secs(120),
        attempts: AtomicU8::new(5),
        cookie: format!("__Host-dropmesh={}", secret()),
        connected: AtomicBool::new(false),
        offer,
        destination,
        upload: Mutex::new(None),
    });
    println!(
        "Open {} then enter this one-use invitation within two minutes:",
        host.origin
    );
    println!("{}", host.invite);
    println!("Press Ctrl+C to end sharing.");
    let server = axum_server::from_tcp_rustls(listener, tls)?
        .handle(handle)
        .serve(app(host).into_make_service());
    tokio::select! {
        result = server => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}
