use crate::errors::Error;
use crate::state::WebhookSecret;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use data::PgPool;
use igdb::Igdb;
use serde::Deserialize;
use std::num::NonZeroU32;

/// Header in which IGDB sends the webhook secret.
pub const SECRET_HEADER: &str = "x-secret";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebhookMethod {
    Create,
    Update,
    Delete,
}

#[derive(Debug, Deserialize)]
pub struct WebhookQuery {
    method: WebhookMethod,
}

/// Minimal payload — IGDB sends the full entity but we only need the ID.
#[derive(Debug, Deserialize)]
pub struct WebhookPayload {
    id: NonZeroU32,
}

/// `POST /v1/webhooks/igdb/games?method=create|update|delete`
///
/// Validates the `X-Secret` header, then upserts or deletes the game in the local database.
/// Every request is rejected with `401 Unauthorized` if no secret is configured.
/// Responds with `200 OK` immediately: IGDB counts a response that takes over 15
/// seconds as failed, and deactivates a webhook after 5 failures.
pub async fn games(
    State(secret): State<WebhookSecret>,
    State(igdb): State<Igdb>,
    State(pool): State<PgPool>,
    Query(query): Query<WebhookQuery>,
    headers: HeaderMap,
    Json(payload): Json<WebhookPayload>,
) -> Result<StatusCode, Error> {
    let provided = headers.get(SECRET_HEADER).and_then(|v| v.to_str().ok());
    if !secret.authorizes(provided) {
        return Err(Error::Unauthorized);
    }

    let id = payload.id;
    match query.method {
        WebhookMethod::Create | WebhookMethod::Update => {
            tokio::spawn(async move {
                if let Err(e) = crate::jobs::games::sync_single_game(&igdb, &pool, id).await {
                    tracing::error!("webhook sync failed for game {id}: {e}");
                }
            });
        }
        WebhookMethod::Delete => {
            tokio::spawn(async move {
                if let Err(e) = data::games::delete(&pool, id).await {
                    tracing::error!("webhook delete failed for game {id}: {e}");
                }
            });
        }
    }

    Ok(StatusCode::OK)
}
