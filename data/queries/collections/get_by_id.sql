-- The collection with the id $1 and the number of its listed games, for
-- `data::collections::by_id`. $2 is the theme id of games that are never listed.
SELECT c.id, c.name, c.slug, COUNT(*) AS "game_count!"
FROM collections c
JOIN collection_games cg ON cg.collection_id = c.id
JOIN games g ON g.id = cg.game_id AND NOT ($2 = ANY(g.theme_ids))
WHERE c.id = $1
GROUP BY c.id
