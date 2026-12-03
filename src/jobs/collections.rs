//! Collections (series), which are replaced in full on every run.

use crate::retry;
use data::PgPool;
use domain::{Collection, CollectionId, GameId};
use igdb::filter::Condition;
use igdb::models::{
    Collection as IgdbCollection, CollectionFields, CollectionId as IgdbCollectionId,
};
use igdb::{Igdb, Limit, QueryBuilder, QueryFields};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use tracing::info;

pub(super) async fn sync_collections(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let igdb_collections = fetch_all_collections(limit, |last_id| async move {
        let builder = collections_query(last_id, limit);
        retry::igdb_request(|| igdb.query(&builder)).await
    })
    .await?;
    let collections = collections_from_igdb(igdb_collections);

    let stored = data::collections::count(pool).await?;
    check_collections_replacement(collections.len(), stored)?;
    data::collections::replace_all(pool, &collections).await?;

    info!("synced {} collections", collections.len());
    Ok(())
}

/// Builds the query for the page of collections that follows `last_id`.
fn collections_query(last_id: u32, limit: Limit) -> QueryBuilder<IgdbCollection> {
    let filter = Condition::gt(CollectionFields::id, IgdbCollectionId(last_id));
    QueryBuilder::new()
        .fields(IgdbCollection::core_fields())
        .filter(&filter)
        .sort_asc(&CollectionFields::Id)
        .limit(limit)
}

/// Fetches every page of collections, paging by the last seen id so that
/// collections added or removed during the fetch don't shift the pages.
/// `fetch_page` must return the collections after the given id, sorted by id.
///
/// Fails if any page fails, so a partial result is never returned.
async fn fetch_all_collections<F, Fut, E>(
    limit: Limit,
    mut fetch_page: F,
) -> Result<Vec<IgdbCollection>, E>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<Vec<IgdbCollection>, E>>,
{
    let mut all = Vec::new();
    let mut last_id = 0;
    loop {
        let page = fetch_page(last_id).await?;
        let is_full = page.len() >= usize::from(limit.get());
        all.extend(page);
        match all.last() {
            Some(collection) if is_full => last_id = collection.id.0,
            _ => return Ok(all),
        }
    }
}

/// Converts collections that have a name and a slug, with each game once, in id order.
fn collections_from_igdb(src: Vec<IgdbCollection>) -> Vec<Collection> {
    let by_id: BTreeMap<u32, Collection> = src
        .into_iter()
        .filter_map(|c| {
            let game_ids: BTreeSet<NonZeroU32> = c.games.iter().map(|id| id.0).collect();
            let collection = Collection {
                id: CollectionId(c.id.0),
                name: c.name?.into(),
                slug: c.slug?.into(),
                game_ids: game_ids.into_iter().map(GameId).collect(),
            };
            Some((c.id.0, collection))
        })
        .collect();
    by_id.into_values().collect()
}

/// Decides whether a complete fetch may replace the stored collections, on the same
/// grounds as [`check_popularity_replacement`](super::popularity).
fn check_collections_replacement(fetched: usize, stored: u64) -> anyhow::Result<()> {
    anyhow::ensure!(fetched > 0, "IGDB returned no collections");
    let fetched = u64::try_from(fetched)?;
    anyhow::ensure!(
        fetched.saturating_mul(2) >= stored,
        "IGDB returned {fetched} collections, less than half of the {stored} stored"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    fn igdb_collection(id: u32, name: Option<&str>, games: &[u32]) -> IgdbCollection {
        let games: Vec<String> = games.iter().map(u32::to_string).collect();
        let name = name.map_or_else(String::new, |n| format!(r#""name":"{n}","#));
        serde_json::from_str(&format!(
            r#"{{"id":{id},{name}"slug":"slug-{id}","games":[{}]}}"#,
            games.join(",")
        ))
        .unwrap()
    }

    #[test]
    fn collections_keep_each_game_once_in_order() {
        let collections = collections_from_igdb(vec![
            igdb_collection(9, Some("Nine"), &[5, 3, 5]),
            igdb_collection(2, Some("Two"), &[]),
        ]);
        let summary: Vec<(u32, Vec<u32>)> = collections
            .iter()
            .map(|c| (c.id.0, c.game_ids.iter().map(|g| g.0.get()).collect()))
            .collect();
        assert_eq!(summary, [(2, vec![]), (9, vec![3, 5])]);
    }

    #[test]
    fn collection_without_a_name_is_dropped() {
        let collections = collections_from_igdb(vec![
            igdb_collection(1, None, &[1]),
            igdb_collection(2, Some("Two"), &[1]),
        ]);
        assert_eq!(collections.len(), 1);
        assert_eq!(collections[0].name, "Two");
    }

    #[test]
    fn collections_query_selects_the_page_after_an_id() {
        let query = collections_query(7, Limit::MAX).build();
        assert!(query.contains("where id > 7;"), "{query}");
        assert!(query.contains("sort id asc"), "{query}");
    }

    async fn fetch_collection_pages(
        limit: u16,
        pages: Vec<Result<Vec<IgdbCollection>, &'static str>>,
    ) -> (Result<Vec<IgdbCollection>, &'static str>, Vec<u32>) {
        let pages = Mutex::new(VecDeque::from(pages));
        let requested = Mutex::new(Vec::new());
        let result = fetch_all_collections(Limit::new(limit).unwrap(), |last_id| {
            requested.lock().unwrap().push(last_id);
            let page = pages.lock().unwrap().pop_front().unwrap_or(Ok(Vec::new()));
            async move { page }
        })
        .await;
        (result, requested.into_inner().unwrap())
    }

    fn collection_page(ids: &[u32]) -> Vec<IgdbCollection> {
        ids.iter()
            .map(|&id| igdb_collection(id, Some("Name"), &[]))
            .collect()
    }

    #[tokio::test]
    async fn collection_pages_continue_after_the_last_id_until_a_short_page() {
        let (result, requested) = fetch_collection_pages(
            2,
            vec![Ok(collection_page(&[1, 4])), Ok(collection_page(&[6]))],
        )
        .await;
        assert_eq!(result.unwrap().len(), 3);
        assert_eq!(requested, [0, 4]);
    }

    #[tokio::test]
    async fn a_failed_collection_page_fails_the_whole_fetch() {
        let (result, _) =
            fetch_collection_pages(2, vec![Ok(collection_page(&[1, 2])), Err("boom")]).await;
        assert_eq!(result.err(), Some("boom"));
    }

    #[test]
    fn empty_or_much_smaller_collections_never_replace() {
        assert!(check_collections_replacement(0, 0).is_err());
        assert!(check_collections_replacement(49, 100).is_err());
        assert!(check_collections_replacement(50, 100).is_ok());
        assert!(check_collections_replacement(1, 0).is_ok());
    }
}
