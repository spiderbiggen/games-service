CREATE TABLE collections (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL
);

CREATE INDEX collections_name_trgm_idx ON collections USING gin (immutable_unaccent(name) gin_trgm_ops);

-- Deliberately not a foreign key to games: IGDB collections list games that are not
-- stored. Join with games when only stored games count.
CREATE TABLE collection_games (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    game_id INTEGER NOT NULL,
    PRIMARY KEY (collection_id, game_id)
);

CREATE INDEX collection_games_game_id_idx ON collection_games (game_id);
