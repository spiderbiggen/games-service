//! Database access for the games service.
//!
//! There is a module per kind of data. SQL lives in `queries/`, in a folder per
//! module, and sqlx checks it at compile time, with two exceptions:
//! [`games::list`] builds its query at runtime, and [`search::by_name`] runs its
//! query unprepared.

#![allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]

pub mod collections;
pub mod game_types;
pub mod games;
pub mod genres;
mod like;
mod models;
pub mod platforms;
pub mod popularity;
pub mod search;
pub mod sync_state;

pub use sqlx::PgPool;
pub use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

/// IGDB's "Erotic" theme. Games with it are never listed or searched.
const EROTIC_THEME_ID: i32 = 42;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Runs all pending migrations from the `data/migrations/` directory.
pub async fn run_migrations(pool: &PgPool) -> Result<()> {
    sqlx::migrate!().run(pool).await?;
    Ok(())
}
