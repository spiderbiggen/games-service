pub use igdb_types::*;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
pub(crate) struct AccessToken {
    pub(crate) access_token: Arc<str>,
    pub(crate) expires_at: Instant,
}
