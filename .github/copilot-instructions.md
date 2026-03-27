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
├── igdb           IGDB HTTP client + QueryBuilder
│   ├── igdb-core      Trait definitions only (AsStr, QueryFields)
│   ├── igdb-types     IGDB data structs (Game, GameType) — uses #[derive(FieldNames)]
│   │   └── igdb-field-derive   Proc-macro: generates {Struct}Fields enums
│   └── reqwest, governor (rate limiting)
├── domain         Domain models (early stage, currently minimal)
└── data           PostgreSQL layer (sqlx)
```

**`igdb-core`** defines two traits used across the workspace:
- `AsStr` — converts an enum variant to its `&'static str` field name
- `QueryFields` — associates a type with a `Field` type and a `core_fields()` slice

**`igdb-field-derive`** is a proc-macro crate. `#[derive(FieldNames)]` on a struct generates a companion `{Struct}Fields` enum with PascalCase variants, `&'static str` constants per field, `as_str()`, `names()`, and `has_field()`. Raw identifiers like `r#type` are handled correctly (constant is `r#type`, enum variant is `Type`). The generated enum also implements `AsStr`.

**`igdb`** wraps the [IGDB API](https://api.igdb.com/v4) via `reqwest`. `Igdb<'config>` handles Twitch OAuth 2 token exchange and refresh automatically. Requests are rate-limited to 4/second using `governor`. `QueryBuilder<Q: QueryFields>` builds IGDB's query language (Apicalypse) in a type-safe way.

**`games-service`** (root) is the Axum server. Currently the router has no routes — it only configures middleware (request ID, tracing, compression, sensitive header filtering). All service endpoints remain to be added.

**`data`** depends on sqlx with the `postgres` and `runtime-tokio-rustls` features. No queries are implemented yet.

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

### `QueryBuilder` usage
`QueryBuilder<Q>` is generic over any type implementing `QueryFields`. Use `.fields(Q::core_fields())` to request the minimal recommended set, or `.all_fields()` to request `*`. The `.filter()` method accepts strings with or without a leading `where ` — both are handled.

### Integration test setup
Tests in `igdb/tests/` share a `common::setup()` helper that uses `OnceLock` to initialize credentials once per test binary. A shared `governor` rate limiter is also reused across tests in the same binary to avoid exceeding the IGDB rate limit.
