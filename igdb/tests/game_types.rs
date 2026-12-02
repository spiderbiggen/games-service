use igdb::models::{GameType, GameTypeId};
use igdb::{Limit, QueryBuilder};
use igdb_core::QueryFields;
use igdb_types::GameTypeFields;

mod common;

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new().all_fields();
    let game_types = dbg!(igdb.query(&builder).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new().sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(&builder).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_all_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .all_fields()
        .sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(&builder).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_core_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .fields(GameType::core_fields())
        .sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(&builder).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_core_fields_sorted_by_id_desc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .fields(GameType::core_fields())
        .sort_desc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(&builder).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn game_types_all_fields_sorted_by_id_desc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<GameType>::new()
        .all_fields()
        .sort_asc(&GameTypeFields::Id);
    let game_types = dbg!(igdb.query(&builder).await.unwrap());
    assert!(!game_types.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn named_game_type_ids_are_the_types_they_name() {
    let igdb = common::setup();
    let game_types = igdb
        .query(
            &QueryBuilder::<GameType>::new()
                .all_fields()
                .limit(Limit::MAX),
        )
        .await
        .unwrap();
    let name_of = |id: GameTypeId| {
        game_types
            .iter()
            .find(|game_type| game_type.id == id)
            .and_then(|game_type| game_type.r#type.as_deref())
    };

    assert_eq!(name_of(GameTypeId::MAIN_GAME), Some("Main Game"));
    assert_eq!(
        name_of(GameTypeId::STANDALONE_EXPANSION),
        Some("Standalone Expansion")
    );
    assert_eq!(name_of(GameTypeId::REMAKE), Some("Remake"));
    assert_eq!(name_of(GameTypeId::REMASTER), Some("Remaster"));
}
