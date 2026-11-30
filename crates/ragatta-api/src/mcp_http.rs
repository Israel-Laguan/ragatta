//! MCP over streamable HTTP, mounted at `/mcp`. Same tools as stdio (`RagattaMcp`).
//! Loopback needs no token; a set token is always enforced (bearer).

use crate::{mcp::RagattaMcp, service::Service};
use axum::{
    Router,
    extract::{Request, State},
    http::{
        StatusCode,
        header::{AUTHORIZATION, WWW_AUTHENTICATE},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager};
use std::net::SocketAddr;
use std::sync::Arc;

/// `addr` is the bound address: a non-loopback one switches off the loopback-only `Host` check, so it must come with a token
/// (the caller enforces that; an empty token never authenticates anyone). A loopback address other than 127.0.0.1 is added to the
/// allowed hosts, so the URL the banner prints works.
pub fn router(svc: Arc<Service>, token: Option<String>, addr: SocketAddr) -> Router {
    let mut config = StreamableHttpServerConfig::default();
    if !addr.ip().is_loopback() {
        assert!(token.as_deref().is_some_and(|t| !t.is_empty()), "a non-loopback MCP endpoint needs a token");
        config = config.disable_allowed_hosts();
    } else {
        config.allowed_hosts.push(addr.ip().to_string());
    }
    let mcp = StreamableHttpService::new(move || Ok(RagattaMcp::new(svc.clone())), Arc::new(LocalSessionManager::default()), config);
    let app = Router::new().nest_service("/mcp", mcp);
    match token {
        Some(t) => app.layer(middleware::from_fn_with_state(Arc::<str>::from(t), require_bearer)),
        None => app,
    }
}

async fn require_bearer(State(token): State<Arc<str>>, req: Request, next: Next) -> Response {
    // The scheme name is case-insensitive (RFC 9110); the token itself is not.
    let given = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map_or("", |(_, t)| t.trim());
    if !token.is_empty() && ct_eq(given.as_bytes(), token.as_bytes()) {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, [(WWW_AUTHENTICATE, "Bearer")]).into_response()
    }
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
        assert!(ct_eq(b"", b""), "ct_eq alone accepts two empties; require_bearer rejects an empty token separately");
    }
}
