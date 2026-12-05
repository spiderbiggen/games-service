//! Rows as `PostgreSQL` returns them, and their conversion into `domain` types.

use domain::{Game, GameId, GameTypeId};
use jiff_sqlx::Timestamp;
use std::num::NonZeroU32;

/// A row of the `games` table.
#[derive(sqlx::FromRow)]
pub(crate) struct GameRow {
    pub(crate) id: i32,
    pub(crate) kind: i32,
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) summary: Option<String>,
    pub(crate) cover_image_id: Option<String>,
    pub(crate) genre_ids: Vec<i32>,
    pub(crate) platform_ids: Vec<i32>,
    pub(crate) game_mode_ids: Vec<i32>,
    pub(crate) theme_ids: Vec<i32>,
    pub(crate) first_release_date: Timestamp,
    pub(crate) total_rating: Option<f64>,
    pub(crate) total_rating_count: Option<i32>,
    pub(crate) created_at: Timestamp,
    pub(crate) updated_at: Timestamp,
}

impl TryFrom<GameRow> for Game {
    type Error = &'static str;

    fn try_from(row: GameRow) -> std::result::Result<Self, Self::Error> {
        let id = NonZeroU32::new(row.id as u32).ok_or("game id is zero")?;
        Ok(Game {
            id: GameId(id),
            kind: GameTypeId(row.kind as u32),
            slug: row.slug,
            name: row.name,
            summary: row.summary,
            cover_image_id: row.cover_image_id,
            genre_ids: row.genre_ids.iter().map(|&n| n as u32).collect(),
            platform_ids: row.platform_ids.iter().map(|&n| n as u32).collect(),
            game_mode_ids: row.game_mode_ids.iter().map(|&n| n as u32).collect(),
            theme_ids: row.theme_ids.iter().map(|&n| n as u32).collect(),
            first_release_date: row.first_release_date.to_jiff(),
            total_rating: row.total_rating,
            total_rating_count: row.total_rating_count.map(|n| n as u32),
            created_at: row.created_at.to_jiff(),
            updated_at: row.updated_at.to_jiff(),
        })
    }
}
