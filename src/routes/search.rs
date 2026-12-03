use crate::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use std::sync::Arc;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/search", get(search))
}

fn default_limit() -> u32 {
    10
}

const MAX_LIMIT: u32 = 50;

#[derive(Debug, Deserialize)]
pub struct SearchParams {
    name: String,
    #[serde(default = "default_limit")]
    limit: u32,
}

/// `GET /api/v1/search`
///
/// Searches games and collections (series) by name in one ranked list, so that a
/// search box needs a single request.
///
/// Query params:
/// - `name` — required; case- and accent-insensitive substring of the name, matched literally
/// - `limit` (default 10, max 50)
///
/// Each result has a `type`, `game` or `collection`. Games with the erotic theme are
/// never listed, and neither are collections without a listed game.
async fn search(
    State(state): State<Arc<AppState>>,
    Query(params): Query<SearchParams>,
) -> impl IntoResponse {
    if params.name.trim().is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match data::search::by_name(&state.pool, &params.name, params.limit.min(MAX_LIMIT)).await {
        Ok(results) => Json(serde_json::json!({ "results": results })).into_response(),
        Err(e) => {
            tracing::error!("search failed: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Uri;

    fn parse(query: &str) -> Option<SearchParams> {
        let uri: Uri = format!("/search?{query}").parse().unwrap();
        Query::<SearchParams>::try_from_uri(&uri)
            .ok()
            .map(|Query(params)| params)
    }

    #[test]
    fn name_is_required() {
        assert!(parse("").is_none());
        assert!(parse("limit=5").is_none());
    }

    #[test]
    fn limit_defaults_to_ten() {
        let params = parse("name=pok%C3%A9mon").unwrap();
        assert_eq!(params.name, "pokémon");
        assert_eq!(params.limit, 10);
    }

    #[test]
    fn name_with_like_wildcards_is_kept_as_typed() {
        assert_eq!(parse("name=100%25_a").unwrap().name, "100%_a");
    }

    #[test]
    fn invalid_limit_is_rejected() {
        assert!(parse("name=a&limit=-1").is_none());
        assert!(parse("name=a&limit=many").is_none());
    }
}
