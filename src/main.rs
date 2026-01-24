use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use axum::http::header;
use axum::Router;
use tower::ServiceBuilder;
use tower_http::compression::CompressionLayer;
use tower_http::decompression::RequestDecompressionLayer;
use tower_http::request_id::MakeRequestUuid;
use tower_http::sensitive_headers::{SetSensitiveRequestHeadersLayer, SetSensitiveResponseHeadersLayer};
use tower_http::ServiceBuilderExt;
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, HttpMakeClassifier, TraceLayer};
use tracing::Level;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tokio::net::TcpListener;

static SOCKET: &SocketAddr = &SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 8000);

#[tokio::main]
async fn main() -> anyhow::Result<()>{
    // initialize tracing
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::from_default_env())
        .with(tracing_subscriber::fmt::layer())
        .init();

    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("Failed to install rustls crypto provider");

    let (sensitive_request_layer, sensitive_response_layer) = sensitive_headers_layers();
    let router = Router::new()
        .layer(
            ServiceBuilder::new()
                .set_x_request_id(MakeRequestUuid)
                .layer(sensitive_request_layer)
                .layer(trace_layer())
                .layer(RequestDecompressionLayer::new())
                .layer(CompressionLayer::new())
                .layer(sensitive_response_layer)
                .propagate_x_request_id(),
        );

    let listener = TcpListener::bind(SOCKET).await?;
    tracing::info!("listening for requests on {SOCKET}");
    axum::serve(listener, router).await?;
    Ok(())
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
    ]);
    let request_layer = SetSensitiveRequestHeadersLayer::from_shared(Arc::clone(&headers));
    let response_layer = SetSensitiveResponseHeadersLayer::from_shared(Arc::clone(&headers));
    (request_layer, response_layer)
}

