# AGENTS.md

Guidance for AI coding agents working in this repo. See `README.md` for the overview, API and configuration.

## Commands

```sh
cargo fmt --all
cargo test --locked --workspace --all-targets --no-fail-fast
cargo test --locked --workspace --doc --no-fail-fast          # --all-targets skips doctests
cargo clippy --locked --all-targets --workspace -- -D warnings   # CI fails on any warning

cargo build --locked --workspace
cargo run                                        # needs PostgreSQL and IGDB credentials
cargo test -p igdb query_builder_new_is_empty    # single test by name
cargo test -p igdb --test games -- --ignored     # one live IGDB integration test file
cargo test --workspace --test database -- --ignored   # database tests only, needs PostgreSQL
cargo test --workspace -- --ignored              # all ignored tests (database and live IGDB API)
cargo run --example get_all_games_core           # live API dump to a gitignored *.jsonl file
```

CI (`.github/workflows/ci.yml`) runs fmt check, clippy and tests (on x86_64 and arm64) using the Rust toolchain pinned in `rust-toolchain.toml` (rustup installs it automatically). Builds rely on the committed sqlx cache. The `test` jobs run a PostgreSQL service, which is only used by the database tests. Run all of these checks before finishing a code change, and focused tests while iterating. The job names `fmt`, `clippy`, `ubuntu-latest / test` and `ubuntu-24.04-arm / test` are required status checks on `master`, so renaming a job also means updating the branch protection rules.

Configuration comes from environment variables or `.env` (see `src/config.rs`): `IGDB_CLIENT_ID` and `IGDB_CLIENT_SECRET` are required; the database comes from `DATABASE_URL` or, when that is unset or blank, the `PG*` variables sqlx reads itself (`PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`, `PGDATABASE`); `SYNC_INTERVAL_HOURS` (default 24) and `IGDB_WEBHOOK_SECRET` are optional. Set `RUST_LOG` to see log output.

## Layout

The root package is the service: a library (`src/lib.rs`) with a small binary in `src/bin/games-service.rs`. It is an Axum REST API on `[::]:8000` (routes are wired in `src/lib.rs`; all but `/health` are nested under `/v1` in `v1_routes`) that also syncs game data from IGDB into PostgreSQL. Data moves from `igdb` through conversion into `domain` types, which `data` stores and the routes return as JSON.

- `igdb-core`: the `AsStr`, `QueryFields` and `Endpoint` traits, the typed filter `Field` with its kinds and the `FieldType` and `Operand` traits (`src/field.rs`), and `push_string_literal`, which escapes text for a query.
- `igdb-derive`: `#[derive(SparseDebug)]` implements `Debug` without the fields that have no value (`None`, an empty `Vec`), in declaration order. `#[sparse_debug(as_str)]` on a field prints its `as_str()`, which `Url` needs. `#[derive(FieldNames)]` generates a `{Struct}Fields` enum. Its variants (`GameFields::Name`) select and sort fields. Its constants (`GameFields::name`) are `Field`s for filters, typed by the struct and the field's Rust type.
- `igdb-types`: IGDB response structs, re-exported as `igdb::models`.
- `igdb`: API client that owns its credentials (`Igdb::new` takes anything that is `Into<Arc<str>>`, so `Igdb` is `'static` and cheap to clone) with Twitch OAuth token refresh, a `governor` limit of 4 requests per second (shared between clones), a 10 second connect and 30 second total timeout on every request, one retry with a new token after a `401`, `Error::is_temporary` to tell whether another attempt can help (the crate does not retry those itself), and a typed Apicalypse `QueryBuilder`, which requests the model's `core_fields()` until `.fields(..)`, `.field_path(..)` or `.all_fields()` chooses others. `Igdb::query` takes a builder, so IGDB's own default fields are never used. `with_api_url` and `with_token_url` replace the live addresses; the unit tests in `igdb/src/lib.rs` use them to run the client against a local fake server (`fake_api`) without credentials. `.filter()` takes a `Filter<Q>` built with `Condition` (`igdb/src/filter.rs`) from those constants, so a field of another entity, a value or operator that doesn't fit the field's type, and decimals (which IGDB rejects) don't compile; `compile_fail` doctests on `Condition` cover this. IDs have a type per entity (`GameModeId`, `ThemeId`, ...), so a plain number or another entity's ID doesn't compile either. Fixed values have constants (`GameTypeId::MAIN_GAME`, `PopularityTypeId::PLAYING`); add one when Rust code names a value, and check it against the live API. Raw strings go through `.filter_raw()`, which nested fields need. `~` (the `_ignore_case` conditions) ignores case; `=` doesn't, and doesn't find text with a backslash.
- `domain`: the service's own models.
- `data`: PostgreSQL repository that takes and returns `domain` types.

