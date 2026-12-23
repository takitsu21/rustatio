use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::{delete, get, put},
    Json, Router,
};

use crate::api::{
    common::{ApiError, ApiSuccess, EmptyData},
    ServerState,
};
use crate::services::persistence::CustomPreset;

#[utoipa::path(
    get,
    path = "/presets/custom",
    tag = "config",
    summary = "List custom presets",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Custom presets", body = ApiSuccess<Vec<Object>>),
        (status = 401, description = "Unauthorized", body = ApiError)
    )
)]
pub async fn list_custom_presets(State(state): State<ServerState>) -> Response {
    ApiSuccess::response(state.app.list_custom_presets().await)
}

#[utoipa::path(
    put,
    path = "/presets/custom/{id}",
    tag = "config",
    summary = "Create or update custom preset",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "Preset ID")),
    request_body(content = Object, description = "Custom preset"),
    responses(
        (status = 200, description = "Preset saved", body = ApiSuccess<EmptyData>),
        (status = 401, description = "Unauthorized", body = ApiError),
        (status = 500, description = "Failed to save preset", body = ApiError)
    )
)]
pub async fn upsert_custom_preset(
    State(state): State<ServerState>,
    Path(id): Path<String>,
    Json(mut preset): Json<CustomPreset>,
) -> Response {
    preset.id = id;

    match state.app.upsert_custom_preset(preset).await {
        Ok(()) => ApiSuccess::response(EmptyData {}),
        Err(e) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[utoipa::path(
    delete,
    path = "/presets/custom/{id}",
    tag = "config",
    summary = "Delete custom preset",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "Preset ID")),
    responses(
        (status = 200, description = "Preset deleted", body = ApiSuccess<EmptyData>),
        (status = 401, description = "Unauthorized", body = ApiError),
        (status = 500, description = "Failed to delete preset", body = ApiError)
    )
)]
pub async fn delete_custom_preset(
    State(state): State<ServerState>,
    Path(id): Path<String>,
) -> Response {
    match state.app.delete_custom_preset(&id).await {
        Ok(()) => ApiSuccess::response(EmptyData {}),
        Err(e) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[utoipa::path(get, path="/workflows", tag="config", security(("bearer_auth"=[])),
    responses((status=200, description="Workflow library and default", body=Object)))]
pub async fn get_workflows(State(state): State<ServerState>) -> Response {
    ApiSuccess::response(state.app.settings.workflows.read().await.clone())
}

#[utoipa::path(put, path="/workflows", tag="config", security(("bearer_auth"=[])),
    request_body(content=Object, description="Workflow library with current revision"),
    responses(
        (status=200, description="Library saved"),
        (status=400, description="Invalid workflow library"),
        (status=409, description="Conflicting revision or workflow name")
    ))]
pub async fn save_workflows(
    State(state): State<ServerState>,
    Json(library): Json<rustatio_core::workflow::Library>,
) -> Response {
    match state.app.save_workflows(library).await {
        Ok(()) => ApiSuccess::response(EmptyData {}),
        Err(e) => ApiError::response(workflow_error_status(&e.to_string()), e),
    }
}

fn workflow_error_status(error: &str) -> StatusCode {
    if error.starts_with("Workflows changed") || error.starts_with("Choose a unique") {
        StatusCode::CONFLICT
    } else if error.starts_with("Choose a workflow or disable automation") {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

pub fn router() -> Router<ServerState> {
    Router::new()
        .route("/workflows", get(get_workflows).put(save_workflows))
        .route("/presets/custom", get(list_custom_presets))
        .route("/presets/custom/{id}", put(upsert_custom_preset))
        .route("/presets/custom/{id}", delete(delete_custom_preset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_errors_map_to_expected_statuses() {
        assert_eq!(
            workflow_error_status("Workflows changed elsewhere. Reload before saving."),
            StatusCode::CONFLICT
        );
        assert_eq!(workflow_error_status("Choose a unique workflow name."), StatusCode::CONFLICT);
        assert_eq!(
            workflow_error_status("Choose a workflow or disable automation, not both."),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(workflow_error_status("disk failed"), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
