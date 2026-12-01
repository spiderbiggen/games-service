use igdb::models::Game;
use igdb::{Limit, QueryBuilder};
use igdb_core::QueryFields;
use igdb_types::GameFields;

mod common;

#[ignore = "requires api key"]
#[tokio::test]
async fn games() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new().all_fields();
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_search_finds_names_with_quotes_and_backslashes() {
    let igdb = common::setup();
    for name in [
        r#"Basic Parade or: "you should be depressed.""#,
        r"Evo\Wave",
    ] {
        let builder = QueryBuilder::<Game>::new()
            .fields(&[GameFields::Name])
            .search(name);

        let games = igdb.query(Some(&builder)).await.unwrap();

        assert!(
            games.iter().any(|game| game.name.as_deref() == Some(name)),
            "{name}: {games:?}"
        );
    }
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_search_text_cannot_change_the_query() {
    let igdb = common::setup();
    let search = |text| {
        QueryBuilder::<Game>::new()
            .fields(&[GameFields::Name])
            .search(text)
    };

    // Unescaped, this would search for "zelda" with an offset, and find games.
    let builder = search(r#"zelda"; offset 3; search "zelda"#);
    let games = igdb.query(Some(&builder)).await.unwrap();
    assert!(games.is_empty(), "{games:?}");

    // Unescaped, this would be rejected.
    igdb.query(Some(&search(r"zelda\"))).await.unwrap();
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_franchise_ids_can_be_read() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new()
        .fields(&[GameFields::Franchise, GameFields::Franchises])
        .filter_raw("franchise != null")
        .limit(Limit::MAX);

    let games = igdb.query(Some(&builder)).await.unwrap();

    assert!(!games.is_empty());
    assert!(games.iter().all(|game| game.franchise.is_some()));
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_max_offset() {
    const LIMIT: Limit = Limit::new(10).unwrap();
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new()
        .sort_asc(&GameFields::Id)
        .limit(LIMIT)
        .offset(u32::MAX);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new().sort_asc(&GameFields::Id);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_all_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new()
        .all_fields()
        .sort_asc(&GameFields::Id);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_core_fields_sorted_by_id_asc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new()
        .fields(Game::core_fields())
        .sort_asc(&GameFields::Id);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_core_fields_sorted_by_id_desc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new()
        .fields(Game::core_fields())
        .sort_desc(&GameFields::Id);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_all_fields_sorted_by_id_desc() {
    let igdb = common::setup();
    let builder = QueryBuilder::<Game>::new()
        .all_fields()
        .sort_asc(&GameFields::Id);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_released_all_fields_sorted_by_release_desc() {
    let igdb = common::setup();
    let now = chrono::Utc::now();
    let builder = QueryBuilder::<Game>::new()
        .all_fields()
        .filter_raw(format!(
            "first_release_date < {} & game_type = (0,4,8,9)",
            now.timestamp()
        ))
        .sort_desc(&GameFields::FirstReleaseDate);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    assert!(!games.is_empty());
}

#[ignore = "requires api key"]
#[tokio::test]
async fn games_released_core_fields_sorted_by_release_desc() {
    const LIMIT: Limit = Limit::new(500).unwrap();

    let igdb = common::setup();
    let now = chrono::Utc::now();
    let builder = QueryBuilder::<Game>::new()
        .fields(Game::core_fields())
        .fields(&[GameFields::Summary, GameFields::Cover, GameFields::Artworks])
        .filter_raw(format!(
            "first_release_date < {} & game_type = (0,4,8,9)",
            now.timestamp()
        ))
        .limit(LIMIT)
        .sort_desc(&GameFields::FirstReleaseDate);
    let games = dbg!(igdb.query(Some(&builder)).await.unwrap());
    println!("{}", games.len());
    assert!(!games.is_empty());
}
