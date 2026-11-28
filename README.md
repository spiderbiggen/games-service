# Games Service

A Rust service that syncs game data from [IGDB](https://www.igdb.com/) into PostgreSQL and exposes it via a REST API.

## How it works

On startup the service runs a full sync against the IGDB API — fetching game types and games in parallel across 4 concurrent workers — then repeats on a configurable interval. IGDB webhooks can be used to receive incremental create/update/delete events between full syncs.

Only the following IGDB game types are synced:

| ID | Type                 |
|----|----------------------|
| 0  | Main Game            |
| 4  | Standalone Expansion |
| 8  | Remake               |
| 9  | Remaster             |

Games with a `version_parent` (editions/versions of other games) are excluded.

## Prerequisites

- Rust (stable)
- PostgreSQL
- An [IGDB / Twitch developer account](https://api-docs.igdb.com/#account-creation) for `CLIENT_ID` and `CLIENT_SECRET`

## Configuration

All configuration is read from environment variables. A `.env` file in the working directory is supported.

| Variable               | Required | Default | Description                                                        |
|------------------------|----------|---------|--------------------------------------------------------------------|
| `DATABASE_URL`         | ✅        | —       | PostgreSQL connection string                                       |
| `IGDB_CLIENT_ID`       | ✅        | —       | Twitch / IGDB OAuth client ID                                      |
| `IGDB_CLIENT_SECRET`   | ✅        | —       | Twitch / IGDB OAuth client secret                                  |
| `SYNC_INTERVAL_HOURS`  |          | `24`    | Hours between full IGDB syncs                                      |
| `IGDB_WEBHOOK_SECRET`  |          | —       | Secret for validating incoming IGDB webhooks (paid IGDB plan only). The webhook rejects all requests if unset or blank |

## Running

```bash
cargo run --release
```

The server listens on `[::]:8000`.

Database migrations run automatically on startup.

## REST API

### `GET /games`

Returns a paginated list of games.

| Query param  | Type                                    | Default | Description                  |
|--------------|-----------------------------------------|---------|------------------------------|
| `limit`      | integer (1–500)                         | `20`    | Page size                    |
| `offset`     | integer                                 | `0`     | Pagination offset            |
| `kind`       | integer                                 | —       | Filter by game type ID       |
| `name`       | string                                  | —       | Case-insensitive name search |
| `sort_by`    | `first_release_date` \| `total_rating`  | —       | Field to sort by             |
| `order`      | `asc` \| `desc`                         | `asc`   | Sort direction               |

**Example — top 10 highest-rated games:**

```
GET /games?sort_by=total_rating&order=desc&limit=10
```

**Response:**

```json
{
  "games": [
    {
      "id": 1942,
      "kind": 0,
      "slug": "the-witcher-3-wild-hunt",
      "name": "The Witcher 3: Wild Hunt",
      "first_release_date": "2015-05-19T00:00:00Z",
      "total_rating": 93.4,
      "total_rating_count": 1024,
      "created_at": "2024-01-01T00:00:00Z",
      "updated_at": "2024-06-01T00:00:00Z"
    }
  ]
}
```

### `GET /games/:id`

Returns a single game by its IGDB ID, or `404` if not found.

### `POST /webhooks/igdb/games?method=create|update|delete`

Receives IGDB webhook events. Requires the `X-Secret` header to match `IGDB_WEBHOOK_SECRET`; if that is unset or blank, every request is rejected with `401`. Create and update events only store released games that match the [sync filters](#how-it-works). Responds `200` immediately and processes the event asynchronously. Requires a paid IGDB plan to register webhooks.

## Development

```bash
# Build
cargo build --workspace

# Run tests (unit + ignored integration tests require API keys)
cargo test --workspace

# Run integration tests (requires IGDB credentials in .env)
cargo test --workspace -- --ignored

# Format
cargo fmt --all

# Lint
cargo clippy --all-targets --workspace -- -D warnings
```
