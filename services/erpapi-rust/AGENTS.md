# Laravel for Rust Application

This is a JSON API built with Laravel for Rust. It replaces the Node.js service in `functions/erpapi` and must keep that service's HTTP contract, because the Flutter app (`apps/mobile`) and the print bridge (`services/print-bridge`) call it.

## Project Layout

- `src/app.rs` — Application configuration (`Application::configure()`) and routing.
- `src/routes/` — Route definitions (`api.rs`).
- `src/http/handlers/` — Request handlers organized by resource.
- `src/http/guards.rs` — The request guard that verifies Supabase Auth session tokens and loads the signed-in employee.
- `src/http/agent_auth.rs`: The request guard for the print bridge (`X-Print-Agent-Token`), which loads the device the token belongs to.
- `src/actions/`: Multi-step operations shared by handlers (for example posting a printed job's income into finance).
- `src/http/handlers/rbac_*`: The user-management routes (roles, permissions, employees, audit logs, system reset), split by resource.
- `src/http/handlers/attendance_*`: The attendance routes (office locations, records and leave, clock-in and clock-out, face enrollment), sharing the day, geofence, and row helpers in `attendance.rs` and the face-descriptor math in `face.rs`.
- `src/http/handlers/payroll_*` — The payroll routes (`runs`, item adjustments, approval, disbursement, and PDF slip generation/signing).
- `src/http/handlers/storage.rs` — User storage presign routes (`presign-upload` and `presign-download`), sharing `StorageApi` helpers in `agent_storage.rs`.
- `src/http/handlers/notifications.rs` & `src/actions/notifications.rs` — Notification routes (`/api/notifications*`), post-mutation dispatch middleware, and pure-Rust FCM HTTP v1 OAuth2 RS256 push delivery.
- `src/http/handlers/ai_{admin,public}.rs`, `ai.rs`, & `src/actions/{ai_crypto,ai_provider,web_fetch,rate_limit}.rs` — Admin AI config/test/logs/autofill (`/api/ai/*`) and public consultation (`/api/public/ai/*`) with Node-compatible AES-256-GCM encryption, SSRF-guarded webpage extraction (`PublicDnsResolver`), and per-application `RateLimiter`.
- `src/http/handlers/portfolio_{admin,public}.rs` & `portfolio.rs` — Admin portfolio CRUD + SSRF-safe demo screenshot/OG capture (`capture_demo_variant`, `CaptureSleeper`) and public storefront catalog & 302 signed media proxy (`/api/public/portfolio/*`).
- `src/http/handlers/app_releases.rs` — Public version, changelog, and APK download redirect/JSON (`/api/app/{version,changelog,download/android}`) plus Owner-only release publish, notify, and delete (`/api/app/releases*`).
- `src/http/handlers/realtime.rs` & `src/actions/realtime.rs` — `POST /api/realtime/seal`, SSE `GET /api/realtime/events` (with Bearer or `?token=` via `SupabaseSseSessions`, `after_id` replay, and attendance scoping), PostgreSQL `LISTEN erp_events` `RealtimeHub`, and transactional `pg_notify('erp_events', ...)` via `emit_erp_event_in_tx`.
- `src/http/handlers/auth_onboarding.rs` & `src/actions/supabase_admin.rs` — 5 standalone auth/claim routes (`POST /api/auth/{username-lookup,claim-preview,activate-account,claim}` + `POST /api/me/username`) with per-IP rate limiting, transactional account activation auditing, and Supabase Auth Admin API client (`ensure_confirmed_supabase_user` with 422 paginated fallback + PUT update).
- `src/models/` — Database rows and models.
- `src/config/` — Application configuration structs.
- `src/console/` — Console commands.
- `src/events/` & `src/listeners/` — Application events and listeners.
- `database/migrations/` — Rust migrations compiled into the binary, for tables and columns added after the ERP schema that production already has.
- `tests/` — HTTP feature tests (`#[laravel::test]`). `tests/support/` starts a throwaway PostgreSQL for tests that need tables (`support::with_database`, `support::with_sessions`) and holds the production schema those tests start from (`tests/support/erp_baseline.sql`).

## Commands

On Windows, the machine's default Rust toolchain is the GNU one, which cannot build this project. Prefix cargo commands with `+stable-x86_64-pc-windows-msvc`, for example `cargo +stable-x86_64-pc-windows-msvc test`.

- Run tests: `cargo test` (filter by name, e.g. `cargo test health`)
- Database tests need no setup: `tests/support` starts a throwaway PostgreSQL whose binaries are downloaded once to `%USERPROFILE%\.theseus\postgresql`. A `DATABASE_URL` in the shell takes precedence, as on CI.
- Run app commands: `laravel <command>` (e.g. `laravel route:list`, `laravel list`, `laravel migrate`), or `cargo run -- <command>` if the `laravel` CLI is not installed
- Run the server locally: `cargo run`
- Lint Rust: `cargo clippy --all-targets`
- Format Rust: `cargo fmt`

## Conventions

- Check the installed framework docs first. Never guess Laravel for Rust APIs from Laravel PHP or other Rust frameworks—use the `writing-laravel-rust-apps` skill to locate and read the exact Markdown docs for the installed `laravel-rust` version.
- Check sibling files before adding new code and match the application's existing patterns. Be disciplined about creating new folders—organize cleanly by domain, keep a model's factory and policy in the same file as the model, and group small sets of events or listeners together rather than splitting every type into its own file.
- Keep handlers lean and resource-oriented, using standard CRUD actions (`index`, `show`, `create`, `store`, `edit`, `update`, `destroy`). When an operation doesn't fit those verbs, create a focused sub-resource handler module rather than adding custom verb functions to an existing resource.
- Write expressive, direct, idiomatic Rust. Favor clear domain names, short cohesive functions, and shallow structure over layers of indirection (no speculative repositories or abstract wrappers). Use comments sparingly—only for a non-obvious *why*, never to narrate what the code does.
- Keep tests straightforward and focused on app behavior. Write HTTP feature tests (`app.get`, `app.post`, etc.) with subsystem fakes (`queue::fake`, `mail::fake`, etc.), and test jobs, listeners, and scheduled logic directly in their own test files. Verify changes with real tests rather than throwaway scripts, and do not test framework behavior itself.
- Keep every response's status code and JSON shape identical to the Node.js service's, so existing clients keep working.
- A table name can never be a bind parameter. When SQL must be built at run time, take the name from a constant list of yours and wrap the statement in `sqlx::AssertSqlSafe(..)` (see `src/actions/system_reset.rs`).
- A `db::transaction` closure that returns `Ok` commits. To discard its writes on a rejected request, return `Err` from the closure and turn the error back into an HTTP response outside (see `rejected` in `src/http/handlers/agent_jobs.rs`).
- An object key a client sends must stay inside the folder the upload route issued for that employee (`face::owns_selfie_key`). The Node.js service accepts any key there, and whatever the key names is later signed, served, or deleted with the service role.
- The kernel removes `X-Forwarded-*` headers unless the sender is a trusted proxy (`trust_proxies`), so client IPs are read from `cf-connecting-ip` first, which passes through (see `resolve_ip` in `src/http/handlers/attendance.rs`).

## Skills

Load the relevant skill under `.agents/skills/` when working on these areas:

- `writing-laravel-rust-apps` — Locating version-matched framework docs, application structure, resource handlers, action functions, and Rust style.
- `database-and-models` — Models, typed queries, relationships, forward-only migrations, schema builder, and factories.
- `validation-and-input` — Typed request bodies (`Valid<T>`), query structs (`Query<T>`), authorization hooks, and custom rules.
- `auth-and-authorization` — Session/request authentication, auth pages, `#[policy]` structs, and permission checks.
- `queues-and-workflows` — Queued jobs, durable workflows, events, listeners, and scheduled tasks.
- `testing-laravel-rust-apps` — Writing feature tests, database/factory/seeder setup, faking subsystems, and testing jobs and scheduled code directly.
