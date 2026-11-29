//! `ragatta-api`: MCP (stdio) and/or local REST control plane over one shared `Service`.
//! stdout is reserved for MCP; human-readable messages go to stderr.

use clap::Parser;
use ragatta_api::{mcp, rest, service};
use ragatta_core::{Diff, load_library_file};
use rmcp::ServiceExt;
use service::{LoadSceneReq, Service};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser)]
#[command(version, about = "Ragatta AI control plane (MCP + REST)")]
struct Args {
    /// Serve REST on this address (loopback only), e.g. 127.0.0.1:7878. Port 0 picks a free port.
    #[arg(long)]
    rest: Option<std::net::SocketAddr>,
    /// Serve MCP over stdin/stdout.
    #[arg(long)]
    mcp_stdio: bool,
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
    if args.rest.is_none() && !args.mcp_stdio {
        return Err("pass --rest <addr> and/or --mcp-stdio".into());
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
        let listener = tokio::net::TcpListener::bind(addr).await?;
        eprintln!("ragatta-api REST listening on http://{}", listener.local_addr()?);
        let app = rest::router(svc.clone());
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
