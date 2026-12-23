//! Torrent file upload endpoint.

use axum::{
    extract::{DefaultBodyLimit, Multipart, State},
    http::StatusCode,
    response::Response,
    routing::post,
    Router,
};
use rustatio_core::torrent::TorrentSummary;
use serde::Serialize;
use utoipa::ToSchema;

use crate::api::{
    common::{read_torrent_upload, ApiError, ApiSuccess},
    ServerState,
};

#[derive(Serialize, ToSchema)]
pub struct LoadTorrentResponse {
    #[schema(value_type = Object)]
    pub torrent: TorrentSummary,
}

#[utoipa::path(
    post,
    path = "/torrent/load",
    tag = "torrents",
    summary = "Load a torrent file",
    description = "Uploads and parses a .torrent file. Returns the parsed torrent summary.",
    security(("bearer_auth" = [])),
    request_body(content_type = "multipart/form-data", description = "Torrent file upload (field name: file)"),
    responses(
        (status = 200, description = "Torrent loaded successfully", body = ApiSuccess<LoadTorrentResponse>),
        (status = 400, description = "Invalid torrent file", body = ApiError),
        (status = 401, description = "Unauthorized", body = ApiError)
    )
)]
pub async fn load_torrent(State(_state): State<ServerState>, mut multipart: Multipart) -> Response {
    match read_torrent_upload(&mut multipart).await {
        Ok(torrent) => ApiSuccess::response(LoadTorrentResponse { torrent }),
        Err(e) => ApiError::response(StatusCode::BAD_REQUEST, e),
    }
}

pub fn router() -> Router<ServerState> {
    Router::new()
        .route("/torrent/load", post(load_torrent))
        .layer(DefaultBodyLimit::max(50 * 1024 * 1024))
}
