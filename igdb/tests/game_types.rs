use igdb::QueryBuilder;
use igdb::models::GameType;
use igdb_core::QueryFields;
use igdb_types::GameTypeFields;

mod common;

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new().all_fields();
    let game_types = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new().sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_all_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .all_fields()
        .sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_core_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .fields(GameType::core_fields())
        .sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_core_fields_sorted_by_id_desc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .fields(GameType::core_fields())
        .sort_desc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_all_fields_sorted_by_id_desc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .all_fields()
        .sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!game_types.is_empty());
}
