//! MCP request activity tracking.
//!
//! Modern MCP clients may use short-lived, stateless requests instead of a
//! session. The middleware observes the client on every JSON-RPC request so
//! `/api/mcp/status` can report the last activity time.

use crate::mcp::McpClients;
use axum::body::{to_bytes, Body};
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use std::sync::Arc;

pub(super) const MAX_REQUEST_BYTES: usize = 20 * 1024 * 1024;

pub(super) async fn track_activity(
    axum::extract::State(clients): axum::extract::State<Arc<McpClients>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let session = header_string(request.headers(), "mcp-session-id");
    let user_agent = user_agent(request.headers());
    let is_json_post = request.method() == Method::POST
        && header_string(request.headers(), header::CONTENT_TYPE.as_str())
            .is_some_and(|value| value.starts_with("application/json"));

    if !is_json_post {
        if let Some(session) = session.as_deref() {
            clients.touch_session(session);
        }
        return next.run(request).await;
    }

    let (parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_REQUEST_BYTES).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
    };

    if let Some((name, version)) = client_details(&bytes) {
        if let Some(key) = clients.observe(&name, &version, user_agent) {
            if let Some(session) = session.as_deref() {
                clients.bind_session(session, key);
            }
        }
    } else if let Some(user_agent) = user_agent {
        clients.observe("", "", Some(user_agent));
    } else if let Some(session) = session.as_deref() {
        clients.touch_session(session);
    }

    next.run(Request::from_parts(parts, Body::from(bytes))).await
}

pub(super) fn header_string(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name).and_then(|value| value.to_str().ok()).map(str::to_string)
}

pub(super) fn user_agent(headers: &HeaderMap) -> Option<String> {
    header_string(headers, header::USER_AGENT.as_str())
}

/// Read `clientInfo` from a JSON-RPC initialize or a stateless request's `_meta`.
fn client_details(body: &[u8]) -> Option<(String, String)> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let params = value.get("params")?;
    let info = params.get("clientInfo").or_else(|| {
        let meta = params.get("_meta")?;
        meta.get("io.modelcontextprotocol/clientInfo").or_else(|| meta.get("clientInfo"))
    })?;
    let name = info.get("name")?.as_str()?.to_string();
    let version =
        info.get("version").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
    Some((name, version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use std::error::Error;

    #[test]
    fn reads_client_details_from_legacy_initialize() {
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"Claude Code","version":"1.2.3"}}}"#;
        assert_eq!(client_details(body), Some(("Claude Code".to_string(), "1.2.3".to_string())));
    }

    #[test]
    fn reads_client_details_from_stateless_meta() {
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_instances","arguments":{},"_meta":{"io.modelcontextprotocol/clientInfo":{"name":"rmcp","version":"3.12.0"}}}}"#;
        assert_eq!(client_details(body), Some(("rmcp".to_string(), "3.12.0".to_string())));
    }

    #[test]
    fn ignores_bodies_without_client_details() {
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
        assert_eq!(client_details(body), None);
    }

    #[tokio::test]
    async fn middleware_tracks_a_stateless_client() -> Result<(), Box<dyn Error>> {
        use tower::ServiceExt;

        let clients = Arc::new(McpClients::default());
        let app = Router::new()
            .route("/mcp", axum::routing::post(|| async { StatusCode::OK }))
            .layer(axum::middleware::from_fn_with_state(Arc::clone(&clients), track_activity));
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "list_instances",
                "arguments": {},
                "_meta": {
                    "io.modelcontextprotocol/clientInfo": {
                        "name": "Middleware Probe",
                        "version": "1.0.0"
                    }
                }
            }
        });
        let request = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::USER_AGENT, "probe-agent/1.0")
            .body(Body::from(body.to_string()))?;

        let response = app.oneshot(request).await?;
        assert_eq!(response.status(), StatusCode::OK);

        let listed = clients.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name.as_deref(), Some("Middleware Probe"));
        assert_eq!(listed[0].version.as_deref(), Some("1.0.0"));
        assert_eq!(listed[0].user_agent.as_deref(), Some("probe-agent/1.0"));
        Ok(())
    }
}