Conversions from IGDB types live in `src/convert.rs`. A game missing `name`, `slug`, `game_type`, `first_release_date`, `created_at` or `updated_at` is skipped. `cover_image_id` is always `None`: `src/jobs/games.rs` requests `cover` without expanding `cover.image_id`, and `convert.rs` does not read it.

A new IGDB entity needs a struct in `igdb-types` with `FieldNames` and `SparseDebug`, a `QueryFields` impl, plus an `Endpoint` impl, which gives its path to `Igdb::query`. Every field type needs a `FieldType` impl (new ID types go in the `ids!` invocations, which also make them usable in filters; a reference field holds the ID type of the entity it points to, so a field is never a bare `u32`). Filters rely on those Rust types, so check a field's type against what the API sends.

### Sync

Background work is in `src/jobs/`: `sync.rs` schedules a run and sets its order, `games.rs`, `popularity.rs` and `collections.rs` each sync what they are named after, and `reference.rs` syncs game types, genres and platforms.

`jobs::sync::run_sync` runs in a background task at startup and then every interval. Popularity is synced first (see below). Every IGDB request the service makes goes through `retry::igdb_request` (`src/retry.rs`), which makes up to 3 attempts, 1 and then 2 seconds apart, while the error is temporary. Genres, platforms and game types are fetched in full each time. Games are fetched in full on the first run, and afterwards only those updated or released since `sync_state.last_games_sync_at`. Games are paged by id, never by offset, so that a game removed during a sync can't make it skip another one. If the first page is full, the remaining ids are split into ranges, the last without an upper bound, which four workers page through. They send pages to a single consumer, which saves each page with one statement (`data::games::upsert_many`). If that fails, it saves the page one game at a time, so only the bad games count as failed. Committing each game separately made a full sync several times slower.

Only game types 0, 4, 8 and 9 (main game, standalone expansion, remake, remaster) with no `version_parent` and a release date in the past are fetched.

The release check in `games_filter` is needed because unreleased games are excluded, and reaching a release date may not change `updated_at`. `last_games_sync_at` only advances if every game request and upsert succeeds, so a game that always fails to save keeps it from advancing. Failed genre, platform and game type upserts are only logged, since those are re-fetched on every run.

Collections (IGDB series) are fetched in full on every run, after popularity, paging by id like popularity, and replace `collections` and `collection_games` in one transaction. The replacement follows the same safety rule as popularity (nothing replaced if a request fails or the result is empty or under half the stored count), and its errors are only logged and never affect `last_games_sync_at`. `collection_games` has no foreign key to `games`, because IGDB lists games that are not stored; join `games` where only stored games count.

Popularity is IGDB popularity type 3 ("Playing") and changes without `updated_at` changing, so every run fetches all of it, paging by primitive id, and replaces `game_popularity` in one transaction. Nothing is replaced if a request fails or the result is empty or under half the stored count. Its errors are only logged and never affect `last_games_sync_at`. `game_popularity` has no foreign key to `games`, because IGDB has values for games that are not stored; join before `LIMIT`. Values of different popularity types are shares of different totals, so don't add them together.

