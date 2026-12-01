use igdb::models::{PopularityPrimitive, PopularityPrimitiveFields};
use igdb::{Condition, Limit, QueryBuilder, QueryFields};

mod common;

#[ignore = "requires api key"]
#[tokio::test]
async fn playing_primitives_page_by_id() {
    const PLAYING: u32 = 3;
    let igdb = common::setup();
    let page_after = |last_id: u32| {
        let filter = Condition::eq(&PopularityPrimitiveFields::PopularityType, PLAYING)
            .and(Condition::gt(&PopularityPrimitiveFields::Id, last_id));
        QueryBuilder::<PopularityPrimitive>::new()
            .fields(PopularityPrimitive::core_fields())
            .filter(&filter)
            .sort_asc(&PopularityPrimitiveFields::Id)
            .limit(Limit::MAX)
    };

    let first = igdb
        .popularity_primitives(Some(&page_after(0)))
        .await
        .unwrap();
    assert_eq!(first.len(), usize::from(Limit::MAX.get()));
    assert!(first.is_sorted_by_key(|p| p.id));
    assert!(first.iter().all(|p| {
        p.popularity_type == Some(PLAYING) && p.game_id.is_some() && p.value.is_some()
    }));

    let last_id = first.last().unwrap().id;
    let second = igdb
        .popularity_primitives(Some(&page_after(last_id)))
        .await
        .unwrap();
    assert!(!second.is_empty());
    assert!(second.iter().all(|p| p.id > last_id));
}
