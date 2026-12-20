//! `ragatta-api`: MCP (stdio) and/or local REST control plane over one shared `Service`.
//! stdout is reserved for MCP; human-readable messages go to stderr.

use clap::Parser;
use ragatta_api::{mcp, rest, service};
use ragatta_core::Diff;
use rmcp::ServiceExt;
use service::{LoadSceneReq, Service};
use std::path::PathBuf;
use std::sync::Arc;

/// A remote bind (`tls` builds only) is authenticated by this token alone, so a short one is refused.
#[cfg(feature = "tls")]
const MIN_REMOTE_TOKEN: usize = 16;

#[derive(Parser)]
#[command(version, about = "Ragatta AI control plane (MCP + REST)")]
struct Args {
    /// Serve REST on this address (loopback only), e.g. 127.0.0.1:7878. Port 0 picks a free port.
    #[arg(long)]
    rest: Option<std::net::SocketAddr>,
    /// Serve MCP over stdin/stdout.
    #[arg(long)]
    mcp_stdio: bool,
    /// Serve MCP over streamable HTTP at /mcp on this address. Loopback by default.
    #[arg(long)]
    mcp_http: Option<std::net::SocketAddr>,
    /// Allow --mcp-http on a non-loopback address. Requires --tls-cert/--tls-key and a bearer token in $RAGATTA_MCP_TOKEN.
    #[cfg(feature = "tls")]
    #[arg(long)]
    allow_remote: bool,
    /// PEM certificate chain: serve --mcp-http over HTTPS.
    #[cfg(feature = "tls")]
    #[arg(long, requires = "tls_key")]
    tls_cert: Option<PathBuf>,
    /// PEM private key for --tls-cert.
    #[cfg(feature = "tls")]
    #[arg(long, requires = "tls_cert")]
    tls_key: Option<PathBuf>,
    /// Repeat to combine libraries; an id defined twice is an error.
    #[arg(long, default_value = "assets/library.json")]
    library: Vec<PathBuf>,
    /// Optional scene manifest to load at startup.
    #[arg(long)]
    scene: Option<PathBuf>,
    /// Open this saved session (a scene manifest in --sessions-dir) at startup. Not with --scene.
    #[arg(long, conflicts_with = "scene")]
    session: Option<String>,
    /// Directory holding the named sessions.
    #[arg(long, default_value = ragatta_session::DEFAULT_DIR)]
    sessions_dir: PathBuf,
    /// Directory that capture out_paths are confined to.
    #[arg(long, default_value = "renders")]
    out_dir: PathBuf,
    /// Content-addressed store for imported GLBs.
    #[arg(long, default_value = ".ragatta/blobs")]
    blob_dir: PathBuf,
    /// Force Mesa llvmpipe (Lavapipe) for byte-identical output across machines.
    #[arg(long)]
    software: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    if args.rest.is_none() && !args.mcp_stdio && args.mcp_http.is_none() {
        return Err("pass --rest <addr>, --mcp-stdio and/or --mcp-http <addr>".into());
    }
    // Never printed or logged.
    // Trimmed like the presented credential, so a trailing newline in the variable cannot lock every client out.
    let token = std::env::var("RAGATTA_MCP_TOKEN").ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    let remote = args.mcp_http.is_some_and(|a| !a.ip().is_loopback());
    // T-040: a local tool by default. Remote MCP exists only in a `tls` build, so the bearer token never crosses the network in cleartext.
    #[cfg(not(feature = "tls"))]
    if remote {
        return Err(
            "a non-loopback --mcp-http address needs a build with `--features tls`; this build is local-only (use an SSH tunnel to a loopback bind)".into()
        );
    }
    #[cfg(feature = "tls")]
    let tls = match (&args.tls_cert, &args.tls_key) {
        (Some(cert), Some(key)) => {
            // ring is the only provider compiled in; a second install (tests in one process) is harmless.
            let _ = rustls::crypto::ring::default_provider().install_default();
            Some(axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key).await.map_err(|e| format!("--tls-cert/--tls-key: {e}"))?)
        }
        _ => None,
    };
    #[cfg(feature = "tls")]
    if remote && !(args.allow_remote && tls.is_some() && token.as_deref().is_some_and(|t| t.chars().count() >= MIN_REMOTE_TOKEN)) {
        return Err(format!(
            "a non-loopback --mcp-http address needs --allow-remote, --tls-cert/--tls-key and a RAGATTA_MCP_TOKEN of at least {MIN_REMOTE_TOKEN} characters"
        )
        .into());
    }
    if let Some(addr) = args.rest.filter(|a| !a.ip().is_loopback()) {
        return Err(format!("refusing to bind {addr}: the API is local-only (use a loopback address)").into());
    }
    if args.software {
        // SAFETY: set before the render/sysmon threads exist.
        unsafe { std::env::set_var("WGPU_ADAPTER_NAME", "llvmpipe") };
    }
    // Before the renderer starts: a bad library must not leave it running.
    let doc = ragatta_capture::character::libraries(&args.library)?;
    let mut library = doc.assets;
    library.extend(ragatta_capture::rebake::load_generated_library(&args.blob_dir)?);
    let engine = ragatta_runtime::CaptureEngine::spawn(24);
    let svc = Arc::new(Service::new(engine, args.out_dir, args.blob_dir)?.with_sessions_dir(args.sessions_dir));
    // A library or scene the core rejects must still join the renderer.
    let setup = (|| {
        for asset in library {
            svc.dispatch(Diff::ImportAsset { asset }).map_err(|e| e.body.to_string())?;
        }
        for character in doc.characters {
            svc.dispatch(Diff::ImportCharacter { character }).map_err(|e| e.body.to_string())?;
        }
        if let Some(p) = args.scene {
            svc.load_scene(LoadSceneReq { path: Some(p.display().to_string()), scene: None }).map_err(|e| e.body.to_string())?;
        }
        if let Some(name) = args.session {
            svc.open_session(name).map_err(|e| e.body.to_string())?;
        }
        Ok::<(), String>(())
    })();
    if let Err(e) = setup {
        svc.shutdown();
        return Err(e.into());
    }

    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(sync_loop(svc.clone()));
    if let Some(addr) = args.rest {
        let listener = bind(&svc, addr).await?;
        eprintln!("ragatta-api REST listening on http://{}", listener.local_addr()?);
        let app = rest::router(svc.clone());
        tasks.spawn(async move { axum::serve(listener, app).await.map_err(|e| e.to_string()) });
    }
    if let Some(addr) = args.mcp_http {
        let listener = bind(&svc, addr).await?;
        #[cfg(feature = "tls")]
        let scheme = if tls.is_some() { "https" } else { "http" };
        #[cfg(not(feature = "tls"))]
        let scheme = "http";
        eprintln!(
            "ragatta-api MCP listening on {scheme}://{}/mcp (token: {})",
            listener.local_addr()?,
            if token.is_some() { "required" } else { "none, loopback" }
        );
        let app = ragatta_api::mcp_http::router(svc.clone(), token, addr);
        #[cfg(feature = "tls")]
        if let Some(config) = tls {
            let server = listener.into_std().and_then(|l| axum_server::from_tcp_rustls(l, config)).inspect_err(|_| svc.shutdown())?;
            tasks.spawn(async move { server.serve(app.into_make_service()).await.map_err(|e| e.to_string()) });
        } else {
            tasks.spawn(async move { axum::serve(listener, app).await.map_err(|e| e.to_string()) });
        }
        #[cfg(not(feature = "tls"))]
        tasks.spawn(async move { axum::serve(listener, app).await.map_err(|e| e.to_string()) });
    }
    if args.mcp_stdio {
        let server = mcp::RagattaMcp::new(svc.clone());
        tasks.spawn(async move {
            let running = server.serve(rmcp::transport::stdio()).await.map_err(|e| e.to_string())?;
            running.waiting().await.map(|_| ()).map_err(|e| e.to_string())
        });
    }
    // Exit when MCP stdin closes, the REST server stops, or on Ctrl-C.
    let result = tokio::select! {
        r = tasks.join_next() => r.map(|r| r.map_err(|e| e.to_string()).and_then(|r| r)).unwrap_or(Ok(())),
        _ = tokio::signal::ctrl_c() => Ok(()),
    };
    svc.shutdown(); // join the render thread before exit (Vulkan teardown)
    result.map_err(Into::into)
}

/// Session autosave and outside-change watch (F-022): a ~250 ms timer; a no-op until a session is current. The tick does
/// file I/O, so it runs on the blocking pool, never on an async worker.
async fn sync_loop(svc: Arc<Service>) -> Result<(), String> {
    let mut timer = tokio::time::interval(std::time::Duration::from_millis(250));
    loop {
        timer.tick().await;
        let svc = svc.clone();
        tokio::task::spawn_blocking(move || svc.sync_tick(std::time::Instant::now())).await.map_err(|e| e.to_string())?;
    }
}

/// Binds, and joins the render thread first when that fails (Vulkan must not be torn down by process exit).
async fn bind(svc: &Service, addr: std::net::SocketAddr) -> Result<tokio::net::TcpListener, std::io::Error> {
    tokio::net::TcpListener::bind(addr).await.inspect_err(|_| svc.shutdown())
}
