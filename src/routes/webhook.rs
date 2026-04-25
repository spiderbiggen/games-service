use crate::AppState;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use std::num::NonZeroU32;
use std::sync::Arc;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/webhooks/igdb/games", post(handle_webhook))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum WebhookMethod {
    Create,
    Update,
    Delete,
}

#[derive(Debug, Deserialize)]
struct WebhookQuery {
    method: WebhookMethod,
}

/// Minimal payload — IGDB sends the full entity but we only need the ID.
#[derive(Debug, Deserialize)]
struct WebhookPayload {
    id: NonZeroU32,
}

/// `POST /webhooks/igdb/games?method=create|update|delete`
///
/// Validates the `X-Secret` header, then upserts or deletes the game in the local database.
/// Responds with `200 OK` immediately; IGDB retries on non-2xx.
///
/// Note: IGDB webhooks require a paid plan. Configure `IGDB_WEBHOOK_SECRET` in the environment.
async fn handle_webhook(
    State(state): State<Arc<AppState>>,
    Query(query): Query<WebhookQuery>,
    headers: HeaderMap,
    Json(payload): Json<WebhookPayload>,
) -> impl IntoResponse {
    // Validate secret header when configured.
    if let Some(ref expected_secret) = state.config.igdb_webhook_secret {
        let provided = headers
            .get("X-Secret")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if provided != expected_secret.as_str() {
            return StatusCode::UNAUTHORIZED;
        }
    }

    let id = payload.id;
    match query.method {
        WebhookMethod::Create | WebhookMethod::Update => {
            let igdb = state.igdb.clone();
            let pool = state.pool.clone();
            tokio::spawn(async move {
                if let Err(e) = crate::sync::sync_single_game(&igdb, &pool, id).await {
                    tracing::error!("webhook sync failed for game {id}: {e}");
                }
            });
        }
        WebhookMethod::Delete => {
            let pool = state.pool.clone();
            tokio::spawn(async move {
                if let Err(e) = data::delete_game(&pool, id).await {
                    tracing::error!("webhook delete failed for game {id}: {e}");
                }
            });
        }
    }

    StatusCode::OK
}
