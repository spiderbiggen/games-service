ALTER TABLE games
    ADD COLUMN game_mode_ids INTEGER[] NOT NULL DEFAULT '{}',
    ADD COLUMN theme_ids INTEGER[] NOT NULL DEFAULT '{}';

-- Deliberately not a foreign key: IGDB has values for games that are not stored.
CREATE TABLE game_popularity (
    game_id INTEGER PRIMARY KEY,
    popularity DOUBLE PRECISION NOT NULL
);

-- Makes the next sync a full one, which fills the new columns for stored games.
UPDATE sync_state SET last_games_sync_at = NULL WHERE id = 1;