A migration that adds synced game columns should set `sync_state.last_games_sync_at` to `NULL`, which makes the next run a full resync that is retried until it succeeds. Stored games that are no longer eligible are not refetched.

Polling cannot detect deletions. They only arrive through `POST /v1/webhooks/igdb/games?method=delete`. The webhook rejects every request unless `X-Secret` matches `IGDB_WEBHOOK_SECRET`, and a missing or blank secret disables it. It responds before the update or delete has run. Create and update events use the same eligibility filter as the sync (`eligible_games_filter`); a stored game that stops matching is left unchanged. Request tracing logs headers, so add any new secret-carrying header to `sensitive_headers_layers` in `src/lib.rs`.

## Conventions

- Library crates return typed `thiserror` errors; `anyhow` is only used in the root package.
- Handlers return `Result<Json<T>, errors::Error>`; add a variant to `src/errors.rs` for a new kind of failure rather than building error responses in a handler. They extract only the state they need (`State<PgPool>`), through `FromRef` in `src/state.rs`.
- Avoid `unwrap` and `expect` outside `main`. Propagate errors instead.
- Prefer iterators over manual loops, unless the iterator chain becomes hard to read.
- Write good doc comments (`///`) on public items. Keep inline code comments minimal and only for non-obvious "why".
- Use `tracing` (`#[instrument]`, `info!`, etc.) for logging, not `println!`.
- Every crate has `[lints] workspace = true`. `unsafe` is forbidden. `clippy::pedantic` is set to `warn`, but CI's `-D warnings` makes those warnings fail the build. Don't weaken lints, skip tests or suppress failures to make a change pass.
- Add or update tests for behavior changes, including invalid-input and edge cases.
- Declare shared dependencies in `[workspace.dependencies]` and reference them with `.workspace = true`.
- In `igdb-types`, optional fields use `skip_serializing_if`, vectors also use `default`, Unix timestamps are `jiff::Timestamp` and use jiff's `timestamp::second::optional` deserializer, imported as `ts_seconds_option` (with `default`), stored strings are generally `Box<str>`, and the models derive `Debug` with `SparseDebug` to leave out empty fields. IDs are newtypes in many places, with a hand-written `Debug` that prints only the inner value.
- Database tests are in `data/tests/database/`, one module per `data` module and shared fixtures in `main.rs`. They use `#[sqlx::test]`, which gives each test a migrated database of its own on the server in `DATABASE_URL` (`.env` included, so point it at a development server). `#[ignore]` them so that other tests run without a database. CI runs only that target of the ignored tests.
- Tests in `igdb/tests/` are `#[ignore]`d because they need API keys. They get their client from `common::setup()`, which loads `.env` and shares one rate limiter per test binary.
- Update `README.md` when setup, configuration or API behavior changes, and keep this file current when structure, workflows or conventions change.
- Avoid unrelated formatting or refactoring in the same change.
- The release workflow reads the same toolchain file. Toolchain bumps belong in their own PR, which is where new clippy lints get fixed. Don't switch CI back to floating `stable`.
- `CLAUDE.md` only contains `@AGENTS.md` so Claude Code loads this file. Keep the guidance here, not there.

## Database

