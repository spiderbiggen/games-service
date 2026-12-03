INSERT INTO collections (id, name, slug)
SELECT * FROM UNNEST($1::INTEGER[], $2::TEXT[], $3::TEXT[])
