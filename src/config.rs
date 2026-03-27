use serde::Deserialize;

fn default_sync_interval_hours() -> u64 {
    24
}

#[derive(Debug, Deserialize)]
pub struct Config {
    pub igdb_client_id: String,
    pub igdb_client_secret: String,
    pub database_url: String,
    #[serde(default = "default_sync_interval_hours")]
    pub sync_interval_hours: u64,
    /// Secret used to validate incoming IGDB webhooks (`X-Secret` header).
    /// Only required if webhook support is enabled on your IGDB plan.
    pub igdb_webhook_secret: Option<String>,
}
