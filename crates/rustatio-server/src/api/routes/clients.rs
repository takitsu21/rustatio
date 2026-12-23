//! `BitTorrent` client information endpoints.

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Response,
    routing::{get, post},
    Router,
};
use rustatio_core::torrent::{CatalogStatus, ClientType};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::api::{
    common::{ApiError, ApiSuccess},
    ServerState,
};

#[derive(Serialize, ToSchema)]
pub struct ClientInfoResponse {
    pub id: String,
    pub name: String,
    pub default_version: String,
    pub versions: Vec<String>,
    pub default_port: u16,
}

impl From<rustatio_core::torrent::ClientInfo> for ClientInfoResponse {
    fn from(info: rustatio_core::torrent::ClientInfo) -> Self {
        Self {
            id: info.id,
            name: info.name,
            default_version: info.default_version,
            versions: info.versions,
            default_port: info.default_port,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CatalogStatusResponse {
    pub revision: u64,
    pub updated: bool,
    pub fetched_at: Option<u64>,
    pub source: String,
    pub error: Option<String>,
}

impl From<CatalogStatus> for CatalogStatusResponse {
    fn from(status: CatalogStatus) -> Self {
        Self {
            revision: status.revision,
            updated: status.updated,
            fetched_at: status.fetched_at,
            source: status.source,
            error: status.error,
        }
    }
}

#[derive(Deserialize, ToSchema)]
pub struct RefreshQuery {
    #[serde(default)]
    pub force: bool,
}

#[utoipa::path(
    get,
    path = "/clients",
    tag = "clients",
    summary = "Get available client types",
    description = "Returns a list of BitTorrent client type IDs that can be emulated.",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "List of client type IDs", body = ApiSuccess<Vec<String>>),
        (status = 401, description = "Unauthorized", body = crate::api::common::ApiError)
    )
)]
pub async fn get_client_types() -> Response {
    ApiSuccess::response(ClientType::all_ids())
}

#[utoipa::path(
    get,
    path = "/clients/info",
    tag = "clients",
    summary = "Get detailed client information",
    description = "Returns detailed information about all available BitTorrent clients including versions and default ports.",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "List of client information", body = ApiSuccess<Vec<ClientInfoResponse>>),
        (status = 401, description = "Unauthorized", body = crate::api::common::ApiError)
    )
)]
pub async fn get_client_infos(State(state): State<ServerState>) -> Response {
    let infos: Vec<ClientInfoResponse> =
        state.app.catalog.infos().await.into_iter().map(std::convert::Into::into).collect();
    ApiSuccess::response(infos)
}

#[utoipa::path(
    post,
    path = "/clients/refresh",
    tag = "clients",
    summary = "Refresh client version catalog",
    description = "Fetches the latest client catalog, validates it, and stores it in the local cache. Falls back to the last known-good catalog when the remote server is unavailable.",
    security(("bearer_auth" = [])),
    params(("force" = Option<bool>, Query, description = "Bypass the 24 hour cache")),
    responses(
        (status = 200, description = "Catalog refresh result", body = ApiSuccess<CatalogStatusResponse>),
        (status = 401, description = "Unauthorized", body = crate::api::common::ApiError),
        (status = 502, description = "Remote catalog unavailable", body = crate::api::common::ApiError)
    )
)]
pub async fn refresh_client_infos(
    Query(query): Query<RefreshQuery>,
    State(state): State<ServerState>,
) -> Response {
    let status = state.app.catalog.refresh(query.force).await;
    if let Some(error) = status.error.clone() {
        return ApiError::response(StatusCode::BAD_GATEWAY, error);
    }
    ApiSuccess::response(CatalogStatusResponse::from(status))
}

pub fn router() -> Router<ServerState> {
    Router::new()
        .route("/clients", get(get_client_types))
        .route("/clients/info", get(get_client_infos))
        .route("/clients/refresh", post(refresh_client_infos))
}
