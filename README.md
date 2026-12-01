# games-service

Syncs game data from [IGDB](https://www.igdb.com/) into PostgreSQL and serves it over a REST API on port `8000`.

## API

| Endpoint                                                | Description                          |
|---------------------------------------------------------|--------------------------------------|
| `GET /games`                                            | List games, with filters and sorting |
| `GET /games/{id}`                                       | One game by IGDB id, or `404`        |
| `POST /webhooks/igdb/games?method=create\|update\|delete` | IGDB webhook for games             |

### Listing games

`GET /games` takes these query parameters, all optional:

| Parameter     | Default              | Description                                             |
|---------------|----------------------|---------------------------------------------------------|
| `limit`       | `20`                 | Page size; values above 500 are capped at 500           |
| `offset`      | `0`                  | Number of games to skip                                 |
| `kind`        |                      | Game type id (see [Syncing](#syncing))                  |
| `name`        |                      | Case-insensitive substring of the name                  |
| `genre_id`    |                      | IGDB genre id                                           |
| `platform_id` |                      | IGDB platform id                                        |
| `sort_by`     | `first_release_date` | `first_release_date` or `total_rating`                  |
| `order`       | `desc`               | `asc` or `desc`; only applies to `first_release_date`   |

Sorting by `total_rating` is always highest first, with unrated games last. For example, `GET /games?sort_by=total_rating&limit=10` returns the 10 highest-rated games.

The games are returned in a `games` array. `GET /games/{id}` returns a single game object.

```json
{
  "games": [
    {
      "id": 1942,
      "kind": 0,
      "slug": "the-witcher-3-wild-hunt",
      "name": "The Witcher 3: Wild Hunt",
      "summary": "...",
      "cover_image_id": null,
      "genre_ids": [12, 31],
      "platform_ids": [6, 48, 49],
      "first_release_date": "2015-05-19T00:00:00Z",
      "total_rating": 93.4,
      "total_rating_count": 1024,
      "created_at": "2014-01-01T00:00:00Z",
      "updated_at": "2024-06-01T00:00:00Z"
    }
  ]
}
```

`summary`, `total_rating` and `total_rating_count` are `null` when there is no value. `cover_image_id` is not filled in yet, so it is always `null`. `created_at` and `updated_at` are IGDB's timestamps. Genre and platform names are stored, but no endpoint serves them yet.

### Webhook

The webhook accepts IGDB's game events. The `X-Secret` header must match `IGDB_WEBHOOK_SECRET`; a well-formed request with a wrong or missing secret gets `401`. Requests need a `method` and a JSON body with the game's `id`, and are rejected if either is missing or invalid. If `IGDB_WEBHOOK_SECRET` is unset or blank, the webhook is disabled and no event is accepted.

An accepted event gets `200` right away and is processed in the background. `create` and `update` fetch the game from IGDB and only store it if it passes the [sync filters](#syncing). A stored game that no longer passes them is left unchanged. `delete` removes the game.

Registering webhooks requires a paid IGDB plan.

## Syncing

The service syncs in the background on startup, and again `SYNC_INTERVAL_HOURS` after each run finishes.

- Genres, platforms and game types are fetched in full every time.
- Until a sync has succeeded, all matching games are fetched. After that, only games updated or released since the last successful sync are fetched.
- A run only counts as successful if every game request and save worked, so the next run covers anything a failed one missed.
- Syncing never deletes games. Deletions only arrive through the webhook.
- Popularity changes without games being updated, so it is replaced in full at the start of every run. The old values are kept if any request fails, or if IGDB returns nothing or less than half as many values as are stored. A popularity failure doesn't affect the rest of the run. If IGDB's data really has shrunk that much, empty the `game_popularity` table to accept it.

### Upgrading to popularity data

The migration that adds popularity, game modes and themes makes the next sync fetch all games again, to fill in the modes and themes of stored games. It is retried until a run succeeds. Stored games that no longer pass the filters below are not fetched again, so they get no modes or themes.

Stop the old version before starting the new one. Otherwise, a sync it still has running can cancel the full resync.

Only released games of these IGDB game types are stored, and games with a `version_parent` (editions and versions of other games) are excluded:

| ID | Type                 |
|----|----------------------|
| 0  | Main Game            |
| 4  | Standalone Expansion |
| 8  | Remake               |
| 9  | Remaster             |

Games missing a name, slug, game type, release date, creation date or update date are skipped.

## Running

Needs PostgreSQL, and a client ID and secret from an [IGDB / Twitch developer account](https://api-docs.igdb.com/#account-creation). A `.env` file works locally. Migrations run on startup.

```sh
cargo run
```

sqlx checks queries at compile time, except the game list query, which is built at runtime and covered by the [database tests](#database-tests). If `DATABASE_URL` is set, including through `.env`, it checks against that database, which needs the migrations applied. To build against the offline cache in the repository instead, set `SQLX_OFFLINE=true`.

After changing a query or migration, refresh the cache and commit it. Run `cargo sqlx prepare` in `data/`, with `DATABASE_URL` pointing at a database that has the migrations applied and a `sqlx-cli` version that matches the `sqlx` dependency. It writes the cache to `data/.sqlx/`.

### Database tests

Tests that need PostgreSQL are ignored by default. To run them, set `DATABASE_URL` to a server where the user may create databases (the `CREATEDB` privilege). Each test creates and migrates a database of its own, and sqlx keeps track of them in a `_sqlx_test` schema in the database from the URL, so use a development server.

```sh
cargo test --workspace --test database -- --ignored
```

### IGDB tests

Tests that call the IGDB API are ignored by default. To run them, set `IGDB_CLIENT_ID` and `IGDB_CLIENT_SECRET` (a `.env` file works). They don't need a database.

```sh
cargo test -p igdb -- --ignored
```

### Configuration

| Key                 | Required | Default | Description                                    |
|---------------------|----------|---------|------------------------------------------------|
| DATABASE_URL        | Yes      |         | PostgreSQL connection string                   |
| IGDB_CLIENT_ID      | Yes      |         | Twitch / IGDB OAuth client ID                  |
| IGDB_CLIENT_SECRET  | Yes      |         | Twitch / IGDB OAuth client secret              |
| SYNC_INTERVAL_HOURS | No       | 24      | Hours to wait between syncs                    |
| IGDB_WEBHOOK_SECRET | No       |         | Secret for the [webhook](#webhook)             |
| RUST_LOG            | No       | `error` | Tracing filter; use `info` to see sync progress |

### Releases

Pushing a `vX.Y.Z` tag runs the `Deployment (Cross)` workflow: it builds musl binaries (amd64, arm64), publishes a Docker image to GHCR, generates the changelog and creates the GitHub release. Tags with a suffix, such as `v1.2.3-rc.1`, are marked as pre-releases. The workflow doesn't deploy the image.

## Layout

`igdb/` is the IGDB API client, supported by `igdb-core/`, `igdb-types/` and `igdb-field-derive/`. `domain/` holds the shared types, `data/` the database access and migrations, and the root crate is the service itself. See `AGENTS.md` for commands and file-level details.
