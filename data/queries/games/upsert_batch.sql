-- The games ($1) travel as JSON because their id lists differ in length, which the
-- arrays that UNNEST takes can't hold. The record's columns must match `UpsertRow`.
INSERT INTO games
    (id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
     game_mode_ids, theme_ids, first_release_date, total_rating,
     total_rating_count, created_at, updated_at)
SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
       game_mode_ids, theme_ids, first_release_date, total_rating,
       total_rating_count, created_at, updated_at
FROM jsonb_to_recordset($1) AS game(
    id INTEGER, kind INTEGER, slug TEXT, name TEXT, summary TEXT,
    cover_image_id TEXT, genre_ids INTEGER[], platform_ids INTEGER[],
    game_mode_ids INTEGER[], theme_ids INTEGER[], first_release_date TIMESTAMPTZ,
    total_rating DOUBLE PRECISION, total_rating_count INTEGER,
    created_at TIMESTAMPTZ, updated_at TIMESTAMPTZ)
ON CONFLICT (id) DO UPDATE SET
    kind               = EXCLUDED.kind,
    slug               = EXCLUDED.slug,
    name               = EXCLUDED.name,
    summary            = EXCLUDED.summary,
    cover_image_id     = EXCLUDED.cover_image_id,
    genre_ids          = EXCLUDED.genre_ids,
    platform_ids       = EXCLUDED.platform_ids,
    game_mode_ids      = EXCLUDED.game_mode_ids,
    theme_ids          = EXCLUDED.theme_ids,
    first_release_date = EXCLUDED.first_release_date,
    total_rating       = EXCLUDED.total_rating,
    total_rating_count = EXCLUDED.total_rating_count,
    created_at         = EXCLUDED.created_at,
    updated_at         = EXCLUDED.updated_at
