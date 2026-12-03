use crate::errors::Error;
use axum::Json;
use axum::extract::{Query, State};
use data::PgPool;
use domain::SearchResult;
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Serialize)]
pub struct SearchResults {
    results: Vec<SearchResult>,
}

/// `GET /v1/search`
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
pub async fn by_name(
    State(pool): State<PgPool>,
    Query(params): Query<SearchParams>,
) -> Result<Json<SearchResults>, Error> {
    if params.name.trim().is_empty() {
        return Err(Error::BadRequest);
    }
    let results = data::search::by_name(&pool, &params.name, params.limit.min(MAX_LIMIT)).await?;
    Ok(Json(SearchResults { results }))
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
