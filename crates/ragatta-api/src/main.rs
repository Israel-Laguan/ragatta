//! `ragatta-api`: MCP (stdio) and/or local REST control plane over one shared `Service`.
//! stdout is reserved for MCP; human-readable messages go to stderr.

use clap::Parser;
use ragatta_api::{mcp, rest, service};
use ragatta_core::{Diff, load_library_file};
use rmcp::ServiceExt;
use service::{LoadSceneReq, Service};
use std::path::PathBuf;
use std::sync::Arc;

/// A remote bind is guarded by this token alone, so a short one is refused.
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
    /// Allow --mcp-http on a non-loopback address. Requires a bearer token in $RAGATTA_MCP_TOKEN.
    #[arg(long)]
    allow_remote: bool,
    #[arg(long, default_value = "assets/library.json")]
    library: PathBuf,
    /// Optional scene manifest to load at startup.
    #[arg(long)]
    scene: Option<PathBuf>,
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
    if remote && !(args.allow_remote && token.as_deref().is_some_and(|t| t.len() >= MIN_REMOTE_TOKEN)) {
        return Err(format!("a non-loopback --mcp-http address needs --allow-remote and a RAGATTA_MCP_TOKEN of at least {MIN_REMOTE_TOKEN} characters").into());
    }
    if let Some(addr) = args.rest.filter(|a| !a.ip().is_loopback()) {
        return Err(format!("refusing to bind {addr}: the API is local-only (use a loopback address)").into());
    }
    if args.software {
        // SAFETY: set before the render/sysmon threads exist.
        unsafe { std::env::set_var("WGPU_ADAPTER_NAME", "llvmpipe") };
    }
    let engine = ragatta_runtime::CaptureEngine::spawn(24);
    let svc = Arc::new(Service::new(engine, args.out_dir, args.blob_dir)?);
    for asset in load_library_file(&args.library)? {
        svc.dispatch(Diff::ImportAsset { asset }).map_err(|e| e.body.to_string())?;
    }
    if let Some(p) = args.scene {
        svc.load_scene(LoadSceneReq { path: Some(p.display().to_string()), scene: None }).map_err(|e| e.body.to_string())?;
    }

    let mut tasks = tokio::task::JoinSet::new();
    if let Some(addr) = args.rest {
        let listener = bind(&svc, addr).await?;
        eprintln!("ragatta-api REST listening on http://{}", listener.local_addr()?);
        let app = rest::router(svc.clone());
        tasks.spawn(async move { axum::serve(listener, app).await.map_err(|e| e.to_string()) });
    }
    if let Some(addr) = args.mcp_http {
        let listener = bind(&svc, addr).await?;
        eprintln!(
            "ragatta-api MCP listening on http://{}/mcp (token: {})",
            listener.local_addr()?,
            if token.is_some() { "required" } else { "none, loopback" }
        );
        let app = ragatta_api::mcp_http::router(svc.clone(), token, addr);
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

/// Binds, and joins the render thread first when that fails (Vulkan must not be torn down by process exit).
async fn bind(svc: &Service, addr: std::net::SocketAddr) -> Result<tokio::net::TcpListener, std::io::Error> {
    tokio::net::TcpListener::bind(addr).await.inspect_err(|_| svc.shutdown())
}
