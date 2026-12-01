use igdb::QueryBuilder;
use igdb::models::Platform;
use igdb_core::QueryFields;
use igdb_types::PlatformFields;

mod common;

#[ignore = "requires api key"]
#[tokio::test]
async fn platforms() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Platform>::new().all_fields();
    let platforms = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!platforms.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn platforms_core_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Platform>::new()
        .fields(Platform::core_fields())
        .sort_asc(&PlatformFields::Id);
    let platforms = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!platforms.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn platforms_all_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Platform>::new()
        .all_fields()
        .sort_asc(&PlatformFields::Id);
    let platforms = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!platforms.is_empty());
}