- `data` has a module per kind of data (`games`, `collections`, `search`, ...); callers use them by path, such as `data::games::list`. Rows and their conversion into `domain` types are in `src/models.rs`.
- SQL lives in `data/queries/<module>/`, one statement per file, and is loaded with the compile-time checked sqlx macros (`query_file!`, `query_file_as!`, `query_file_scalar!`). Don't write SQL inline. The exceptions are `games::list` and the ranking of `search::by_name` (see below). If `DATABASE_URL` is set, including through `.env`, they check against that live database unless `SQLX_OFFLINE=true`. Set it to build without a database.
- Migrations are in `data/migrations/` and run on startup. Never edit an existing migration; add a new one. `005` creates `pg_trgm` and `006` `unaccent`, which need `CREATE` on the database.
- After changing a query or migration, refresh the offline cache by running `cargo sqlx prepare` in `data/` against a migrated database (`DATABASE_URL` set), using a sqlx-cli version that matches the `sqlx` dependency, and commit the changes. The only cache is `data/.sqlx/`, in the one crate with compile-time checked queries. Don't add a root `.sqlx/` (`cargo sqlx prepare --workspace` writes one).
- `games::list` builds its query at runtime with `QueryBuilder` (`build_query` in `data/src/games/list.rs`), so sqlx does not check it. Push only fixed text as SQL and bind every value. A filter is only added when it is used. A new filter or sort needs database tests in `data/tests/database/list.rs`, including in the test that runs every sort with every filter. `total_rating` and `popularity` only sort descending, so `order` is ignored for those sorts. The route's defaults are `first_release_date` and `desc`.
- `games::list` hides games with theme 42 (Erotic); `games::by_id` and the sync don't. `multiplayer` matches game modes 2, 3, 5 and 6. The `name` parameter is escaped by `like::containing` for `ILIKE`; both sides go through `immutable_unaccent` (the expression `games_name_trgm_idx` indexes), so accents are ignored. The popularity sort also compares the unescaped name for its exact and prefix ordering.
- `search::by_name` (`GET /v1/search`) ranks with the SQL in `data/queries/search/rank.sql`, which sqlx does not check: it runs unprepared (`persistent(false)`, which the macros can't do) so that every name gets its own plan. One statement ranks games and collections together with the tiers of the popularity sort, then the games are loaded by id. A collection scores the summed popularity of its stored, non-erotic games, and is left out without such a game. A generic plan took about twice as long for one and two character names, and PostgreSQL switched to it on its own. Don't force custom plans with `plan_cache_mode` instead: on PostgreSQL 19 that doubled the cost of every `immutable_unaccent` call. The tier `CASE` is repeated in both branches so that parallel workers compute it. When changing the query, compare `EXPLAIN (ANALYZE)` timings with the values written into the SQL, and add tests in `data/tests/database/search.rs`.
- `games::list` runs with `persistent(false)` so that each search gets a custom plan (its doc comment explains why). When changing search, compare `EXPLAIN (ANALYZE)` of a `PREPARE`d statement under both `plan_cache_mode` values, including one and two character names; compare timings only between runs with the same value.
- `collections::by_id` and `games::list` with `collection_id` must agree on which games count: stored ones without theme 42. A database test compares them.
- Adding a game column touches a new migration, `domain::Game`, `GameRow` and its `TryFrom`, `UpsertRow` and `queries/games/upsert_batch.sql`, `queries/games/get_by_id.sql` and `get_by_ids.sql`, the column list in `build_query`, `src/convert.rs`, `GAME_FIELDS` in `src/jobs/games.rs`, the fixture in `data/tests/database/main.rs` and the query cache. `domain::Game` is the API response, so mark internal columns `#[serde(skip_serializing)]`; a test in `src/convert.rs` pins the serialized keys.
- sqlx has no jiff support. `data/sqlx.toml` maps `TIMESTAMPTZ` to `jiff_sqlx::Timestamp` in the query macros, so rows and parameters use that wrapper (`to_jiff`, `to_sqlx`). Keep it inside `data`; other crates use `jiff::Timestamp`.
- `.env` is for local use. Never print, hard-code or commit its values.

## Git

- Commit messages follow Conventional Commits (`feat:`, `fix:`, `chore(deps):`).
- Dependency bumps come from Renovate. Don't hand-edit `Cargo.lock` beyond what cargo produces.
- Pushing a `vX.Y.Z` tag triggers `.github/workflows/deployment.yml`, which builds the Docker image, creates the GitHub release and, for stable tags, triggers the Portainer redeploy (`deploy` job, secret `PORTAINER_WEBHOOK_URL`). The tag must match the `games-service` version in `Cargo.toml` and `Cargo.lock`, and the release is created by the workflow, never by hand. Don't tag or create releases unless asked.
