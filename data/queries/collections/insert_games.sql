INSERT INTO collection_games (collection_id, game_id)
SELECT * FROM UNNEST($1::INTEGER[], $2::INTEGER[])
