use igdb::filter::Condition;
use igdb::models::{Game, GameFields, GameTypeId};
use igdb::{Igdb, Limit, QueryBuilder, QueryFields};
use jiff::Timestamp;
use jiff::civil::date;
use jiff::tz::TimeZone;
use std::env::var;
use std::io::BufWriter;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use tokio::sync::mpsc;

fn client_id() -> String {
    var("IGDB_CLIENT_ID").expect("IGDB_CLIENT_ID should be set as an environment variable")
}

fn client_secret() -> String {
    var("IGDB_CLIENT_SECRET").expect("IGDB_CLIENT_SECRET should be set as an environment variable")
}

fn start_of_year(year: i16) -> Timestamp {
    TimeZone::UTC
        .to_timestamp(date(year, 1, 1).at(0, 0, 0, 0))
        .expect("the start of the year should be a valid timestamp")
}

#[tokio::main]
async fn main() {
    let _ = dotenv::dotenv();

    let igdb = Igdb::new(client_id(), client_secret()).unwrap();

    let start = start_of_year(2025);
    let end = start_of_year(2026);

    let limit = Limit::MAX;
    let filter = Condition::gte(GameFields::first_release_date, start)
        .and(Condition::lt(GameFields::first_release_date, end))
        .and(Condition::any_of(
            GameFields::game_type,
            [
                GameTypeId::MAIN_GAME,
                GameTypeId::STANDALONE_EXPANSION,
                GameTypeId::REMAKE,
                GameTypeId::REMASTER,
            ],
        ))
        .and(Condition::is_null(GameFields::version_parent));
    let builder = QueryBuilder::new()
        .fields(Game::core_fields())
        .fields(&[
            GameFields::FirstReleaseDate,
            GameFields::GameType,
            GameFields::Artworks,
            GameFields::Cover,
        ])
        .filter(&filter)
        .limit(limit);
    let limit = u32::from(limit.get());

    // The default rate limit is 4 requests per second.
    // Each request takes roughly half a second, with a limit::MAX (500)
    // Therefor 4 at a time should saturate the rate limit just fine.
    let concurrency = 4u32;
    let (tx, mut rx) = mpsc::channel::<Vec<Game>>(concurrency as usize);

    let start = Instant::now();
    println!("fetching games...");
    let offset_dx = concurrency * limit;
    for i in 0..concurrency {
        let thread_id = i;
        let igdb = igdb.clone();
        let tx = tx.clone();

        let mut offset = limit * i;
        let mut builder = builder.clone().offset(offset);
        tokio::spawn(async move {
            let mut interval = Instant::now();
            loop {
                let games = igdb.query(&builder).await.unwrap();
                let received = games.len();
                println!(
                    "[{thread_id}] received {received} games in {:?} [{offset}..{}]",
                    interval.elapsed(),
                    offset as usize + received,
                );
                tx.send(games).await.unwrap();
                if received < limit as usize {
                    break;
                }
                offset += offset_dx;
                builder = builder.offset(offset);
                interval = Instant::now();
            }
        });
    }
    drop(builder);
    drop(tx);

    let mut accumulator: Vec<Game> = Vec::with_capacity(10_000);
    while let Some(games) = rx.recv().await {
        accumulator.extend(games);
    }

    let total_games = accumulator.len();
    accumulator.sort_by(|a, b| a.first_release_date.cmp(&b.first_release_date).reverse());
    let interval = Instant::now();
    let path: PathBuf = "./games_2025_desc.jsonl".into();
    let file = std::fs::File::create(&path).unwrap();
    let mut writer = BufWriter::new(file);
    for game in accumulator {
        serde_json::to_writer(&mut writer, &game).unwrap();
        writeln!(&mut writer).unwrap();
    }
    println!("wrote {total_games} games in {:?}", interval.elapsed());
    println!("took {:?}\n see {}", start.elapsed(), path.display());
}
