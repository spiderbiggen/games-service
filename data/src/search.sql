-- Ranks games and collections whose name contains the search text, for `data::search`.
--
-- sqlx does not check this query at compile time (see `data::search`), and can only
-- pass arguments by position:
--   $1  the LIKE pattern: the escaped name between % signs
--   $2  the name as typed, for the exact and prefix tiers
--   $3  the theme id of games that are never listed
--   $4  the most results to return
--
-- The tier is repeated so that parallel workers can compute it for games. Computed
-- once, around the UNION, it made a common word about 60% slower.
SELECT kind, id, name, slug, game_count FROM (
    SELECT 'game' AS kind, g.id, g.name, g.slug, NULL::BIGINT AS game_count,
           CASE WHEN lower(immutable_unaccent(g.name)) = lower(immutable_unaccent($2)) THEN 0
                WHEN p.popularity IS NOT NULL THEN 1
                WHEN starts_with(lower(immutable_unaccent(g.name)),
                                 lower(immutable_unaccent($2))) THEN 2
                ELSE 3 END AS tier,
           p.popularity AS score, g.total_rating_count AS rating_count
    FROM games g
    LEFT JOIN game_popularity p ON p.game_id = g.id
    WHERE NOT ($3 = ANY(g.theme_ids))
      AND immutable_unaccent(g.name) ILIKE immutable_unaccent($1) ESCAPE '\'
    UNION ALL
    SELECT 'collection', c.id, c.name, c.slug, s.game_count,
           CASE WHEN lower(immutable_unaccent(c.name)) = lower(immutable_unaccent($2)) THEN 0
                WHEN s.score IS NOT NULL THEN 1
                WHEN starts_with(lower(immutable_unaccent(c.name)),
                                 lower(immutable_unaccent($2))) THEN 2
                ELSE 3 END,
           s.score, NULL
    FROM collections c
    CROSS JOIN LATERAL (
        SELECT COUNT(*) AS game_count, SUM(p.popularity) AS score
        FROM collection_games cg
        JOIN games cgg ON cgg.id = cg.game_id AND NOT ($3 = ANY(cgg.theme_ids))
        LEFT JOIN game_popularity p ON p.game_id = cg.game_id
        WHERE cg.collection_id = c.id
    ) s
    WHERE s.game_count > 0
      AND immutable_unaccent(c.name) ILIKE immutable_unaccent($1) ESCAPE '\'
) hit
ORDER BY tier, score DESC NULLS LAST, rating_count DESC NULLS LAST, kind, id
LIMIT $4
