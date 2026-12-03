-- Lets a search for "pokemon" find "Pokémon". unaccent is a trusted extension, so
-- creating it needs CREATE on the database, like pg_trgm.
CREATE EXTENSION IF NOT EXISTS unaccent WITH SCHEMA public;

-- unaccent() is only STABLE, which an index can't use. The dictionary is named
-- explicitly and everything is schema-qualified, because index maintenance runs
-- with a restricted search_path.
CREATE FUNCTION immutable_unaccent(text) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN public.unaccent('public.unaccent'::regdictionary, $1);

DROP INDEX games_name_trgm_idx;
CREATE INDEX games_name_trgm_idx ON games USING gin (immutable_unaccent(name) gin_trgm_ops);
