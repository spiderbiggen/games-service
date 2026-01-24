use std::env::var;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use igdb::{Igdb, Limit, QueryBuilder};
use igdb::models::Game;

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

    let now = chrono::Utc::now();

    let limit = Limit::MAX;
    let mut offset: u32 = 0;
    let mut builder = QueryBuilder::new()
        .fields(Game::core_fields())
        .expect("no nested fields")
        .fields(&["first_release_date"])
        .expect("no nested fields")
        .filter(format!(
            "first_release_date < {} & game_type = (0,4,8,9)",
            now.timestamp()
        ))
        .limit(limit)
        .sort_desc("first_release_date");
    let limit = u32::from(limit.get());

    let path: PathBuf = "./games_desc.jsonl".into();
    let mut file = std::fs::File::create(&path).unwrap();

    let start = Instant::now();
    let mut interval = start;
    eprintln!("fetching games...");
    loop {
        let games = igdb.games(Some(&builder)).await.unwrap();
        let received = games.len();
        eprintln!("received {received} games in {:?}", interval.elapsed());
        interval = Instant::now();
        for game in games {
            serde_json::to_writer(&mut file, &game).unwrap();
            writeln!(&mut file).unwrap();
        }
        eprintln!("wrote {received} games in {:?}. total = {} in {:?} ", interval.elapsed(), offset as usize + received, start.elapsed());
        interval = Instant::now();
        if received < limit as usize {
            break;
        }
        offset += limit;
        builder = builder.offset(offset);
    }
    println!("took {:?}\n see {}", start.elapsed(), path.display());
}