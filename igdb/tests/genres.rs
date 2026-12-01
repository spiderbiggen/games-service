use igdb::QueryBuilder;
use igdb::models::Genre;
use igdb_core::QueryFields;
use igdb_types::GenreFields;

mod common;

#[ignore = "requires api key"]
#[tokio::test]
async fn genres() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Genre>::new().all_fields();
    let genres = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!genres.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn genres_core_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Genre>::new()
        .fields(Genre::core_fields())
        .sort_asc(&GenreFields::Id);
    let genres = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!genres.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn genres_all_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Genre>::new()
        .all_fields()
        .sort_asc(&GenreFields::Id);
    let genres = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!genres.is_empty());
}
