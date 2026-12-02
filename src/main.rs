mod config;
mod convert;
mod retry;
mod routes;
mod sync;

use crate::config::Config;
use axum::Router;
use axum::http::{HeaderName, header};
use data::{PgPool, PgPoolOptions};
use igdb::Igdb;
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
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

static SOCKET: &SocketAddr = &SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 8000);

pub struct AppState {
    pool: PgPool,
    igdb: Igdb,
    webhook_secret: Option<Box<str>>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    setup();

    // Load config from environment variables.
    let config = envy::from_env::<Config>()?;
    let sync_interval = Duration::from_secs(config.sync_interval_hours * 3600);

    let state = get_app_state(config)?;
    if !routes::webhook::is_configured(state.webhook_secret.as_deref()) {
        tracing::warn!("IGDB_WEBHOOK_SECRET is not set or blank; the webhook is disabled");
    }
    data::run_migrations(&state.pool).await?;

    start_sync(state.igdb.clone(), state.pool.clone(), sync_interval);

    let listener = TcpListener::bind(SOCKET).await?;
    tracing::info!("listening for requests on {SOCKET}");
    axum::serve(listener, get_router().with_state(Arc::new(state))).await?;
    Ok(())
}

fn setup() {
    let _ = dotenv::dotenv();

    // initialize tracing
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::from_default_env())
        .with(tracing_subscriber::fmt::layer())
        .init();

    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("Failed to install rustls crypto provider");
}

fn start_sync(igdb: Igdb, pool: PgPool, sync_interval: Duration) {
    tracing::info!("starting initial sync");
    tokio::spawn(async move {
        loop {
            match sync::run_sync(&igdb, &pool).await {
                Ok(..) => tracing::info!("sync completed successfully"),
                Err(e) => tracing::error!("sync failed: {e}"),
            }
            tokio::time::sleep(sync_interval).await;
        }
    });
}

fn get_app_state(config: Config) -> anyhow::Result<AppState> {
    // Connect to PostgreSQL and run pending migrations.
    let pool = PgPoolOptions::new().connect_lazy_with(config.connect_options()?);

    let igdb = Igdb::new(config.igdb_client_id, config.igdb_client_secret)?;

    Ok(AppState {
        pool,
        igdb,
        webhook_secret: config.igdb_webhook_secret.map(String::into_boxed_str),
    })
}

fn get_router() -> Router<Arc<AppState>> {
    let (sensitive_request_layer, sensitive_response_layer) = sensitive_headers_layers();
    Router::new()
        .merge(routes::games::router())
        .merge(routes::search::router())
        .merge(routes::webhook::router())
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
    use axum::body::Body;
    use axum::http::{HeaderMap, Request};
    use axum::routing::get;
    use tower::ServiceExt;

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

        let response = app.oneshot(request).await.unwrap();
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let printed = String::from_utf8(body.to_vec()).unwrap();

        assert!(
            printed.contains(routes::webhook::SECRET_HEADER),
            "{printed}"
        );
        assert!(!printed.contains("super-secret"), "{printed}");
    }
}
