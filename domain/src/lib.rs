use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct GameId(pub NonZeroU32);

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct GameTypeId(pub u32);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameType {
    pub id: GameTypeId,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Game {
    pub id: GameId,
    pub kind: GameTypeId,
    pub slug: String,
    pub name: String,
    pub first_release_date: DateTime<Utc>,
    pub total_rating: Option<f64>,
    pub total_rating_count: Option<u32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
