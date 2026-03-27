# Copilot Instructions

## Build, Test, and Lint

This is a **Cargo workspace**. Always run commands with `--workspace` to cover all crates.

```bash
# Build
cargo build --workspace

# Format check (CI gate)
cargo fmt --all -- --check

# Lint (CI gate — warnings are errors)
cargo clippy --all-targets --workspace -- -D warnings

# Run all tests (ignores integration tests requiring API keys)
cargo test --workspace

# Run a single test by name
cargo test query_builder_new_is_empty

# Run integration tests (requires IGDB_CLIENT_ID and IGDB_CLIENT_SECRET)
cargo test --workspace -- --ignored
```

Integration tests in `igdb/tests/` are marked `#[ignore = "requires api key"]`. Load credentials via a `.env` file — the test harness calls `dotenv::dotenv()` automatically.

CI also requires `protoc` to be installed (`arduino/setup-protoc`).

## Architecture

Seven crates in a workspace (root `Cargo.toml` is the binary):

```
games-service  (binary: Axum HTTP server on [::]:8000)
├── data           PostgreSQL repository layer (sqlx)
│   └── domain     Domain model (Game, GameType)
├── igdb           IGDB HTTP client + QueryBuilder
│   ├── igdb-core      Trait definitions only (AsStr, QueryFields)
│   ├── igdb-types     IGDB data structs (Game, GameType) — uses #[derive(FieldNames)]
│   │   └── igdb-field-derive   Proc-macro: generates {Struct}Fields enums
│   └── reqwest, governor (rate limiting)
└── domain         Domain models (Game, GameType — subset of IGDB fields)
```

**`igdb-core`** defines two traits used across the workspace:
- `AsStr` — converts an enum variant to its `&'static str` field name
- `QueryFields` — associates a type with a `Field` type and a `core_fields()` slice

**`igdb-field-derive`** is a proc-macro crate. `#[derive(FieldNames)]` on a struct generates a companion `{Struct}Fields` enum with PascalCase variants, `&'static str` constants per field, `as_str()`, `names()`, and `has_field()`. Raw identifiers like `r#type` are handled correctly (constant is `r#type`, enum variant is `Type`). The generated enum also implements `AsStr`.

