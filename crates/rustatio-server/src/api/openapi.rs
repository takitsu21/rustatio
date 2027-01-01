use axum::http::{HeaderValue, header::LOCATION};
use axum::{Router, middleware, response::Response};
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_swagger_ui::{Config, SwaggerUi};

use super::{common, routes};

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("token")
                        .description(Some(
                            "Enter your AUTH_TOKEN value. This is the same token set in the AUTH_TOKEN environment variable.",
                        ))
                        .build(),
                ),
            );
        }
    }
}

#[allow(clippy::needless_for_each)]
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Rustatio API",
        version = env!("CARGO_PKG_VERSION"),
        description = "HTTP API for Rustatio - ratio faking server for BitTorrent trackers",
        license(name = "MIT")
    ),
    tags(
        (name = "updates", description = "Server updates"),
        (name = "auth", description = "Authentication endpoints"),
        (name = "instances", description = "Faker instance management"),
        (name = "faker", description = "Faker control operations"),
        (name = "torrents", description = "Torrent file handling"),
        (name = "clients", description = "BitTorrent client emulation"),
        (name = "network", description = "Network and VPN status"),
        (name = "watch", description = "Watch folder management"),
        (name = "config", description = "Default configuration and presets"),
        (name = "mcp", description = "Model Context Protocol server status"),
        (name = "events", description = "Server-Sent Events streams")
    ),
    paths(
        crate::updates::http::status,
        crate::updates::http::install,
        // Auth
        routes::auth::auth_status,
        routes::auth::verify_auth,
        // Instances
        routes::instances::list_instances,
        routes::instances::create_instance,
        routes::instances::delete_instance,
        routes::instances::load_instance_torrent,
        routes::instances::get_instance_torrent,
        routes::instances::get_instance_torrent_summary,
        routes::instances::update_instance_config,
        // Torrents
        routes::torrents::load_torrent,
        // Faker
        routes::faker::start_faker,
        routes::faker::stop_faker,
        routes::faker::pause_faker,
        routes::faker::resume_faker,
        routes::faker::recover_tracker_faker,
        routes::faker::update_faker,
        routes::faker::update_stats_only,
        routes::faker::get_stats,
        // Clients
        routes::clients::get_client_types,
        routes::clients::get_client_infos,
        routes::clients::refresh_client_infos,
        // Network
        routes::network::get_network_status,
        routes::network::get_proxy,
        routes::network::set_proxy,
        routes::network::test_proxy,
        routes::network::get_proxies,
        routes::network::set_proxies,
        // Watch
        routes::watch::get_watch_status,
        routes::watch::list_watch_files,
        routes::watch::get_watch_config,
        routes::watch::set_watch_config,
        routes::watch::delete_watch_file_by_path,
        routes::watch::reload_watch_file_by_path,
        routes::watch::reload_all_watch_files,
        // Config
        routes::config::get_default_config,
        routes::config::set_default_config,
        routes::config::clear_default_config,
        routes::config::get_default_preset,
        routes::config::set_default_preset,
        routes::config::clear_default_preset,
        routes::presets::list_custom_presets,
        routes::presets::get_workflows,
        routes::presets::save_workflows,
        routes::presets::upsert_custom_preset,
        routes::presets::delete_custom_preset,
        // MCP
        routes::mcp::get_mcp_status,
        // Events
        routes::events::logs_sse,
        routes::events::instances_sse,
        routes::events::stream_sse,
    ),
    components(
        schemas(
            common::ApiError,
            common::ApiSuccess<common::EmptyData>,
            common::EmptyData,
            routes::auth::AuthStatusResponse,
            routes::instances::CreateInstanceResponse,
            routes::instances::DeleteInstanceQuery,
            routes::torrents::LoadTorrentResponse,
            routes::faker::StartFakerRequest,
            routes::network::NetworkStatus,
            routes::network::ProxyTestResponse,
            routes::watch::ReloadAllResponse,
            routes::clients::ClientInfoResponse,
            routes::clients::CatalogStatusResponse,
            crate::services::instance::InstanceInfo,
            crate::services::events::LogEvent,
            crate::services::events::InstanceEvent,
            crate::services::persistence::InstanceSource,
            crate::services::persistence::CustomPreset,
            crate::services::persistence::DefaultPreset,
            crate::services::watch::WatchStatus,
            crate::services::watch::WatchedFile,
            crate::services::watch::WatchedFileStatus,
            crate::services::persistence::WatchSettings,
            routes::watch::WatchConfigResponse,
            routes::watch::WatchConfigRequest,
            routes::mcp::McpStatusResponse,
            crate::mcp::McpClient,
        )
    ),
    modifiers(&SecurityAddon),
    servers(
        // Relative to this document, so it stays under a reverse proxy sub-path
        (url = "../api", description = "API base path")
    )
)]
pub struct ApiDoc;

const OPENAPI_PATH: &str = "/api-docs/openapi.json";

/// Swagger UI at `/docs`, with relative URLs so it also works behind a reverse
/// proxy that strips a path prefix.
pub fn docs_router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::from(
        SwaggerUi::new("/docs").url(OPENAPI_PATH, ApiDoc::openapi()).config(
            // Swagger UI runs from `/docs/`: `..` climbs back to the app root.
            Config::new([format!("..{OPENAPI_PATH}")])
                .persist_authorization(true)
                .try_it_out_enabled(true),
        ),
    )
    .layer(middleware::map_response(relative_redirect))
}

/// utoipa-swagger-ui redirects `/docs` to the absolute `/docs/`, which would
/// leave a reverse proxy sub-path. From `/docs`, the same URL without its
/// leading slash is relative and lands on the same page.
async fn relative_redirect(mut response: Response) -> Response {
    let relative = response
        .headers()
        .get(LOCATION)
        .and_then(|location| location.to_str().ok())
        .and_then(|location| location.strip_prefix('/'))
        .and_then(|location| HeaderValue::from_str(location).ok());
    if let Some(location) = relative {
        response.headers_mut().insert(LOCATION, location);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    async fn get(path: &str) -> Response {
        let request = Request::get(path).body(Body::empty()).unwrap();
        docs_router::<()>().oneshot(request).await.unwrap()
    }

    #[tokio::test]
    async fn docs_redirect_is_relative() {
        let response = get("/docs").await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "docs/");
    }

    #[tokio::test]
    async fn swagger_ui_loads_the_spec_relatively() {
        let response = get("/docs/swagger-initializer.js").await;
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains(r#""url": "../api-docs/openapi.json""#));
    }

    #[tokio::test]
    async fn spec_is_served() {
        assert_eq!(get(OPENAPI_PATH).await.status(), StatusCode::OK);
    }

    #[test]
    fn api_server_is_relative_to_the_spec() {
        let servers = ApiDoc::openapi().servers.unwrap();
        assert_eq!(servers[0].url, "../api");
    }
}
