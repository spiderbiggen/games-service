CREATE TABLE game_types (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    created_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ,
    checksum UUID
);

CREATE TABLE games (
    id INTEGER PRIMARY KEY,
    kind INTEGER NOT NULL,
    slug TEXT NOT NULL,
    name TEXT NOT NULL,
    first_release_date TIMESTAMPTZ NOT NULL,
    total_rating DOUBLE PRECISION,
    total_rating_count INTEGER,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX games_kind_idx ON games (kind);
CREATE INDEX games_name_idx ON games (name);
CREATE INDEX games_first_release_date_idx ON games (first_release_date DESC);
CREATE INDEX games_total_rating_idx ON games (total_rating DESC NULLS LAST);
