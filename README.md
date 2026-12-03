# games-service

Syncs game data from [IGDB](https://www.igdb.com/) into PostgreSQL and serves it over a REST API on port `8000`.

## API

Every endpoint is versioned under `/v1`, except the health check.

| Endpoint                                                     | Description                                   |
|--------------------------------------------------------------|-----------------------------------------------|
| `GET /health`                                                | Health check (`204`), also without a database |
| `GET /v1/games`                                              | List games, with filters and sorting          |
| `GET /v1/games/{id}`                                         | One game by IGDB id, or `404`                 |
| `GET /v1/collections/{id}`                                   | One collection (series) by IGDB id, or `404`  |
| `GET /v1/search`                                             | Search games and collections by name          |
| `POST /v1/webhooks/igdb/games?method=create\|update\|delete` | IGDB webhook for games                        |

Errors the service itself reports have a JSON body with the name of the status, such as `{"error": "Not Found"}`. Requests it can't parse, and unknown paths, are answered without that body.

### Listing games

`GET /v1/games` takes these query parameters, all optional:

| Parameter     | Default              | Description                                             |
|---------------|----------------------|---------------------------------------------------------|
| `limit`       | `20`                 | Page size; values above 500 are capped at 500           |
| `offset`      | `0`                  | Number of games to skip                                 |
| `kind`        |                      | Game type id (see [Syncing](#syncing))                  |
| `name`        |                      | Case- and accent-insensitive substring of the name (`pokemon` finds `Pokémon`); `%` and `_` are matched literally |
| `multiplayer` |                      | `true` or `false`, see [Filtering](#filtering)          |
| `genre_id`    |                      | IGDB genre id                                           |
| `platform_id` |                      | IGDB platform id                                        |
| `collection_id`|                      | Only the games of this [collection](#collections)       |
| `sort_by`     | `first_release_date` | `first_release_date`, `total_rating` or `popularity`    |
| `order`       | `desc`               | `asc` or `desc`; only applies to `first_release_date`   |

Sorting by `total_rating` is always highest first, with unrated games last. For example, `GET /v1/games?sort_by=total_rating&limit=10` returns the 10 highest-rated games.

#### Sorting by popularity

Popularity is IGDB's [PopScore](https://api-docs.igdb.com/#popularity-primitive) "Playing" value: additions to IGDB users' "Playing" lists. IGDB updates PopScore every 24 hours. The value only orders the results and is not part of the response.

`sort_by=popularity` is always most popular first, with games without a value last. Ties, including all games without a value, are ordered by rating count (highest first) and then id, so pages are stable until the data changes.

With a `name`, the order is:

1. Games whose name equals `name`, ignoring case and accents
2. Other matches with a popularity value, most popular first, wherever the name matches
3. Other matches without a value whose name starts with `name`
4. The remaining matches

For example, `GET /v1/games?sort_by=popularity&multiplayer=true&limit=100` returns the 100 most popular multiplayer games, and `GET /v1/games?name=mine&sort_by=popularity&limit=25` suits search as you type.

#### Filtering

`multiplayer=true` keeps games with at least one of the IGDB game modes Multiplayer, Co-operative, Massively Multiplayer Online or Battle Royale. Split screen on its own does not count. `multiplayer=false` returns all other games, including those for which IGDB lists no game modes, so it doesn't guarantee that a game is single player.

`GET /v1/games` never lists games with IGDB's "Erotic" theme. This relies on IGDB's tagging, so untagged adult games are listed. `GET /v1/games/{id}` and the webhook treat these games like any other.

The games are returned in a `games` array. `GET /v1/games/{id}` returns a single game object.

```json
{
  "games": [
    {
      "id": 1942,
      "kind": 0,
      "slug": "the-witcher-3-wild-hunt",
      "name": "The Witcher 3: Wild Hunt",
      "summary": "...",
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

`summary`, `total_rating` and `total_rating_count` are left out when there is no value, and so are `genre_ids` and `platform_ids` when the list is empty. `cover_image_id` is not filled in yet, so it is always left out. `created_at` and `updated_at` are IGDB's timestamps. Genre and platform names are stored, but no endpoint serves them yet.

### Searching games and collections

`GET /v1/search?name=pokemon&limit=10` finds games and collections (series, such as all main Pokémon games) with one request, ranked in one list. `name` is required and is matched like the `name` of `GET /v1/games`: ignoring case and accents, with `%` and `_` taken literally. `limit` defaults to 10 and is at most 50. There is no `offset`.

```json
{
  "results": [
    { "type": "collection", "id": 314, "name": "Pokémon", "slug": "pokemon", "game_count": 86 },
    { "type": "game", "id": 12515, "kind": 0, "slug": "pokemon-go", "name": "Pokémon Go", "first_release_date": "2016-07-06T00:00:00Z", "created_at": "...", "updated_at": "..." }
  ]
}
```

A `game` has the fields of `GET /v1/games`. A `collection` has its `id`, `name`, `slug` and `game_count`, the number of its games that are stored and listed. Collections without such a game are not returned, and games with the erotic theme count for nothing.

The order is the one of [sorting by popularity](#sorting-by-popularity) with a `name`, for games and collections alike: names that equal `name` first, then results with a score, then prefix matches, then the rest. A game's score is its popularity. A collection's score is the summed popularity of its listed games, which puts a series above its own games. On equal rank a collection comes before a game.

### Collections

A collection is a series of games. `GET /v1/collections/{id}` returns it with `game_count`, the number of its games that are stored and listed:

```json
{ "id": 314, "name": "Pokémon", "slug": "pokemon", "game_count": 86 }
```

Its games come from `GET /v1/games?collection_id=314`, which takes the other filters, sorting and paging too. For example, `GET /v1/games?collection_id=314&sort_by=popularity` lists the series most popular first.

A collection without a listed game gives `404`. As a filter, an unknown `collection_id` just matches no games.

### Webhook

The webhook accepts IGDB's game events. The `X-Secret` header must match `IGDB_WEBHOOK_SECRET`; a well-formed request with a wrong or missing secret gets `401`. Requests need a `method` and a JSON body with the game's `id`, and are rejected if either is missing or invalid. If `IGDB_WEBHOOK_SECRET` is unset or blank, the webhook is disabled and no event is accepted.

An accepted event gets `200` right away and is processed in the background. `create` and `update` fetch the game from IGDB and only store it if it passes the [sync filters](#syncing). A stored game that no longer passes them is left unchanged. `delete` removes the game.

#### Registering

IGDB's [webhooks](https://api-docs.igdb.com/#webhooks) are registered per method, and the URL tells the service which one it is. Run this once for each of `create`, `update` and `delete`, with an access token for your client:

```sh
curl -X POST https://api.igdb.com/v4/games/webhooks/ \
  -H "Client-ID: $IGDB_CLIENT_ID" -H "Authorization: Bearer $ACCESS_TOKEN" \
  --data-urlencode "url=https://<host>/v1/webhooks/igdb/games?method=create" \
  --data-urlencode "secret=$IGDB_WEBHOOK_SECRET" \
  -d method=create
```

`GET https://api.igdb.com/v4/webhooks/` lists the registrations, and `POST https://api.igdb.com/v4/games/webhooks/test/<webhook id>?entityId=<game id>` sends a test event. IGDB expects `200` within 15 seconds and deactivates a webhook after 5 failures, for example during a long outage; registering it again reactivates it.

## Syncing

The service syncs in the background on startup, and again `SYNC_INTERVAL_HOURS` after each run finishes.

- Genres, platforms and game types are fetched in full every time.
- Until a sync has succeeded, all matching games are fetched. After that, only games updated or released since the last successful sync are fetched.
- A run only counts as successful if every game request and save worked, so the next run covers anything a failed one missed.
- Syncing never deletes games. Deletions only arrive through the webhook.
- Collections (series of games, with the ids of their games) are fetched in full every run and replaced in one transaction, because a collection changes when its games do. As with popularity, the old ones are kept if a request fails or IGDB returns nothing or less than half as many as are stored, and a failure doesn't affect the rest of the run. [`GET /v1/search`](#searching-games-and-collections) serves them. If IGDB's data really has shrunk that much, empty the `collections` table to accept it.
- Popularity changes without games being updated, so it is replaced in full at the start of every run. The old values are kept if any request fails, or if IGDB returns nothing or less than half as many values as are stored. A popularity failure doesn't affect the rest of the run. If IGDB's data really has shrunk that much, empty the `game_popularity` table to accept it.

### Upgrading to popularity data

The migration that adds popularity, game modes and themes makes the next sync fetch all games again, to fill in the modes and themes of stored games. It is retried until a run succeeds. Until it finishes:

- `multiplayer=true` misses games that haven't been fetched yet, and `multiplayer=false` includes them.
- Adult games that haven't been fetched yet are still listed.

Don't cache `multiplayer` results from before the first `sync completed successfully` log line. Stored games that no longer pass the filters below are not fetched again: they never match `multiplayer=true`, and adult games among them stay listed.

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

A migration creates the [`pg_trgm`](https://www.postgresql.org/docs/current/pgtrgm.html) extension for name search. Unless it is already installed, the database user needs the `CREATE` privilege on the database (`GRANT CREATE ON DATABASE <database> TO <user>;`), and the server must have the extension available. It is a trusted extension from PostgreSQL 13, so superuser rights aren't needed there. If the migration fails, the service doesn't start. The index helps names of three characters or more, not shorter ones.

The database code is in `data/`, with its SQL in `data/queries/`. sqlx checks queries at compile time, except the game list query, which is built at runtime, and the search ranking, which runs unprepared. The [database tests](#database-tests) cover both. If `DATABASE_URL` is set, including through `.env`, it checks against that database, which needs the migrations applied. To build against the offline cache in the repository instead, set `SQLX_OFFLINE=true`.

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
| DATABASE_URL        | No       |         | PostgreSQL connection string; if unset, `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD` and `PGDATABASE` are used |
| IGDB_CLIENT_ID      | Yes      |         | Twitch / IGDB OAuth client ID                  |
| IGDB_CLIENT_SECRET  | Yes      |         | Twitch / IGDB OAuth client secret              |
| SYNC_INTERVAL_HOURS | No       | 24      | Hours to wait between syncs                    |
| IGDB_WEBHOOK_SECRET | No       |         | Secret for the [webhook](#webhook)             |
| RUST_LOG            | No       | `error` | Tracing filter; use `info` to see sync progress |

### Releases

Pushing a `vX.Y.Z` tag runs the `Deployment` workflow. It first checks that the tag matches the version in `Cargo.toml` and `Cargo.lock` (bump both before tagging) and that no release exists for the tag yet; never create the release by hand, because releases are immutable and the workflow creates it. Then it builds musl binaries (amd64, arm64), publishes a Docker image to GHCR, generates the changelog and creates the GitHub release. Tags with a suffix, such as `v1.2.3-rc.1`, are marked as pre-releases. For stable tags it then triggers a Portainer redeploy by POSTing to the webhook in the `PORTAINER_WEBHOOK_URL` repository secret; set the secret before pushing the first tag, or that job fails. The new version applies its database migrations as soon as it starts, so take any backup before pushing the tag.

## Layout

`igdb/` is the IGDB API client, supported by `igdb-core/`, `igdb-types/` and `igdb-derive/`. `domain/` holds the shared types, `data/` the database access and migrations, and the root crate is the service itself. See `AGENTS.md` for commands and file-level details.
