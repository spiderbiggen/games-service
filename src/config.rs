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

#[derive(Debug, Copy, Clone)]
pub struct IgdbConfig {
    pub client_id: &'static str,
    pub client_secret: &'static str,
    pub webhook_secret: Option<&'static str>,
}

impl From<Config> for IgdbConfig {
    fn from(value: Config) -> Self {
        IgdbConfig {
            client_id: Box::leak(value.igdb_client_id.into_boxed_str()),
            client_secret: Box::leak(value.igdb_client_secret.into_boxed_str()),
            webhook_secret: value
                .igdb_webhook_secret
                .map(|s| &*Box::leak(s.into_boxed_str())),
        }
    }
}