**`igdb`** wraps the [IGDB API](https://api.igdb.com/v4) via `reqwest`. `Igdb<'config>` handles Twitch OAuth 2 token exchange and refresh automatically. Requests are rate-limited to 4/second using `governor`. `QueryBuilder<Q: QueryFields>` builds IGDB's query language (Apicalypse) in a type-safe way.

**`domain`** defines the service's canonical `Game` model — a curated subset of IGDB fields: `id`, `kind` (`GameTypeId`), `slug`, `name`, `first_release_date`, `total_rating`, `total_rating_count`, `created_at`, `updated_at`. Also contains `GameType { id, name }`.

**`data`** implements the PostgreSQL repository using sqlx. Returns `domain` types. Exposes `upsert_game`, `upsert_game_type`, `delete_game`, `get_game`, `list_games`, `run_migrations`. Dynamic queries use `sqlx::QueryBuilder` (not the compile-time macros) to support runtime sorting and filtering.

**`games-service`** (root) is the Axum server. Key modules:
- `src/config.rs` — `Config` struct loaded via `envy::from_env()`; fields: `igdb_client_id`, `igdb_client_secret`, `database_url`, `sync_interval_hours` (default 24), `igdb_webhook_secret` (optional)
- `src/convert.rs` — `igdb::models::Game → domain::Game` and `igdb::models::GameType → domain::GameType` conversions (lives here to avoid circular deps between `igdb-types` and `domain`)
- `src/sync.rs` — `run_full_sync` (4-worker concurrent IGDB fetch → DB upsert) and `sync_single_game` (single game refresh for webhooks)
- `src/routes/games.rs` — `GET /games` (paginated list with filter/search/sort) and `GET /games/:id`
- `src/routes/webhook.rs` — `POST /webhooks/igdb/games?method=create|update|delete`

## Data Flow

```
Startup:
  envy → Config → PgPool → run_migrations → Igdb → AppState
                                                         │
                                              tokio::spawn sync loop
                                              (run_full_sync → sleep → repeat)

IGDB sync:
  igdb.game_types() → game_type_from_igdb() → data::upsert_game_type()
  igdb.games()      → game_from_igdb()      → data::upsert_game()
  (4 concurrent workers, offset-interleaved, 500/page)

REST API:
  GET /games         → data::list_games(ListGamesQuery) → JSON
  GET /games/:id     → data::get_game(id)               → JSON | 404
  POST /webhooks/…   → sync_single_game() / delete_game()
```

## Database Schema

Managed by sqlx migrations in `data/migrations/`. Uses sqlx offline mode (`SQLX_OFFLINE=true`) — no live DB needed at compile time (uses `sqlx::QueryBuilder` runtime API, not query macros).

```sql
game_types(id INT PK, name TEXT, created_at, updated_at, checksum UUID)
games(id INT PK, kind INT, slug TEXT, name TEXT,
      first_release_date TIMESTAMPTZ,
      total_rating DOUBLE PRECISION NULL, total_rating_count INT NULL,
      created_at TIMESTAMPTZ, updated_at TIMESTAMPTZ)
-- Indexes: games(kind), games(name), games(first_release_date DESC),
--          games(total_rating DESC NULLS LAST)
```

## Key Conventions

### Error handling
- Library crates use `thiserror` for typed errors (`#[derive(thiserror::Error)]`).
- The binary uses `anyhow::Result` at the top level.
- Never use `anyhow` in library crates.

### Lints
- `unsafe_code = "forbid"` — no unsafe anywhere.
- `clippy::all = "deny"`, `clippy::pedantic = "warn"` — pedantic lint violations are warnings, not errors.
- Allowed exceptions: `missing_panics_doc`, `missing_errors_doc`, `module_name_repetitions`, `single_match_else`.
- Every crate must include `[lints] workspace = true` in its `Cargo.toml`.

### Workspace dependencies
Shared dependencies are declared under `[workspace.dependencies]` in the root `Cargo.toml` and referenced with `.workspace = true` in member crates. Do not pin versions independently in member crates for shared deps.

### Serde on IGDB types
- Optional scalar fields: `#[serde(skip_serializing_if = "Option::is_none")]`
- Optional vec fields: `#[serde(default, skip_serializing_if = "Vec::is_empty")]`
- Unix timestamp fields: `#[serde(default, deserialize_with = "ts_seconds_option")]` using `chrono::serde::ts_seconds_option`.
- `Debug` is implemented manually on IGDB types to skip `None`/empty fields.

### Newtype IDs
IDs use newtype wrappers around primitives (e.g., `GameId(NonZeroU32)`, `GameTypeId(u32)`). `Debug` is implemented manually to print the inner value directly.

### String types
Prefer `Box<str>` over `String` for strings that are stored and not mutated (e.g., game names, slugs, summaries).

### REST API

- `GET /games` — query params: `limit` (default 20, max 500), `offset`, `kind` (`u32`), `name` (ILIKE substring), `sort_by` (`first_release_date` | `total_rating`), `order` (`asc` | `desc`). Top-N popularity: `?sort_by=total_rating&order=desc&limit=N`
- `GET /games/:id` — returns `Game` or `404`
- `POST /webhooks/igdb/games?method=create|update|delete` — IGDB webhook; validates `X-Secret` header against `config.igdb_webhook_secret`

### IGDB → domain conversions
Conversions from `igdb::models::Game` / `igdb::models::GameType` to `domain::Game` / `domain::GameType` live in `src/convert.rs`. Games missing any required field (`name`, `slug`, `game_type`, `first_release_date`, `created_at`, `updated_at`) are silently skipped during sync.

### Synced game types
Only `game_type = (0,4,8,9)` (Main Game, Standalone Expansion, Remake, Remaster) with `version_parent = null` are synced and stored. This filter is applied in `src/sync.rs`.

### Environment variables
Required: `IGDB_CLIENT_ID`, `IGDB_CLIENT_SECRET`, `DATABASE_URL`. Optional: `SYNC_INTERVAL_HOURS` (default 24), `IGDB_WEBHOOK_SECRET`.

### `QueryBuilder` usage
`QueryBuilder<Q>` is generic over any type implementing `QueryFields`. Use `.fields(Q::core_fields())` to request the minimal recommended set, or `.all_fields()` to request `*`. The `.filter()` method accepts strings with or without a leading `where ` — both are handled.

### Integration test setup
Tests in `igdb/tests/` share a `common::setup()` helper that uses `OnceLock` to initialize credentials once per test binary. A shared `governor` rate limiter is also reused across tests in the same binary to avoid exceeding the IGDB rate limit.
