use crate::AppState;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use std::num::NonZeroU32;
use std::sync::Arc;

/// Header in which IGDB sends the webhook secret.
pub const SECRET_HEADER: &str = "x-secret";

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
/// Every request is rejected with `401 Unauthorized` if no secret is configured.
/// Responds with `200 OK` immediately; IGDB retries on non-2xx.
///
/// Note: IGDB webhooks require a paid plan. Configure `IGDB_WEBHOOK_SECRET` in the environment.
async fn handle_webhook(
    State(state): State<Arc<AppState>>,
    Query(query): Query<WebhookQuery>,
    headers: HeaderMap,
    Json(payload): Json<WebhookPayload>,
) -> impl IntoResponse {
    let provided = headers.get(SECRET_HEADER).and_then(|v| v.to_str().ok());
    if !is_authorized(state.webhook_secret.as_deref(), provided) {
        return StatusCode::UNAUTHORIZED;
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

/// Whether the webhook is enabled, which requires a secret that isn't blank.
pub fn is_configured(secret: Option<&str>) -> bool {
    secret.is_some_and(|secret| !secret.trim().is_empty())
}

/// Whether a request may use the webhook. Nothing is authorized while the webhook
/// is disabled.
fn is_authorized(expected: Option<&str>, provided: Option<&str>) -> bool {
    is_configured(expected) && provided == expected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_secret_is_authorized() {
        assert!(is_authorized(Some("secret"), Some("secret")));
    }

    #[test]
    fn wrong_or_missing_secret_is_rejected() {
        assert!(!is_authorized(Some("secret"), Some("wrong")));
        assert!(!is_authorized(Some("secret"), Some("")));
        assert!(!is_authorized(Some("secret"), None));
    }

    #[test]
    fn unconfigured_secret_rejects_everything() {
        assert!(!is_authorized(None, None));
        assert!(!is_authorized(None, Some("")));
        assert!(!is_authorized(None, Some("secret")));
    }

    #[test]
    fn blank_secret_rejects_everything() {
        for blank in ["", "  "] {
            assert!(!is_authorized(Some(blank), None));
            assert!(!is_authorized(Some(blank), Some(blank)));
        }
    }
}
