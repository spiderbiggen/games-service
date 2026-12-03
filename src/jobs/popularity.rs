//! Popularity, which is replaced in full on every run.

use crate::retry;
use data::PgPool;
use domain::{GameId, GamePopularity};
use igdb::filter::Condition;
use igdb::models::{
    PopularityPrimitive, PopularityPrimitiveFields, PopularityPrimitiveId, PopularityTypeId,
};
use igdb::{Igdb, Limit, QueryBuilder, QueryFields};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use tracing::info;

pub(super) async fn sync_popularity(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let primitives = fetch_all_popularity(limit, |last_id| async move {
        let builder = popularity_query(last_id, limit);
        retry::igdb_request(|| igdb.query(&builder)).await
    })
    .await?;
    let popularity = popularity_from_igdb(primitives);

    let stored = data::popularity::count(pool).await?;
    check_popularity_replacement(popularity.len(), stored)?;
    data::popularity::replace_all(pool, &popularity).await?;

    info!("synced popularity of {} games", popularity.len());
    Ok(())
}

/// Builds the query for the page of popularity values that follows `last_id`.
fn popularity_query(last_id: u32, limit: Limit) -> QueryBuilder<PopularityPrimitive> {
    let filter = Condition::eq(
        PopularityPrimitiveFields::popularity_type,
        PopularityTypeId::PLAYING,
    )
    .and(Condition::gt(
        PopularityPrimitiveFields::id,
        PopularityPrimitiveId(last_id),
    ));
    QueryBuilder::new()
        .fields(PopularityPrimitive::core_fields())
        .filter(&filter)
        .sort_asc(&PopularityPrimitiveFields::Id)
        .limit(limit)
}

/// Fetches every page of values, paging by the last seen id so that values added
/// or removed during the fetch don't shift the pages. `fetch_page` must return
/// the values after the given id, sorted by id.
///
/// Fails if any page fails, so a partial result is never returned.
async fn fetch_all_popularity<F, Fut, E>(
    limit: Limit,
    mut fetch_page: F,
) -> Result<Vec<PopularityPrimitive>, E>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<Vec<PopularityPrimitive>, E>>,
{
    let mut all = Vec::new();
    let mut last_id = 0;
    loop {
        let page = fetch_page(last_id).await?;
        let is_full = page.len() >= usize::from(limit.get());
        all.extend(page);
        match all.last() {
            Some(primitive) if is_full => last_id = primitive.id.0,
            _ => return Ok(all),
        }
    }
}

/// Converts popularity values to one per game, ordered by game id. Values without
/// a game id or a positive value carry no information and are dropped.
fn popularity_from_igdb(src: Vec<PopularityPrimitive>) -> Vec<GamePopularity> {
    let by_game: BTreeMap<NonZeroU32, f64> = src
        .into_iter()
        .filter_map(|p| {
            let game_id = p.game_id?.0;
            let value = p.value.filter(|v| v.is_finite() && *v > 0.0)?;
            Some((game_id, value))
        })
        .collect();

    by_game
        .into_iter()
        .map(|(game_id, popularity)| GamePopularity {
            game_id: GameId(game_id),
            popularity,
        })
        .collect()
}

