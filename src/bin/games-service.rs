use games_service::config::Config;
use games_service::state::AppState;
use std::time::Duration;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    setup();

    // Load config from environment variables.
    let config = envy::from_env::<Config>()?;
    let sync_interval = Duration::from_secs(config.sync_interval_hours * 3600);

    let state = AppState::new(config)?;
    if !state.webhook_secret.is_configured() {
        tracing::warn!("IGDB_WEBHOOK_SECRET is not set or blank; the webhook is disabled");
    }
    data::run_migrations(&state.pool).await?;

    games_service::spawn_sync(&state, sync_interval);
    games_service::serve(state).await?;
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
