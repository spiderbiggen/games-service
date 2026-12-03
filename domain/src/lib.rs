use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct GameId(pub NonZeroU32);

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct GameTypeId(pub u32);

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct GenreId(pub u32);

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct PlatformId(pub u32);

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionId(pub u32);

/// A series of games, such as the main Pokémon games.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    pub slug: String,
    /// The games in the collection, including ones that are not stored.
    #[serde(skip_serializing)]
    pub game_ids: Vec<GameId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameType {
    pub id: GameTypeId,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Genre {
    pub id: GenreId,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Platform {
    pub id: PlatformId,
    pub name: String,
}

/// How popular a game is. Higher is more popular.
#[derive(Debug, Copy, Clone)]
pub struct GamePopularity {
    pub game_id: GameId,
    pub popularity: f64,
}

/// A game as the API returns it. Fields without a value, including empty lists, are left out of the JSON.
#[derive(Debug, Clone, Serialize)]
pub struct Game {
    pub id: GameId,
    pub kind: GameTypeId,
    pub slug: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_image_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub genre_ids: Vec<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub platform_ids: Vec<u32>,
    /// IGDB game mode ids. Used for filtering and not part of the API response.
    #[serde(skip_serializing)]
    pub game_mode_ids: Vec<u32>,
    /// IGDB theme ids. Used for filtering and not part of the API response.
    #[serde(skip_serializing)]
    pub theme_ids: Vec<u32>,
    pub first_release_date: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_rating_count: Option<u32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A collection as a search result: its stored games are counted, not listed.
#[derive(Debug, Clone, Serialize)]
pub struct CollectionSummary {
    pub id: CollectionId,
    pub name: String,
    pub slug: String,
    /// How many of the collection's games are stored and listed by the API.
    pub game_count: u32,
}

/// One entry of a search, which mixes games and collections. In JSON, `type` says
/// which it is and the other fields are those of the game or the collection.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SearchResult {
    Game(Box<Game>),
    Collection(CollectionSummary),
}
