ALTER TABLE games
    ADD COLUMN summary TEXT,
    ADD COLUMN cover_image_id TEXT,
    ADD COLUMN genre_ids INTEGER[] NOT NULL DEFAULT '{}',
    ADD COLUMN platform_ids INTEGER[] NOT NULL DEFAULT '{}';

CREATE TABLE genres (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);

CREATE TABLE platforms (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);
