-- Ranks games and collections whose name contains the search text, for `data::search`.
--
-- sqlx can only pass arguments by position, so the CTE names them. It is not
-- materialized, which lets PostgreSQL treat them as the parameters they are and use
-- the name indexes.
--   $1  the LIKE pattern: the escaped name between % signs
--   $2  the name as typed, for the exact and prefix tiers
--   $3  the theme id of games that are never listed
--   $4  the most results to return, used directly: as a subquery, LIMIT could not
--       bound the sort, which made a name matching most games twice as slow
WITH params AS NOT MATERIALIZED (
    SELECT $1::TEXT AS pattern, $2::TEXT AS name, $3::INTEGER AS erotic_theme
)
SELECT kind AS "kind!", id AS "id!", collection_name, collection_slug, game_count FROM (
    SELECT 'game' AS kind, g.id, NULL::TEXT AS collection_name,
           NULL::TEXT AS collection_slug, NULL::BIGINT AS game_count,
           CASE WHEN lower(immutable_unaccent(g.name)) = lower(immutable_unaccent(params.name)) THEN 0
                WHEN p.popularity IS NOT NULL THEN 1
                WHEN starts_with(lower(immutable_unaccent(g.name)),
                                 lower(immutable_unaccent(params.name))) THEN 2
                ELSE 3 END AS tier,
           p.popularity AS score, g.total_rating_count AS rating_count
    FROM games g
    CROSS JOIN params
    LEFT JOIN game_popularity p ON p.game_id = g.id
    WHERE NOT (params.erotic_theme = ANY(g.theme_ids))
      AND immutable_unaccent(g.name) ILIKE immutable_unaccent(params.pattern) ESCAPE '\'
    UNION ALL
    SELECT 'collection', c.id, c.name, c.slug, s.game_count,
           CASE WHEN lower(immutable_unaccent(c.name)) = lower(immutable_unaccent(params.name)) THEN 0
                WHEN s.score IS NOT NULL THEN 1
                WHEN starts_with(lower(immutable_unaccent(c.name)),
                                 lower(immutable_unaccent(params.name))) THEN 2
                ELSE 3 END,
           s.score, NULL
    FROM collections c
    CROSS JOIN params
    CROSS JOIN LATERAL (
        SELECT COUNT(*) AS game_count, SUM(p.popularity) AS score
        FROM collection_games cg
        JOIN games cgg ON cgg.id = cg.game_id AND NOT (params.erotic_theme = ANY(cgg.theme_ids))
        LEFT JOIN game_popularity p ON p.game_id = cg.game_id
        WHERE cg.collection_id = c.id
    ) s
    WHERE s.game_count > 0
      AND immutable_unaccent(c.name) ILIKE immutable_unaccent(params.pattern) ESCAPE '\'
) hit
ORDER BY tier, score DESC NULLS LAST, rating_count DESC NULLS LAST, kind, id
LIMIT $4
