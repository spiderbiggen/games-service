use chrono::DateTime;
use igdb::models::{Game, GameFields, GameId, GenreId};
use igdb::{Condition, Filter, Limit, QueryBuilder};

mod common;

/// The games matching `filter`, with the fields these tests check.
async fn games(filter: Filter<Game>) -> Vec<Game> {
    let builder = QueryBuilder::new()
        .fields(&[
            GameFields::Name,
            GameFields::Genres,
            GameFields::FirstReleaseDate,
            GameFields::Rating,
        ])
        .filter(&filter)
        .limit(Limit::new(50).unwrap());
    common::setup().query(&builder).await.unwrap()
}

/// Checks that `filter` finds games, and that each of their names passes `check`.
async fn assert_names(filter: Filter<Game>, check: impl Fn(&str) -> bool) {
    let rendered = filter.render();
    let games = games(filter).await;
    assert!(!games.is_empty(), "{rendered}");
    for game in games {
        let name = game.name.as_deref().unwrap_or_default();
        assert!(check(name), "{rendered}: {name}");
    }
}

#[ignore = "requires api key"]
#[tokio::test]
async fn text_filters() {
    let witcher = "The Witcher 3: Wild Hunt";
    assert_names(Condition::eq(GameFields::name, witcher), |name| {
        name == witcher
    })
    .await;
    let lowercase = witcher.to_lowercase();
    assert!(
        games(Condition::eq(GameFields::name, &lowercase))
            .await
            .is_empty()
    );
    assert_names(
        Condition::eq_ignore_case(GameFields::name, &lowercase),
        |name| name.eq_ignore_ascii_case(witcher),
    )
    .await;
    assert_names(
        Condition::starts_with_ignore_case(GameFields::name, "the witcher 3"),
        |name| name.to_lowercase().starts_with("the witcher 3"),
    )
    .await;
    assert_names(
        Condition::ends_with_ignore_case(GameFields::name, "wild hunt"),
        |name| name.to_lowercase().ends_with("wild hunt"),
    )
    .await;
    assert_names(
        Condition::contains_ignore_case(GameFields::name, "witcher 3: wild"),
        |name| name.to_lowercase().contains("witcher 3: wild"),
    )
    .await;
    assert_names(
        Condition::any_of(GameFields::slug, ["the-witcher-3-wild-hunt", "doom"]),
        |name| name == witcher || name.eq_ignore_ascii_case("doom"),
    )
    .await;
}

#[ignore = "requires api key"]
#[tokio::test]
async fn text_filters_take_special_characters_literally() {
    let quoted = r#"Basic Parade or: "you should be depressed.""#;
    assert_names(Condition::eq(GameFields::name, quoted), |name| {
        name == quoted
    })
    .await;
    assert_names(
        Condition::contains_ignore_case(GameFields::name, r#""you should be"#),
        |name| name.contains(r#""you should be"#),
    )
    .await;
    assert_names(Condition::eq(GameFields::name, "M*A*S*H"), |name| {
        name == "M*A*S*H"
    })
    .await;
    assert_names(
        Condition::contains_ignore_case(GameFields::name, "*"),
        |name| name.contains('*'),
    )
    .await;
    // IGDB doesn't find a backslash with `=`, only with `~`.
    assert_names(
        Condition::eq_ignore_case(GameFields::name, r"evo\wave"),
        |name| name == r"Evo\Wave",
    )
    .await;
}

#[ignore = "requires api key"]
#[tokio::test]
async fn number_time_and_id_filters() {
    let id = GameId(1942.try_into().unwrap());
    assert_names(Condition::eq(GameFields::id, id), |name| {
        name == "The Witcher 3: Wild Hunt"
    })
    .await;

    let start = DateTime::from_timestamp(1_000_000_000, 0).unwrap();
    let end = DateTime::from_timestamp(1_100_000_000, 0).unwrap();
    let found = games(
        Condition::gte(GameFields::first_release_date, start)
            .and(Condition::lt(GameFields::first_release_date, end))
            .and(Condition::gt(GameFields::rating, 70)),
    )
    .await;
    assert!(!found.is_empty());
    for game in found {
        let released = game.first_release_date.unwrap();
        assert!(start <= released && released < end, "{game:?}");
        assert!(game.rating.unwrap() > 70.0, "{game:?}");
    }
}

#[ignore = "requires api key"]
#[tokio::test]
async fn list_filters() {
    let ids = |game: &Game| game.genres.iter().map(|genre| genre.0).collect::<Vec<_>>();

    let any = games(Condition::any_of(
        GameFields::genres,
        [GenreId(12), GenreId(31)],
    ))
    .await;
    assert!(!any.is_empty());
    assert!(
        any.iter()
            .all(|game| ids(game).contains(&12) || ids(game).contains(&31))
    );

    let all = games(Condition::all_of(GameFields::genres, [12, 31].map(GenreId))).await;
    assert!(!all.is_empty());
    assert!(
        all.iter()
            .all(|game| ids(game).contains(&12) && ids(game).contains(&31))
    );

    let exactly = games(Condition::exclusive(GameFields::genres, [GenreId(12)])).await;
    assert!(!exactly.is_empty());
    assert!(exactly.iter().all(|game| ids(game) == [12]));

    let none = games(
        Condition::none_of(GameFields::genres, [GenreId(12)])
            .and(Condition::is_not_null(GameFields::genres)),
    )
    .await;
    assert!(!none.is_empty());
    assert!(none.iter().all(|game| !ids(game).contains(&12)));
}
