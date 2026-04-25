use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use data::{ListGamesQuery, SortField, SortOrder};
use serde::Deserialize;
use std::sync::Arc;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/games", get(list_games))
        .route("/games/{id}", get(get_game))
}

// ---------------------------------------------------------------------------
// Query parameter types
// ---------------------------------------------------------------------------

fn default_limit() -> u32 {
    20
}

const MAX_LIMIT: u32 = 500;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SortByParam {
    FirstReleaseDate,
    TotalRating,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OrderParam {
    Asc,
    Desc,
}

#[derive(Debug, Deserialize)]
pub struct ListGamesParams {
    #[serde(default = "default_limit")]
    limit: u32,
    #[serde(default)]
    offset: u32,
    kind: Option<u32>,
    name: Option<String>,
    genre_id: Option<u32>,
    platform_id: Option<u32>,
    sort_by: Option<SortByParam>,
    order: Option<OrderParam>,
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

/// `GET /games`
///
/// Query params:
/// - `limit` (default 20, max 500)
/// - `offset` (default 0)
/// - `kind` — filter by game type ID (0=Main, 1=DLC, 4=Standalone Expansion, 8=Remake, 9=Remaster)
/// - `name` — case-insensitive substring search on game name
/// - `sort_by` — `first_release_date` (default) or `total_rating`
/// - `order` — `desc` (default) or `asc`
///
/// To retrieve the top N games by popularity:
/// `GET /games?sort_by=total_rating&order=desc&limit=N`
async fn list_games(
    State(state): State<Arc<AppState>>,
    Query(params): Query<ListGamesParams>,
) -> impl IntoResponse {
    let limit = params.limit.min(MAX_LIMIT);
    let sort_by = match params.sort_by {
        Some(SortByParam::TotalRating) => SortField::TotalRating,
        _ => SortField::FirstReleaseDate,
    };
    let sort_order = match params.order {
        Some(OrderParam::Asc) => SortOrder::Asc,
        _ => SortOrder::Desc,
    };

    let query = ListGamesQuery {
        limit,
        offset: params.offset,
        kind: params.kind,
        name: params.name,
        genre_id: params.genre_id,
        platform_id: params.platform_id,
        sort_by,
        sort_order,
    };

    match data::list_games(&state.pool, query).await {
        Ok(games) => Json(serde_json::json!({ "games": games })).into_response(),
        Err(e) => {
            tracing::error!("list_games failed: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `GET /games/:id`
async fn get_game(State(state): State<Arc<AppState>>, Path(id): Path<u32>) -> impl IntoResponse {
    match data::get_game(&state.pool, id).await {
        Ok(Some(game)) => Json(game).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => {
            tracing::error!("get_game({id}) failed: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
