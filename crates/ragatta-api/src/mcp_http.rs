//! MCP over streamable HTTP, mounted at `/mcp`. Same tools as stdio (`RagattaMcp`).
//! Loopback needs no token; a set token is always enforced (bearer).

use crate::{mcp::RagattaMcp, service::Service};
use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header::AUTHORIZATION},
    middleware::{self, Next},
    response::Response,
};
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager};
use std::sync::Arc;

/// `remote` turns off the loopback-only `Host` check (the token protects the endpoint instead).
pub fn router(svc: Arc<Service>, token: Option<String>, remote: bool) -> Router {
    let mut config = StreamableHttpServerConfig::default();
    if remote {
        config = config.disable_allowed_hosts();
    }
    let mcp = StreamableHttpService::new(move || Ok(RagattaMcp::new(svc.clone())), Arc::new(LocalSessionManager::default()), config);
    let app = Router::new().nest_service("/mcp", mcp);
    match token {
        Some(t) => app.layer(middleware::from_fn_with_state(Arc::<str>::from(t), require_bearer)),
        None => app,
    }
}

async fn require_bearer(State(token): State<Arc<str>>, req: Request, next: Next) -> Result<Response, StatusCode> {
    let given = req.headers().get(AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    if ct_eq(given.as_bytes(), token.as_bytes()) { Ok(next.run(req).await) } else { Err(StatusCode::UNAUTHORIZED) }
}

/// Constant-time equality, so response timing does not leak the token.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::ct_eq;

    #[test]
    fn ct_eq_matches_only_identical() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert!(!ct_eq(b"", b"x"));
    }
}
