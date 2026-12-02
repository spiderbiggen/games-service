use governor::{DefaultDirectRateLimiter, RateLimiter};
use igdb::Igdb;
use std::env::var;
use std::sync::{Arc, Once, OnceLock};

pub fn setup() -> Igdb {
    static LOAD_ENV: Once = Once::new();
    LOAD_ENV.call_once(|| {
        let _ = dotenv::dotenv();
    });
    Igdb::new(client_id(), client_secret())
        .unwrap()
        .with_governor(governor())
}

fn governor() -> Arc<DefaultDirectRateLimiter> {
    static ONCE_LOCK: OnceLock<Arc<DefaultDirectRateLimiter>> = OnceLock::new();
    Arc::clone(ONCE_LOCK.get_or_init(|| Arc::new(RateLimiter::direct(igdb::IGDB_RATE_LIMIT))))
}

fn client_id() -> String {
    var("IGDB_CLIENT_ID").expect("IGDB_CLIENT_ID should be set as an environment variable")
}

fn client_secret() -> String {
    var("IGDB_CLIENT_SECRET").expect("IGDB_CLIENT_SECRET should be set as an environment variable")
}
