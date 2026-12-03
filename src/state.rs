//! What the handlers share. Each extracts only the part it needs.

use crate::config::Config;
use axum::extract::FromRef;
use data::{PgPool, PgPoolOptions};
use igdb::Igdb;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub igdb: Igdb,
    pub webhook_secret: WebhookSecret,
}

/// The secret IGDB sends with webhook events, if one is set. Deliberately not
/// `Debug`, so that it isn't logged by accident.
#[derive(Clone)]
pub struct WebhookSecret(Option<Arc<str>>);

impl WebhookSecret {
    #[must_use]
    pub fn new(secret: Option<String>) -> Self {
        Self(secret.map(Arc::from))
    }

    /// Whether the webhook is enabled, which requires a secret that isn't blank.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        self.0
            .as_deref()
            .is_some_and(|secret| !secret.trim().is_empty())
    }

    /// Whether a request that provides `secret` may use the webhook. Nothing is
    /// authorized while the webhook is disabled.
    #[must_use]
    pub fn authorizes(&self, secret: Option<&str>) -> bool {
        self.is_configured() && secret == self.0.as_deref()
    }
}

impl AppState {
    /// Builds the state from the configuration. The database is only connected to
    /// when first used.
    ///
    /// # Errors
    /// Returns an error if the database settings or the IGDB credentials can't be used.
    pub fn new(config: Config) -> anyhow::Result<Self> {
        let pool = PgPoolOptions::new().connect_lazy_with(config.connect_options()?);
        let igdb = Igdb::new(config.igdb_client_id, config.igdb_client_secret)?;
        Ok(Self {
            pool,
            igdb,
            webhook_secret: WebhookSecret::new(config.igdb_webhook_secret),
        })
    }
}

impl FromRef<AppState> for PgPool {
    fn from_ref(state: &AppState) -> Self {
        state.pool.clone()
    }
}

impl FromRef<AppState> for Igdb {
    fn from_ref(state: &AppState) -> Self {
        state.igdb.clone()
    }
}

impl FromRef<AppState> for WebhookSecret {
    fn from_ref(state: &AppState) -> Self {
        state.webhook_secret.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(value: Option<&str>) -> WebhookSecret {
        WebhookSecret::new(value.map(str::to_owned))
    }

    #[test]
    fn matching_secret_is_authorized() {
        assert!(secret(Some("secret")).authorizes(Some("secret")));
    }

    #[test]
    fn wrong_or_missing_secret_is_rejected() {
        for provided in [Some("wrong"), Some(""), None] {
            assert!(!secret(Some("secret")).authorizes(provided), "{provided:?}");
        }
    }

    #[test]
    fn unconfigured_secret_rejects_everything() {
        for provided in [None, Some(""), Some("secret")] {
            assert!(!secret(None).authorizes(provided), "{provided:?}");
        }
    }

    #[test]
    fn blank_secret_rejects_everything() {
        for blank in ["", "  "] {
            assert!(!secret(Some(blank)).authorizes(None));
            assert!(!secret(Some(blank)).authorizes(Some(blank)));
        }
    }
}
