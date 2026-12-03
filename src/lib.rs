//! A REST API over game data, which is synced from IGDB into `PostgreSQL`.

pub mod config;
mod convert;
pub mod errors;
mod retry;
mod routes;
pub mod state;
mod sync;

use crate::state::AppState;
use axum::Router;
use axum::http::{HeaderName, header};
use axum::response::NoContent;
use axum::routing::{get, post};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tower::ServiceBuilder;
use tower_http::ServiceBuilderExt;
use tower_http::compression::CompressionLayer;
use tower_http::decompression::RequestDecompressionLayer;
use tower_http::request_id::MakeRequestUuid;
use tower_http::sensitive_headers::{
    SetSensitiveRequestHeadersLayer, SetSensitiveResponseHeadersLayer,
};
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, HttpMakeClassifier, TraceLayer};
use tracing::Level;

static SOCKET: &SocketAddr = &SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 8000);

/// Syncs from IGDB in the background: now, and again `interval` after each run.
pub fn spawn_sync(state: &AppState, interval: Duration) {
    let (igdb, pool) = (state.igdb.clone(), state.pool.clone());
    tracing::info!("starting initial sync");
    tokio::spawn(async move {
        loop {
            match sync::run_sync(&igdb, &pool).await {
                Ok(..) => tracing::info!("sync completed successfully"),
                Err(e) => tracing::error!("sync failed: {e}"),
            }
            tokio::time::sleep(interval).await;
        }
    });
}

/// Serves the API until the process ends.
///
/// # Errors
/// Returns an error if the port can't be listened on or serving fails.
pub async fn serve(state: AppState) -> std::io::Result<()> {
    let listener = TcpListener::bind(SOCKET).await?;
    tracing::info!("listening for requests on {SOCKET}");
    axum::serve(listener, create_router(state)).await
}

/// Every route of the service, with its middleware.
pub fn create_router(state: AppState) -> Router {
    let (sensitive_request_layer, sensitive_response_layer) = sensitive_headers_layers();
    Router::new()
        // Unversioned on purpose: probes and load balancers should not depend on the API version.
        .route("/health", get(async || NoContent))
        .nest("/v1", v1_routes())
        .with_state(state)
        .layer(
            ServiceBuilder::new()
                .set_x_request_id(MakeRequestUuid)
                .layer(sensitive_request_layer)
                .layer(trace_layer())
                .layer(RequestDecompressionLayer::new())
                .layer(CompressionLayer::new())
                .layer(sensitive_response_layer)
                .propagate_x_request_id(),
        )
}

fn v1_routes() -> Router<AppState> {
    use routes::{collections, games, search, webhook};

    Router::new()
        .nest(
            "/games",
            Router::new()
                .route("/", get(games::list))
                .route("/{id}", get(games::by_id)),
        )
        .nest(
            "/collections",
            Router::new().route("/{id}", get(collections::by_id)),
        )
        .route("/search", get(search::by_name))
        .route("/webhooks/igdb/games", post(webhook::games))
}

fn trace_layer() -> TraceLayer<HttpMakeClassifier> {
    TraceLayer::new_for_http()
        .make_span_with(
            DefaultMakeSpan::new()
                .level(Level::INFO)
                .include_headers(true),
        )
        .on_response(DefaultOnResponse::new().include_headers(true))
}

fn sensitive_headers_layers() -> (
    SetSensitiveRequestHeadersLayer,
    SetSensitiveResponseHeadersLayer,
) {
    let headers: Arc<[_]> = Arc::new([
        header::AUTHORIZATION,
        header::PROXY_AUTHORIZATION,
        header::COOKIE,
        header::SET_COOKIE,
        HeaderName::from_static(routes::webhook::SECRET_HEADER),
    ]);
    let request_layer = SetSensitiveRequestHeadersLayer::from_shared(Arc::clone(&headers));
    let response_layer = SetSensitiveResponseHeadersLayer::from_shared(Arc::clone(&headers));
    (request_layer, response_layer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use axum::body::Body;
    use axum::http::{HeaderMap, Request, StatusCode};
    use axum::response::Response;
    use tower::ServiceExt;

    /// The answer to a request to the service, without a database: only requests
    /// that are answered before one is needed can be tested this way.
    async fn send(request: Request<Body>) -> Response {
        // Another test may have installed it already.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let state = AppState::new(Config {
            igdb_client_id: "client id".to_owned(),
            igdb_client_secret: "client secret".to_owned(),
            database_url: None,
            sync_interval_hours: 24,
            igdb_webhook_secret: None,
        })
        .unwrap();
        create_router(state).oneshot(request).await.unwrap()
    }

    async fn status(request: Request<Body>) -> StatusCode {
        send(request).await.status()
    }

    async fn body(response: Response) -> String {
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    fn get_request(uri: &str) -> Request<Body> {
        Request::get(uri).body(Body::empty()).unwrap()
    }

    fn webhook_request(uri: &str) -> Request<Body> {
        Request::post(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"id":1}"#))
            .unwrap()
    }

    #[tokio::test]
    async fn health_check_is_unversioned() {
        assert_eq!(status(get_request("/health")).await, StatusCode::NO_CONTENT);
        assert_eq!(
            status(get_request("/v1/health")).await,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn endpoints_are_served_under_the_version() {
        for uri in [
            "/v1/search?name=%20",
            "/v1/games?sort_by=unknown",
            "/v1/games/abc",
            "/v1/collections/abc",
        ] {
            assert_eq!(
                status(get_request(uri)).await,
                StatusCode::BAD_REQUEST,
                "{uri}"
            );
        }
        let webhook = webhook_request("/v1/webhooks/igdb/games?method=delete");
        assert_eq!(status(webhook).await, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn other_prefixes_are_not_served() {
        for uri in [
            "/search?name=%20",
            "/games/abc",
            "/api/v1/search?name=%20",
            "/api/v1/games/abc",
        ] {
            assert_eq!(
                status(get_request(uri)).await,
                StatusCode::NOT_FOUND,
                "{uri}"
            );
        }
    }

    #[tokio::test]
    async fn errors_name_their_status_in_json() {
        let response = send(webhook_request("/v1/webhooks/igdb/games?method=delete")).await;

        assert_eq!(body(response).await, r#"{"error":"Unauthorized"}"#);
    }

    #[tokio::test]
    async fn webhook_secret_header_is_hidden_from_logs() {
        let (request_layer, _) = sensitive_headers_layers();
        let app: Router = Router::new()
            .route(
                "/",
                get(|headers: HeaderMap| async move { format!("{headers:?}") }),
            )
            .layer(request_layer);
        let request = Request::get("/")
            .header(routes::webhook::SECRET_HEADER, "super-secret")
            .body(Body::empty())
            .unwrap();

        let printed = body(app.oneshot(request).await.unwrap()).await;

        assert!(
            printed.contains(routes::webhook::SECRET_HEADER),
            "{printed}"
        );
        assert!(!printed.contains("super-secret"), "{printed}");
    }
}
