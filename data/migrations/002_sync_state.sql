CREATE TABLE sync_state (
    id INTEGER PRIMARY KEY DEFAULT 1,
    last_games_sync_at TIMESTAMPTZ,
    CONSTRAINT single_row CHECK (id = 1)
);

INSERT INTO sync_state (id) VALUES (1);
