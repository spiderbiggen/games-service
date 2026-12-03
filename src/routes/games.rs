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
    Popularity,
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
    multiplayer: Option<bool>,
    genre_id: Option<u32>,
    platform_id: Option<u32>,
    collection_id: Option<u32>,
    sort_by: Option<SortByParam>,
    order: Option<OrderParam>,
}

impl From<ListGamesParams> for ListGamesQuery {
    fn from(params: ListGamesParams) -> Self {
        let sort_by = match params.sort_by {
            Some(SortByParam::TotalRating) => SortField::TotalRating,
            Some(SortByParam::Popularity) => SortField::Popularity,
            Some(SortByParam::FirstReleaseDate) | None => SortField::FirstReleaseDate,
        };
        let sort_order = match params.order {
            Some(OrderParam::Asc) => SortOrder::Asc,
            Some(OrderParam::Desc) | None => SortOrder::Desc,
        };

        ListGamesQuery {
            limit: params.limit.min(MAX_LIMIT),
            offset: params.offset,
            kind: params.kind,
            name: params.name,
            multiplayer: params.multiplayer,
            genre_id: params.genre_id,
            platform_id: params.platform_id,
            collection_id: params.collection_id,
            sort_by,
            sort_order,
        }
    }
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

/// `GET /api/v1/games`
///
/// Query params:
/// - `limit` (default 20, max 500)
/// - `offset` (default 0)
/// - `kind` — filter by game type ID (0=Main, 1=DLC, 4=Standalone Expansion, 8=Remake, 9=Remaster)
/// - `name` — case-insensitive substring search on game name, matched literally
/// - `collection_id` — only the games of this collection (series)
/// - `multiplayer` — `true` for multiplayer games only, `false` for all other games
/// - `sort_by` — `first_release_date` (default), `total_rating` or `popularity`
/// - `order` — `desc` (default) or `asc`; only applies to `first_release_date`
///
/// Games with the erotic theme are never listed.
///
/// To retrieve the top N games by popularity:
/// `GET /api/v1/games?sort_by=popularity&limit=N`
async fn list_games(
    State(state): State<Arc<AppState>>,
    Query(params): Query<ListGamesParams>,
) -> impl IntoResponse {
    match data::list_games(&state.pool, params.into()).await {
        Ok(games) => Json(serde_json::json!({ "games": games })).into_response(),
        Err(e) => {
            tracing::error!("list_games failed: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `GET /api/v1/games/{id}`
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Uri;

    fn parse(query: &str) -> Option<ListGamesQuery> {
        let uri: Uri = format!("/games?{query}").parse().unwrap();
        Query::<ListGamesParams>::try_from_uri(&uri)
            .ok()
            .map(|Query(params)| params.into())
    }

    #[test]
    fn defaults_apply_without_parameters() {
        let query = parse("").unwrap();
        assert_eq!(query.limit, 20);
        assert_eq!(query.multiplayer, None);
        assert_eq!(query.sort_by, SortField::FirstReleaseDate);
        assert_eq!(query.sort_order, SortOrder::Desc);
    }

    #[test]
    fn every_sort_is_mapped() {
        for (param, expected) in [
            ("first_release_date", SortField::FirstReleaseDate),
            ("total_rating", SortField::TotalRating),
            ("popularity", SortField::Popularity),
        ] {
            assert_eq!(
                parse(&format!("sort_by={param}")).unwrap().sort_by,
                expected
            );
        }
    }

    #[test]
    fn multiplayer_accepts_true_and_false() {
        assert_eq!(parse("multiplayer=true").unwrap().multiplayer, Some(true));
        assert_eq!(parse("multiplayer=false").unwrap().multiplayer, Some(false));
    }

    #[test]
    fn invalid_values_are_rejected() {
        for query in [
            "multiplayer=1",
            "multiplayer=yes",
            "multiplayer=",
            "sort_by=popular",
        ] {
            assert!(parse(query).is_none(), "{query}");
        }
    }

    #[test]
    fn bot_requests_are_understood() {
        let popular = parse("sort_by=popularity&multiplayer=true&limit=100").unwrap();
        assert_eq!(popular.limit, 100);
        assert_eq!(popular.multiplayer, Some(true));

        let search = parse("name=100%25_a&sort_by=popularity&limit=25").unwrap();
        assert_eq!(search.name.as_deref(), Some("100%_a"));
        assert_eq!(search.sort_by, SortField::Popularity);
    }

    #[test]
    fn collection_is_an_optional_filter() {
        assert_eq!(parse("").unwrap().collection_id, None);
        assert_eq!(parse("collection_id=314").unwrap().collection_id, Some(314));
        assert!(parse("collection_id=pokemon").is_none());
    }

    #[test]
    fn limit_is_capped() {
        assert_eq!(parse("limit=501").unwrap().limit, MAX_LIMIT);
    }
}
