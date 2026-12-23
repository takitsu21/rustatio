//! Common API response types.

#![allow(clippy::option_if_let_else)] // False positive from ToSchema derive on generic struct

use axum::{
    extract::{multipart::Field, Multipart},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rustatio_core::torrent::TorrentSummary;
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct ApiError {
    success: bool,
    error: String,
}

impl ApiError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { success: false, error: message.into() }
    }

    pub fn response(status: StatusCode, message: impl Into<String>) -> Response {
        (status, Json(Self::new(message))).into_response()
    }
}

#[derive(Serialize, ToSchema)]
pub struct ApiSuccess<T> {
    success: bool,
    data: T,
}

#[derive(Serialize, ToSchema)]
pub struct EmptyData {}

impl<T: Serialize> ApiSuccess<T> {
    pub const fn new(data: T) -> Self {
        Self { success: true, data }
    }

    pub fn response(data: T) -> Response
    where
        T: Serialize,
    {
        (StatusCode::OK, Json(Self::new(data))).into_response()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorrentFieldError {
    Read(String),
    Parse(String),
}

pub async fn read_torrent_field(field: Field<'_>) -> Result<TorrentSummary, TorrentFieldError> {
    let bytes = field.bytes().await.map_err(|error| TorrentFieldError::Read(error.to_string()))?;
    TorrentSummary::from_bytes(&bytes).map_err(|error| TorrentFieldError::Parse(error.to_string()))
}

pub async fn read_torrent_upload(multipart: &mut Multipart) -> Result<TorrentSummary, String> {
    loop {
        match multipart.next_field().await {
            Ok(Some(field)) => {
                if field.name() == Some("file") {
                    return read_torrent_field(field).await.map_err(|error| match error {
                        TorrentFieldError::Read(e) => format!("Failed to read file: {e}"),
                        TorrentFieldError::Parse(e) => format!("Failed to parse torrent: {e}"),
                    });
                }
            }
            Ok(None) => break,
            Err(e) => return Err(format!("Failed to parse upload: {e}")),
        }
    }
    Err("No torrent file provided".to_string())
}
