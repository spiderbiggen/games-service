use igdb::models::{GameType, GameTypeFields};
use igdb::{Igdb, Limit, QueryBuilder, QueryFields};
use std::env::var;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

fn client_id() -> &'static str {
    let client_id = var("IGDB_CLIENT_ID")
        .expect("IGDB_CLIENT_ID should be set as an environment variable")
        .into_boxed_str();
    Box::leak(client_id)
}

fn client_secret() -> &'static str {
    let client_secret = var("IGDB_CLIENT_SECRET")
        .expect("IGDB_CLIENT_ID should be set as an environment variable")
        .into_boxed_str();
    Box::leak(client_secret)
}

#[tokio::main]
async fn main() {
    let _ = dotenv::dotenv();
    let igdb = Igdb::new(client_id(), client_secret()).unwrap();

    let limit = Limit::MAX;
    let mut offset: u32 = 0;
    let mut builder = QueryBuilder::<GameType>::new()
        .fields(GameType::core_fields())
        .sort_asc(&GameTypeFields::Id)
        .limit(limit);
    let limit = u32::from(limit.get());

    let path: PathBuf = "./game_types.jsonl".into();
    let mut file = std::fs::File::create(&path).unwrap();

    let start = Instant::now();
    let mut interval = start;
    eprintln!("fetching game_types...");
    loop {
        let games = igdb.query(Some(&builder)).await.unwrap();
        let received = games.len();
        eprintln!("received {received} game_types in {:?}", interval.elapsed());
        interval = Instant::now();
        for game in games {
            serde_json::to_writer(&mut file, &game).unwrap();
            writeln!(&mut file).unwrap();
        }
        eprintln!(
            "wrote {received} game_types in {:?}. total = {} in {:?} ",
            interval.elapsed(),
            offset as usize + received,
            start.elapsed()
        );
        interval = Instant::now();
        if received < limit as usize {
            break;
        }
        offset += limit;
        builder = builder.offset(offset);
    }
    println!("took {:?}\n see {}", start.elapsed(), path.display());
}
