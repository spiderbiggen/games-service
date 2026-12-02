use igdb::models::{Collection, CollectionFields, Game, GameFields};
use igdb::{Limit, QueryBuilder};
use igdb_core::QueryFields;

mod common;

#[ignore = "requires api key"]
#[tokio::test]
async fn collections_all_fields() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Collection>::new()
        .all_fields()
        .sort_asc(&CollectionFields::Id)
        .limit(Limit::new(50).unwrap());
    let collections = dbg!(igdb.query(&builder).await.unwrap());
    assert!(!collections.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn collections_core_fields_have_a_name_slug_and_games() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Collection>::new()
        .fields(Collection::core_fields())
        .sort_asc(&CollectionFields::Id)
        .limit(Limit::new(50).unwrap());
    let collections = igdb.query(&builder).await.unwrap();
    assert!(!collections.is_empty());
    assert!(
        collections
            .iter()
            .all(|c| c.name.is_some() && c.slug.is_some() && c.updated_at.is_some())
    );
    assert!(collections.iter().any(|c| !c.games.is_empty()));
}

/// `collections` is the field a game's series is in, not the older single `collection`.
#[ignore = "requires api key"]
#[tokio::test]
async fn games_report_their_collections() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new()
        .fields(&[GameFields::Name, GameFields::Collections])
        .limit(Limit::MAX);
    let games = igdb.query(&builder).await.unwrap();
    assert!(games.iter().any(|g| !g.collections.is_empty()));
}
