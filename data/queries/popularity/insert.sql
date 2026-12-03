INSERT INTO game_popularity (game_id, popularity)
SELECT * FROM UNNEST($1::INTEGER[], $2::DOUBLE PRECISION[])
