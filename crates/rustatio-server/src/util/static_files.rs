use axum::{
    body::Body,
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Redirect, Response},
};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../ui/dist"]
struct Assets;

pub async fn static_handler(uri: Uri) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');

    // Try to serve the exact path first
    if let Some(content) = Assets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime.as_ref())
            .body(Body::from(content.data.into_owned()))
            .expect("building static file response");
    }

    // For SPA routing, serve index.html for non-asset paths
    if !path.contains('.') || path.is_empty() {
        if let Some(root) = relative_root(path) {
            return Redirect::temporary(&root).into_response();
        }
        if let Some(content) = Assets::get("index.html") {
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/html")
                .body(Body::from(content.data.into_owned()))
                .expect("building index.html response");
        }
    }

    // 404 for everything else
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(Body::from("Not Found"))
        .expect("building 404 response")
}

/// The UI loads its assets and the API through relative URLs, so it also works
/// behind a reverse proxy that strips a path prefix the server never sees. From
/// a nested path those URLs would resolve against the wrong directory, so the
/// browser is sent back to the app root with a relative redirect instead.
fn relative_root(path: &str) -> Option<String> {
    let depth = path.matches('/').count();
    (depth > 0).then(|| "../".repeat(depth))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_root_climbs_one_level_per_directory() {
        assert_eq!(relative_root(""), None);
        assert_eq!(relative_root("some"), None);
        assert_eq!(relative_root("some/"), Some("../".into()));
        assert_eq!(relative_root("some/page"), Some("../".into()));
        assert_eq!(relative_root("some/page/"), Some("../../".into()));
    }

    #[tokio::test]
    async fn nested_path_redirects_to_app_root() {
        let response = static_handler(Uri::from_static("/some/page")).await.into_response();
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(response.headers()[header::LOCATION], "../");
    }

    #[tokio::test]
    async fn top_level_path_is_not_redirected() {
        let response = static_handler(Uri::from_static("/some")).await.into_response();
        assert!(!response.status().is_redirection());
    }
}
