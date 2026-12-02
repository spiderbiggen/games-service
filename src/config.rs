use data::PgConnectOptions;
use serde::Deserialize;
use std::str::FromStr;

fn default_sync_interval_hours() -> u64 {
    24
}

#[derive(Debug, Deserialize)]
pub struct Config {
    pub igdb_client_id: String,
    pub igdb_client_secret: String,
    /// PostgreSQL connection string. When unset or blank, the connection comes from the standard
    /// `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD` and `PGDATABASE` variables.
    pub database_url: Option<String>,
    #[serde(default = "default_sync_interval_hours")]
    pub sync_interval_hours: u64,
    /// Secret used to validate incoming IGDB webhooks (`X-Secret` header).
    /// Only required if webhook support is enabled on your IGDB plan.
    pub igdb_webhook_secret: Option<String>,
}

impl Config {
    /// The database connection: `DATABASE_URL` if it is set and not blank, otherwise the `PG*`
    /// environment variables, which sqlx reads itself.
    ///
    /// # Errors
    /// Returns an error if `DATABASE_URL` is not a valid connection string.
    pub fn connect_options(&self) -> Result<PgConnectOptions, data::Error> {
        match self.database_url.as_deref().map(str::trim) {
            Some(url) if !url.is_empty() => PgConnectOptions::from_str(url).map_err(Into::into),
            _ => Ok(PgConnectOptions::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(database_url: Option<&str>) -> Config {
        Config {
            igdb_client_id: String::new(),
            igdb_client_secret: String::new(),
            database_url: database_url.map(str::to_owned),
            sync_interval_hours: 24,
            igdb_webhook_secret: None,
        }
    }

    #[test]
    fn database_url_takes_precedence() {
        let options = config(Some("postgres://user:p%40ss@db.example:5433/games"))
            .connect_options()
            .unwrap();
        assert_eq!(options.get_host(), "db.example");
        assert_eq!(options.get_port(), 5433);
        assert_eq!(options.get_username(), "user");
        assert_eq!(options.get_database(), Some("games"));
    }

    #[test]
    fn invalid_database_url_is_an_error() {
        assert!(config(Some("not a url")).connect_options().is_err());
    }

    #[test]
    fn missing_or_blank_database_url_falls_back_to_the_environment() {
        for url in [None, Some(""), Some("  ")] {
            assert!(config(url).connect_options().is_ok());
        }
    }
}
