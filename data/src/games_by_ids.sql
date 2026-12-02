-- The games with the given ids ($1), for `data::search`.
SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
       game_mode_ids, theme_ids, first_release_date, total_rating, total_rating_count,
       created_at, updated_at
FROM games
WHERE id = ANY($1)
