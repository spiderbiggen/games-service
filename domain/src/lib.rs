use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct GameId(pub NonZeroU32);

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct GameTypeId(pub u32);

#[derive(Debug, Clone, Serialize)]
pub struct Game {
    id: GameId,
    kind: GameTypeId,
    slug: String,
    name: String,
    first_release_date: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}
