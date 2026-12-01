-- Speeds up substring search on names from three characters; shorter input has no trigram.
-- pg_trgm is a trusted extension, so creating it needs CREATE on the database.
CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE INDEX games_name_trgm_idx ON games USING gin (name gin_trgm_ops);
