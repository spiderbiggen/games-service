SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
       first_release_date, total_rating, total_rating_count,
       created_at, updated_at
FROM games
WHERE (kind = $1 OR $1 IS NULL)
  AND (name ILIKE '%' || $2 || '%' OR $2 IS NULL)
  AND ($3 = ANY(genre_ids) OR $3 IS NULL)
  AND ($4 = ANY(platform_ids) OR $4 IS NULL)
ORDER BY total_rating DESC NULLS LAST
LIMIT $5 OFFSET $6
