//! Authentication endpoints.

use axum::{Router, response::Response, routing::get};
use serde::Serialize;
use utoipa::ToSchema;

use crate::api::{
    ServerState,
    common::{ApiSuccess, EmptyData},
    middleware,
};

#[derive(Serialize, ToSchema)]
pub struct AuthStatusResponse {
    pub auth_enabled: bool,
    /// Version of the running server
    pub version: &'static str,
}

/// Check if authentication is enabled (no auth required)
#[utoipa::path(
    get,
    path = "/auth/status",
    tag = "auth",
    summary = "Check authentication status",
    description = "Returns whether authentication is enabled on the server, and the server version. This endpoint does not require authentication.",
    responses(
        (status = 200, description = "Auth status retrieved", body = ApiSuccess<AuthStatusResponse>)
    )
)]
pub async fn auth_status() -> Response {
    ApiSuccess::response(AuthStatusResponse {
        auth_enabled: middleware::is_auth_enabled(),
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// Verify authentication token
#[utoipa::path(
    get,
    path = "/auth/verify",
    tag = "auth",
    summary = "Verify authentication token",
    description = "Verifies the provided authentication token. Returns success if the token is valid.",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Token is valid", body = ApiSuccess<EmptyData>),
        (status = 401, description = "Invalid or missing token", body = crate::api::common::ApiError)
    )
)]
pub async fn verify_auth() -> Response {
    ApiSuccess::response(EmptyData {})
}

pub fn public_router() -> Router<ServerState> {
    Router::new().route("/auth/status", get(auth_status))
}

pub fn router() -> Router<ServerState> {
    Router::new().route("/auth/verify", get(verify_auth))
}

#[cfg(test)]
mod tests {
    use super::auth_status;

    #[tokio::test]
    async fn status_reports_the_server_version() -> Result<(), Box<dyn std::error::Error>> {
        let body = axum::body::to_bytes(auth_status().await.into_body(), usize::MAX).await?;
        let status: serde_json::Value = serde_json::from_slice(&body)?;

        assert_eq!(status["data"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(status["data"]["auth_enabled"].is_boolean());
        Ok(())
    }
}