/// Decides whether a complete fetch may replace the stored popularity values.
///
/// An empty or much smaller result more likely means IGDB's data is incomplete
/// than that so many games lost their popularity.
fn check_popularity_replacement(fetched: usize, stored: u64) -> anyhow::Result<()> {
    anyhow::ensure!(fetched > 0, "IGDB returned no popularity values");
    let fetched = u64::try_from(fetched)?;
    anyhow::ensure!(
        fetched.saturating_mul(2) >= stored,
        "IGDB returned {fetched} popularity values, less than half of the {stored} stored"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};

    fn timestamp(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    fn primitive(id: u32, game_id: Option<u32>, value: Option<f64>) -> PopularityPrimitive {
        PopularityPrimitive {
            id: PopularityPrimitiveId(id),
            game_id: game_id.map(|id| igdb::models::GameId(NonZeroU32::new(id).unwrap())),
            popularity_type: Some(PopularityTypeId::PLAYING),
            value,
            calculated_at: None,
        }
    }

    fn page(ids: impl IntoIterator<Item = u32>) -> Vec<PopularityPrimitive> {
        ids.into_iter()
            .map(|id| primitive(id, Some(id), Some(0.5)))
            .collect()
    }

    /// Fetches from `pages` with a page size of 2, recording the requested ids.
    async fn fetch_pages(
        pages: Vec<Result<Vec<PopularityPrimitive>, &'static str>>,
    ) -> (Result<Vec<u32>, &'static str>, Vec<u32>) {
        let mut pages = pages.into_iter();
        let mut requested = Vec::new();
        let result = fetch_all_popularity(Limit::new(2).unwrap(), |last_id| {
            requested.push(last_id);
            std::future::ready(pages.next().unwrap())
        })
        .await
        .map(|all| all.iter().map(|p| p.id.0).collect());
        (result, requested)
    }

    #[tokio::test]
    async fn pages_continue_after_the_last_id_until_a_short_page() {
        let (result, requested) =
            fetch_pages(vec![Ok(page([3, 7])), Ok(page([8, 20])), Ok(page([21]))]).await;
        assert_eq!(result.unwrap(), [3, 7, 8, 20, 21]);
        assert_eq!(requested, [0, 7, 20]);
    }

    #[tokio::test]
    async fn an_empty_page_ends_the_fetch() {
        let (result, requested) = fetch_pages(vec![Ok(page([3, 7])), Ok(page([]))]).await;
        assert_eq!(result.unwrap(), [3, 7]);
        assert_eq!(requested, [0, 7]);
    }

    #[tokio::test]
    async fn a_failed_page_fails_the_whole_fetch() {
        let (result, _) = fetch_pages(vec![Ok(page([3, 7])), Err("unavailable")]).await;
        assert_eq!(result, Err("unavailable"));
    }

    #[test]
    fn popularity_has_one_value_per_game() {
        let popularity = popularity_from_igdb(vec![
            primitive(1, Some(20), Some(0.25)),
            primitive(2, Some(10), Some(0.5)),
            primitive(3, Some(20), Some(0.75)),
        ]);
        let values: Vec<(u32, f64)> = popularity
            .iter()
            .map(|p| (p.game_id.0.get(), p.popularity))
            .collect();
        assert_eq!(values, [(10, 0.5), (20, 0.75)]);
    }

    #[test]
    fn popularity_without_information_is_dropped() {
        let popularity = popularity_from_igdb(vec![
            primitive(1, None, Some(0.5)),
            primitive(3, Some(3), None),
            primitive(4, Some(4), Some(0.0)),
            primitive(5, Some(5), Some(-1.0)),
            primitive(6, Some(6), Some(f64::NAN)),
        ]);
        assert!(popularity.is_empty());
    }

    #[test]
    fn popularity_value_is_read_from_igdb_json() {
        let primitive: PopularityPrimitive = serde_json::from_str(
            r#"{"id":4434,"game_id":17269,"popularity_type":3,
                "value":0.007328996874158,"calculated_at":1795914271}"#,
        )
        .unwrap();
        assert_eq!(primitive.game_id.map(|id| id.0.get()), Some(17269));
        assert_eq!(primitive.value, Some(0.007_328_996_874_158));
        assert_eq!(primitive.calculated_at, Some(timestamp(1_795_914_271)));
    }

    #[test]
    fn empty_popularity_never_replaces() {
        assert!(check_popularity_replacement(0, 0).is_err());
        assert!(check_popularity_replacement(0, 100).is_err());
    }

    #[test]
    fn much_smaller_popularity_does_not_replace() {
        assert!(check_popularity_replacement(49, 100).is_err());
        assert!(check_popularity_replacement(50, 101).is_err());
    }

    #[test]
    fn complete_popularity_replaces() {
        assert!(check_popularity_replacement(1, 0).is_ok());
        assert!(check_popularity_replacement(50, 100).is_ok());
        assert!(check_popularity_replacement(200, 100).is_ok());
    }

    #[test]
    fn popularity_query_selects_playing_values_after_an_id() {
        let query = popularity_query(7, Limit::MAX).build();
        assert!(
            query.contains("where popularity_type = 3 & id > 7;"),
            "{query}"
        );
        assert!(query.contains("sort id asc;"), "{query}");
        assert!(query.contains("limit 500;"), "{query}");
    }
}
