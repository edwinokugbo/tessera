<p align="left">
  <img src="site/assets/logo.svg" alt="Tessera Logo" width="72" height="72">
</p>

# Tessera — The Living Database.

**Flexible at the surface. Hard at the core.**

*Adaptive on the surface. Hard at the code.*

Tessera (`tessera-db`) is a single-binary, AI-first embedded database built in Rust on a simple thesis: **80% of business software is just CRUD forms, tables, and workflows wrapped around a database.** Instead of bolting AI plugins onto a passive filing cabinet, Tessera embeds a structured-JSON UI compiler, semantic error interceptor, and hypermedia shell directly inside a deterministic ACID database runtime.

You define a **fixed, admin-controlled relational schema**, **RBAC policies**, and **PostgreSQL-style Row-Level Security (RLS)**. You start the server on a **blank homepage**. From there, Tessera compiles role-specific dashboards, forms, and views on demand—caching them as deterministic **UI DBlets** that hydrate in sub-millisecond time.

> **Full User Guide:** Read **[docs/USER_GUIDE.md](docs/USER_GUIDE.md)** directly in this repository, or click **User Guide** (`/help`) inside any running Tessera instance. The guide lives as external Markdown files in `docs/user-guide/`—completely decoupled from the Rust binary and `<50KB` shell so it adds **zero binary bloat** (override location with `TESSERA_DOCS_DIR`, or omit the folder in minimal containers).

---

## Why Tessera?

- **Fixed Truth, Fluid Interface:** Admins lock the relational schema, foreign keys, `NOT NULL`, `UNIQUE`, and `CHECK` constraints—accelerated by **persistent B-Tree secondary indexes** (`CREATE [UNIQUE] INDEX` / `DROP INDEX`, automatic `UNIQUE`/`FK`/`INTEGER PK` indexing, O(log N) constraint validation, **per-table incremental Arrow caching**, and RBAC/RLS-enforced **`EXPLAIN ANALYZE`**). End users get infinite, role-safe UI projections without ever causing schema drift.
- **PostgreSQL-Style Row-Level Security (RLS) in Plane A:** Security predicates (`USING` and `WITH CHECK`) are enforced deterministically at the Apache DataFusion `LogicalPlan::TableScan` leaf level (including `LEFT JOIN`s, CTEs, scalar/`EXISTS` subqueries, and aggregations)—never trusted to the LLM. Multiple users in the same role share a single cached `<5ms` UI DBlet safely.
- **Built-In Offline Admin DB Browser & Zero Lock-In:** A 100% deterministic, zero-AI database viewer (`/_admin/browser`) compiled into the binary for browsing tables, inline CRUD, inspecting `_ai_dblets`, `_ai_policies`, and `_ai_audit` (by Trace ID), running raw DataFusion SQL, and performing ACID **Import & Export** (`CSV`, `JSON`, `NDJSON`, `Parquet`, portable `.sql` dump, and hot `.tsr` binary snapshots)—even when your LLM is completely offline.
- **Zero-Bloatware by Default:** Starts as a pure blank slate (`.tsr`). Industry Starter Packs (`--pack`), Branding & Theme Tokens (`_ai_settings`), and the MCP bridge (`--mcp`) are strictly opt-in.
- **Fast-Path / Slow-Path Execution:** Cached DBlet reads (`GET /view/{slug}`), valid mutations (`POST /mutate/{table}`), and Admin DB Browser operations bypass AI completely. Models only wake up for new view compilation or non-security error guidance.
- **Tessera Theme Contract v1 (14.1 KB Offline Shell):** Zero build step, zero Tailwind JIT/CDN bloat. Uses Semantic Vanilla CSS (`--tsr-*` custom properties + frozen `.tsr-*` component whitelist + `data-status` attributes) validated by an HTML5 AST linter (`scraper`) and rendered with `MiniJinja` HTML auto-escaping forced ON.
- **Semantic Error Handling (`--debug` vs `--error-sink`):** Cryptic `FOREIGN KEY`, `CHECK`, or `ERR_RLS_DENIED` failures become plain-English explanations with a Trace ID (`Ref: TSR-XXXXXX`). Use `--debug` locally (locked to `127.0.0.1` by default) for a collapsible diagnostic drawer, or `--error-sink=log,email,webhook` in production so end users never see raw SQL or schema internals.
- **Linux-First Cross-Platform Single Binary:** Pure-Rust v0.1 targeting static Linux `musl` (`x86_64` & `aarch64`), Windows (`x86_64`), and macOS (`aarch64`).

---

## 3-Tier Instance & Multi-DB Isolation Topology

Unlike traditional database servers that lock you into either one giant shared cluster or manual multi-container orchestration, Tessera lets you choose your **exact security & blast-radius boundary purely by folder layout**:

| Mode | Example Launch Command | What Is Accessible |
| :--- | :--- | :--- |
| **1. Strict Single-DB Isolation** | `tessera serve data/hms/hms.tsr --port 8091` | Sees **only** `hms.tsr` (when alone in `data/hms/`). Zero shared ports or blast radius with `erp` or `payroll`. |
| **2. Isolated Domain / Group Service** | `tessera serve data/hms --port 8091` | Sees **all DBs inside `data/hms/`** (e.g., `hms.tsr` + `account.tsr`), completely isolated from `data/erp/`. |
| **3. Full Workspace Multi-DB** | `tessera serve data/ --port 8090` | Discovers all `.tsr` files in `data/` **and** 1-level subfolders (`data/hms/*.tsr`, `data/erp/*.tsr`) on a single port, with per-DB RBAC/RLS/file isolation. |

> Pair with `tessera service install` to run any of these tiers as an auto-starting background service on **Windows**, **Linux (`systemd`)**, or **macOS (`launchd`)**.

---

## Architecture: Strict Two-Plane Isolation

Tessera enforces a hard boundary inside one binary:

```text
┌──────────────────────────────────────────────────────────────────────────┐
│                        Tessera Single Binary                             │
│                                                                          │
│  ┌──────────────────────────────────┐  ┌──────────────────────────────┐  │
│  │ Plane A — Core Storage (Sacred)  │  │ Plane B — Agentic (Sandboxed)│  │
│  │ • redb ACID storage + snapshots  │  │ • Ollama / OpenAI JSON client│  │
│  │ • Fixed Schema + FK/CHECK engine │  │ • UI DBlet Compiler (EXPLAIN │  │
│  │ • DataFusion + TableScan RLS     │  │   + Theme Contract v1 linter)│  │
│  │ • Argon2id Auth + RBAC + Claims  │  │ • Semantic Error Interceptor │  │
│  │ • Offline Admin DB Browser       │  │ • Async ErrorSink (Audit/Hook│  │
│  │ • ACID Import/Export (Parquet/SQL│  │ • Opt-in MCP & Skills bounds │  │
│  │   ZERO AI imports or LLM calls   │  └──────────────────────────────┘  │
│  └──────────────────────────────────┘                                    │
│                                  │                                       │
│                   src/contracts.rs (Locked Traits)                       │
│                                  │                                       │
│  ┌────────────────────────────────────────────────────────────────────┐  │
│  │ Axum HTTP Server + Mandatory CSP + 14.1 KB Offline HTMX/CSS Shell  │  │
│  └────────────────────────────────────────────────────────────────────┘  │
└──────────────────────────────────────────────────────────────────────────┘
```

### Reserved `_ai_*` System Tables

Every `.tsr` file stores user-defined fixed tables alongside eight internal system tables (never accessible to non-admin queries):

| Table | Purpose |
| :--- | :--- |
| `_ai_roles` | Role definitions (`allowed_tables`, `can_write`, `can_compile_dblets`, `can_use_mcp`) |
| `_ai_policies` | PostgreSQL-style RLS `USING` and `WITH CHECK` predicates per table/role/operation |
| `_ai_users` | Users with Argon2id password hashes, role assignment, and `claims_json` |
| `_ai_settings` | Org particulars, `--tsr-*` Theme Contract v1 tokens, `custom_css`, inference & error sink config |
| `_ai_dblets` | Compiled, schema-versioned UI DBlets (`slug`, `bound_sql`, `html_template`, `is_pinned`) |
| `_ai_triggers` | Deterministic Plane A reactive triggers (`AFTER INSERT`/`UPDATE`/`DELETE`, `WHEN` guards, AuditDiff, SSRF-hardened HMAC outbound webhooks, Email/Messaging gateways) |
| `_ai_skills` | Opt-in skill manifests (Wasmtime runtime activates in Flight 2) |
| `_ai_audit` | Immutable audit log & full `DiagnosticBundle` records keyed by `Trace ID` (`TSR-XXXXXX`) |

---

## Building from Source

Requires **Rust 1.80+** (tested on Rust 1.96).

```bash
# Development build (fast compile for local testing)
cargo build --bin tessera

# Optimized release build (recommended for benchmarking)
cargo build --release --bin tessera
```

Binary output:
- Windows: `.\target\debug\tessera.exe` (or `.\target\release\tessera.exe`)
- Linux / macOS: `./target/debug/tessera` (or `./target/release/tessera`)

---

## Quickstart & Local Testing Walkthrough

### Option A: Pure Blank Slate

```bash
# 1. Initialize an empty .tsr database
tessera init acme.tsr

# 2. Start the server in local dev mode (bound to 127.0.0.1 with diagnostic drawer)
tessera serve acme.tsr --debug
```

### Option B: Instant Turnkey Demo (`acme-billing` Starter Pack)

Includes `vendors` + `invoices` schema with `FOREIGN KEY` and `CHECK (amount > 0)` constraints, `finance_manager` role, RLS policies, pre-compiled `<5ms` DBlets, and sample rows—**with zero hardcoded admin credentials** and works immediately even without an LLM:

```bash
# 1. Initialize with the opt-in sample billing pack + demo rows
tessera init demo.tsr --pack=acme-billing --demo-seed

# 2. Serve locally with --debug enabled
tessera serve demo.tsr --port 8080 --debug
```

### First-Boot Flow (6 Steps)

1. **Claim Root Admin (Zero Default Passwords):** On first run (zero users in `_ai_users`), Tessera locks `/` and prints a single-use cryptographic setup URL to your terminal:
   `http://127.0.0.1:8080/_admin/setup?token=<64-hex-token>`
   Open that URL to create the root Admin account.
2. **Explore Admin Manager (`/_admin`):**
   - Bind an inference provider (local **Ollama** e.g. `http://127.0.0.1:11434/v1` with `qwen2.5-coder` / `llama3.1`, or any OpenAI-compatible BYOK API key) and run the health check.
   - Review or edit DDL and click **Lock Schema**.
   - Create non-admin users (e.g., assign a user to `finance_manager` with custom claims if desired), inspect/add `_ai_policies` RLS rules, and customize `--tsr-*` Theme Tokens or `custom_css`.
   - Enable the public frontend.
3. **Explore the Offline Admin DB Browser (`/_admin/browser`):**
   - Browse user and `_ai_*` tables, edit rows inline, run raw DataFusion SQL, inspect `_ai_dblets`, `_ai_policies`, and `_ai_audit` by Trace ID, and run CSV/JSON/NDJSON `--dry-run` imports or CSV/JSON/Parquet/SQL exports—even with no LLM configured.
4. **Use the Thin Frontend Shell (`/`):**
   - Log in as a user, view pinned `<5ms` DBlets at `/view/{slug}`, or type a prompt into `#tsr-prompt-bar` (e.g., *"Show me all unpaid invoices over $1,000 grouped by vendor, with a button to record a partial payment"*) once an inference endpoint is bound.
5. **Test Semantic Errors & RLS:**
   - Submit a negative amount or attempt to delete a vendor with open invoices to see the plain-English error banner + Trace ID (`Ref: TSR-XXXXXX`) + collapsible diagnostic drawer (visible only under `--debug`).

---

## CLI Reference

```bash
# Initialize a blank database or load an opt-in .tsrpack directory/name
tessera init <db_path> [--pack <name_or_path>] [--demo-seed]

# Serve the embedded database, Admin Manager, DB Browser, Thin Shell, REST API, and optional pgwire DB port
tessera serve <db_path> \
  [--host 127.0.0.1] \
  [--port 8080] \
  [--debug] \
  [--unsafe-remote-debug] \
  [--error-sink log,email,webhook] \
  [--mcp] \
  [--headless] \
  [--db-port 5433] \
  [--db-bind 127.0.0.1] \
  [--db-allow-ips 127.0.0.1/32,10.0.0.0/8] \
  [--tls-cert cert.pem --tls-key key.pem] \
  [--unsafe-no-tls] \
  [--vault-key-file /etc/tessera/vault.key]

# Import CSV, JSON, or NDJSON into a table in a single ACID transaction
tessera import <db_path> --table <name> <input_file> [--format csv|json|ndjson] [--dry-run]

# Export a table (CSV/JSON/Parquet), portable full SQL dump, or hot crash-safe .tsr snapshot
tessera export <db_path> --table <name> --format csv|json|parquet [-o <file>]
tessera export <db_path> --full --format sql [--include-system] [-o <file>]
tessera export <db_path> --snapshot -o <backup.tsr>

# Preview or apply versioned, checksum-verified SQL migrations (ALTER TABLE, DROP TABLE, CREATE VIEW)
tessera migrate <db_path> [--dir <migrations_dir> | --file <migration.sql>] [--dry-run] [--status] [--unlock]

# Online VACUUM storage compaction & rotating SHA-256 verified hot backups
tessera vacuum <db_path>
tessera backup <db_path> --out-dir <dir> [--retain 7] [--verify]
```

---

## HTTP Routes Overview

| Route | Auth | Plane | Purpose |
| :--- | :--- | :--- | :--- |
| `GET /`, `GET /app` | Public / Session | A | Setup lock -> Public Front Page (when `Frontend Active` ON) or blank login -> Authenticated Thin Shell (`/app`) |
| `GET /login`, `POST /login`, `POST /logout` | Public | A | Argon2id authentication (`HttpOnly; SameSite=Lax` session cookie) |
| `GET /view/{slug}` | Session | A | `<5ms` fast-path cached DBlet hydration (RLS-rewritten, per-user personal overrides + `?default=1`) |
| `POST /view/{slug}/personal` (+ `/reset`) | Session | B -> A | Save or reset per-user customized view overrides (schema-version guarded, LRU capped) |
| `POST /prompt` | Session (`can_compile_dblets`) | B -> A | Compile new UI DBlet (`EXPLAIN` + Theme Contract v1 lint + cache); supports `/view`, `/form`, `/ask`, `/find` |
| `POST /voice/transcribe` | Session | B | Hands-free voice command transcription (Web Speech API + automatic multimodal `input_audio` WAV fallback + spoken send triggers) |
| `POST /mutate/{table}` | Session (`can_write`) | A (B on err) | Deterministic ACID mutation with `WITH CHECK` RLS + semantic errors |
| `GET /public` | Public | A | Public Front Page Studio (4 zero-code layout templates + embedded public forms/reports + optional compile-once AI enhancement) |
| `GET /public/{slug}`, `POST /public/{slug}/submit` | Public | A | Instant Public Forms (anonymous `INSERT`-only, zero `SELECT`, rate-limited) & `<5ms` Public Reports |
| `GET /help`, `GET /help/{slug}` | Public | A | Decoupled on-disk User Guide reader & keyword search (`docs/user-guide/*.md` or `TESSERA_DOCS_DIR`, zero binary bloat) |
| `GET /auth/oauth/start`, `/auth/oauth/callback` | Public | A | Per-DB Opt-In OAuth/SSO login (Google, GitHub, OIDC) |
| `GET/POST/PATCH/PUT/DELETE /api/v1/data/{table}` & `POST /api/v1/batch` | API Key (`Bearer`) | A | PostgREST-grade REST/JSON API (12+ typed filter ops, `select`, multi-`order`, `Prefer: count=exact`, `after_pk` cursor pagination, `PATCH`, `ON CONFLICT` upsert, bulk array inserts, & atomic multi-table `/api/v1/batch`) with SHA-256 keys, scopes, CIDR pinning, RPM caps & Plane A RLS |
| `GET /api/v1/realtime/{table}` & `GET /api/v1/realtime` | API Key (`realtime:read` / `data:read`) or Session | A | Native Plane A Realtime SSE change streams (strictly post-commit, per-subscriber RLS visibility transitions, typed column filters, `Last-Event-ID` replay, `: keep-alive`, `resync_required` & per-DB isolation) |
| `GET/POST/DELETE /api/v1/storage/{bucket}/*`, `/storage/v1/signed/*`, `/storage/v1/public/*` | API Key (`storage:read`/`write`) / Session / HMAC / Public | A | Per-DB Object & File Storage Buckets (`_ai_buckets`, 256 KB content-addressed deduplicated chunks with ACID GC, MIME/quota enforcement, `ETag`/`304`, HMAC-SHA256 signed URLs, & mandatory `default-src 'none'; sandbox` Anti-XSS serving headers) |
| `GET /api/v1/dblets/{slug}` | API Key (`dblets:read`) | A | `<5ms` zero-AI JSON hydration of compiled DBlets with full RLS |
| `POST /api/v1/ask` | API Key (`ai:ask`) | B -> A | Opt-in natural-language JSON query endpoint |
| `POST /api/v1/webhooks/{trigger_id}` | HMAC-SHA256 | A | Inbound signed webhooks with constant-time RFC 2104 HMAC verification & ±5-min replay window |
| `GET /assets/{htmx.js,tessera.css,theme.css}` | Public | A | Offline `<50KB` shell assets + live Theme Studio presets, dark mode & `_ai_settings` CSS variables |
| `GET/POST /_admin/setup` | One-time Token | A | First-boot root Admin claim (zero default passwords) |
| `GET /_admin` (+ sub-routes) | Admin | A / B | Schema lock, ERP/HMS Templates, Schema Migrations & Virtual Views (`/_admin/migrations`), Column Masking & Encrypted Vault (`/_admin/security`, `/_admin/vault`), Object Storage Buckets (`/_admin/storage`), Roles (inline table picker), Users, DB Users (`SCRAM-SHA-256` at `/_admin/db-users`), Reactive Triggers (`/_admin/triggers`), RLS, Theme Studio, Public Links, Per-DB Plugins, Crons, API Keys, Webhooks & CIDR Rules |
| `GET /_admin/browser` (+ sub-routes) | Admin | A only | 100% offline multi-DB browser (`DB -> Table -> Rows`), clickable sort, live filters, pagination, SQL console, `.sql`/CSV/JSON Import, Export & Table Merge (`CTAS` with dry-run preview) |
| `GET /healthz`, `GET /readyz` | Public | A | Zero-leak Kubernetes/Docker liveness & `redb` readiness probes (`200` / `503`) |
| `GET /_admin/health` (+ `/vacuum`, `/backup`) | Admin | A only | Storage/index/cache telemetry, online `VACUUM` compaction & rotating verified backups |
| `POST /_mcp` | Session (`can_use_mcp`) | B -> A | Opt-in JSON-RPC 2.0 MCP bridge (enabled only with `--mcp`) |
| `tcp://<db-bind>:<db-port>` (`pgwire`) | SCRAM-SHA-256 / PG v3 / API Key | A only | Dedicated PostgreSQL Wire Protocol v3 port (Simple + Extended Query Protocol `Parse`/`Bind`/`Describe`/`Execute`/`Sync`, real PG Type OIDs, RLS-enforced SQL DML + `RETURNING`, ACID `BEGIN`/`COMMIT`/`ROLLBACK`, RBAC-sliced `information_schema`/`pg_catalog`, pure-Rust `tokio-rustls` TLS upgrade, & socket-layer CIDR firewall) |

---

## Tessera Theme Contract v1

Every AI-compiled UI DBlet is linted via an HTML5 AST parser (`scraper`) before caching:

- **CSS Custom Properties (`_ai_settings`):** `--tsr-primary`, `--tsr-surface`, `--tsr-text`, `--tsr-border`, `--tsr-radius`, `--tsr-font` (plus optional `custom_css` override). Updating tokens restyles all cached DBlets immediately with zero recompilation.
- **Fixed Shell Anchors:** `#tsr-shell`, `#tsr-sidebar`, `#tsr-nav`, `#tsr-prompt-bar`, `#tsr-stage`.
- **Frozen Component Class Whitelist:** `.tsr-grid`, `.tsr-card`, `.tsr-kpi`, `.tsr-badge`, `.tsr-alert`, `.tsr-alert-error`, `.tsr-empty`, `.tsr-actions`. Invented utility classes are rejected.
- **Status Attributes:** `data-status="paid|overdue|pending|active|inactive"`, `aria-busy="true"`.
- **Security Rules:** Zero `<script>`, `<style>`, `<iframe>`, `on*` handlers, `javascript:` URIs, or MiniJinja `| safe` bypasses. Every HTML response carries:
  `Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none';`

---

## Static-Fire Test Stand & Verification

Run the complete automated verification suite locally:

```bash
# Format & strict lint gate
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings

# Unit tests + all 5 integration suites (72 tests total)
cargo test --verbose

# Release-mode Gate 4.1 (<5ms p99 under 100 concurrent RLS tasks, 0 LLM calls)
cargo test --release --test latency_gate -- --nocapture

# Release-mode Gate 2.1 (1,008 real abrupt-kill crash-recovery cycles)
cargo test --release --test acid_fuzz -- --nocapture
```

### Observed Flight 1 Verification Results (Windows `x86_64`)

- **Formatting & Linting:** `cargo fmt --check` PASS, `cargo clippy --all-targets -- -D warnings` PASS (`0` warnings).
- **Unit & Integration Suite:** `72/72` passed (`45` unit tests + `16` red-team security tests + `5` import/export tests + `3` crash-fuzz tests + `2` latency-gate tests + `1` full 90-second E2E demo test).
- **Gate 2.1 Crash-Fuzzing (`--release`):** `1,008` abrupt child-process kills across `16` `.tsr` databases in `44.3s` — `2,110` committed rows & `546` DBlets recovered with **`0` corruptions**.
- **Gate 4.1 Fast-Path Latency (`--release`, 100 concurrent tasks, RLS active, 0 LLM calls):** **`p50 = 0.072ms`**, **`p99 = 0.165–1.152ms`** *(well below the `<5.0ms` gate)*.
- **Gate 4.3 Thin Shell Payload:** **`14,467 bytes` (~14.1 KB)** total (`< 50 KB` budget), 100% offline.

---

## Roadmap

- **Flight 1 (v0.1 — Shipped):** Pure-Rust single binary, Two-Plane Architecture (`redb` + `DataFusion`), fixed schema + FK/CHECK enforcement, PostgreSQL-style `TableScan` RLS + `WITH CHECK`, first-boot Admin claim, offline Theme Contract v1 floating shell & Admin command dock, cached `<5ms` UI DBlets, Semantic Error Interceptor + `--debug` / `--error-sink`, offline multi-DB Admin Browser (clickable sort, Supabase-style live filters, pagination, `.sql`/CSV/JSON import, Parquet/SQL export), opt-in `.tsrpack` / ERP & HMS templates & `--mcp`, and Static-Fire Test Stand.
- **Flight 2 (v1.0 — Shipped):**
  - **Persistent B-Tree Secondary Indexes, Incremental Arrow Cache & `EXPLAIN ANALYZE`:** Crash-safe order-preserving `redb` secondary indexes (`CREATE [UNIQUE] INDEX` / `DROP INDEX` with atomic backfill + auto-indexed `UNIQUE`/`FK`/`INTEGER PK` columns), O(log N) constraint probes & fast `lookup_by_index`, per-table dirty-set Arrow `MemTable` caching (zero rebuilds on unaffected tables), and RBAC/RLS-enforced `EXPLAIN ANALYZE` in the Admin SQL Console & DB Browser.
  - **Theme Studio & App Templates:** 6 one-click CSS templates (`Minimal Mono`, `Ocean Enterprise`, `Emerald Ledger`, `Midnight Obsidian`, `Warm Editorial`, `Aurora Studio`), 3 layouts (`sidebar`, `topnav`, `compact`), instant Dark/Light toggle (`tsr_color_mode`), branded monograms & taglines.
  - **Ergonomic Workspace & Tabbed Admin UI (`UX-01`–`UX-12`):** 6-tab **Admin Manager** (`Setup`, `Schema & Data`, `Access & Security`, `Themes & Portal`, `Integrations`, `Operations` + `Show All` & `#tab-*` deep-links), collapsible sidebar groups with one-click inline unpin (`×`), **View Action Bar** (`Pin`, `Unpin`, `Rename`, `Copy Link`, `Dismiss`), sticky table headers with horizontal scroll wrappers & non-clipping quick-filter popovers (`= 90`, `NOT "john"`, `EMPTY`), prompt history (`Alt+H` / Up/Down arrows), and global shortcuts (`Ctrl+K`, `Alt+M`, `Ctrl+Enter`).
  - **Hands-Free Voice Command:** Web Speech API + seamless `MediaRecorder` WAV -> `POST /voice/transcribe` multimodal fallback + adaptive VAD auto-stop + spoken send triggers (`"send"`, `"run it"`, `"execute"`).
  - **Instant Public Forms & Reports (`/public/{slug}`):** Anonymous `INSERT`-only forms (zero `SELECT`, rate-limited, submission caps, expiration) + `<5ms` read-only public reports.
  - **Per-DB Opt-In Web Plugins (`_ai_plugins`):** Cloudflare Turnstile/hCaptcha Bot Guard, Google/GitHub/OIDC OAuth/SSO, Email/Messaging/Payment Gateways — strictly isolated per `.tsr` database.
  - **Prompt-Driven Cron Engine (`_ai_crons`):** Compile plain-English schedules once via Plane B into 5-field UTC crons + `EXPLAIN`-verified SQL; executes deterministically in Plane A with 0 LLM tokens + manual Run Now + `_ai_audit`.
  - **Per-User Customized Views (`user_dblets`):** Personal user view overrides with schema-version staleness guard, LRU eviction cap, Admin policy toggle, and instant *"Switch to Default View"*.
  - **Admin Table Merge / Query-to-New-Table (`CTAS`):** Mandatory dry-run preview (inferred column types, proposed DDL, row counts, duplicate/null PK conflict checks) + atomic commit + AI merge drafting.
  - **PostgREST-Grade External REST/JSON API (`/api/v1/*`) & Atomic Batch (`/api/v1/batch`):** 12+ SQL-injection-proof typed filter operators (`eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `like`, `ilike`, `in`, `is.null`, `is.not_null`, `not.*`), column projection (`select`), multi-column `order`, post-RLS `Prefer: count=exact` (`X-Total-Count` / `Content-Range`), keyset cursor pagination (`after_pk` / `next_cursor`), `PATCH`, `ON CONFLICT` upsert (`merge-duplicates` / `ignore-duplicates`), bulk array inserts, atomic multi-table `/api/v1/batch` transactions, `<5ms` JSON DBlet hydration (`/api/v1/dblets/{slug}`), opt-in `/api/v1/ask`, SHA-256 API keys (scopes/CIDR/RPM), and Inbound RFC 2104 HMAC-SHA256 Webhooks (`/api/v1/webhooks/{trigger_id}`).
  - **Plane A Column-Level Security (Masking & Redaction) + Pure-Rust Encrypted Vault (`_ai_vault`, `/_admin/security`):** 6 deterministic masking modes (`deny`, `nullify`, `redact`, `mask_last4`, `mask_email`, `hash_sha256`) enforced at the `TableScan`/`MemTable` boundary before SQL aliases, subqueries, views, or `WHERE` filters across SQL, REST, `pgwire`, and Realtime SSE; plus fail-closed `XChaCha20-Poly1305` AEAD secrets vault (`TESSERA_VAULT_KEY` / `--vault-key-file`) with per-DB AAD, transparent `vault://` resolution in webhooks/plugins/inference, and zero export/UI leakage.
  - **Per-DB Object & File Storage Buckets (`_ai_buckets`, `/_admin/storage`, `/api/v1/storage/*`):** Portable single-file `.tsr` object storage (captured atomically by hot snapshots) with 256 KB content-addressed chunk deduplication & ref-counted ACID GC, strict path traversal defense, `max_file_bytes` / `quota_bytes` (`413`) & MIME allowlist + magic-byte sniffing (`415`), private bucket RBAC/owner isolation vs public buckets (`/storage/v1/public/*`), `ETag`/`304`, constant-time HMAC-SHA256 time-limited signed URLs (`/storage/v1/signed/*`), and mandatory Anti-XSS headers (`Content-Security-Policy: default-src 'none'; sandbox`, `X-Content-Type-Options: nosniff`, `Content-Disposition: attachment` for HTML/SVG/active payloads).
  - **Safe Schema Evolution (`ALTER TABLE`, `DROP TABLE`), RLS Virtual SQL Views & Versioned Migrations (`/_admin/migrations` & `tessera migrate`):** Single-transaction ACID `ALTER TABLE` (`ADD`/`DROP`/`RENAME COLUMN`, `RENAME TO`, `ALTER COLUMN SET/DROP NOT NULL & DEFAULT`, `ADD CONSTRAINT CHECK/UNIQUE/FK` with full existing-row validation & rollback), FK-safe `DROP TABLE`, PostgreSQL `security_invoker = true` virtual SQL views (`CREATE [OR REPLACE] VIEW`, `DROP VIEW`, `information_schema.views`, `pg_catalog.pg_class`, exported in `.sql` dumps), dry-run structural diff previews with destructive warnings, and SHA-256 checksum-verified idempotent migration ledger (`_ai_meta["migrations"]`).
  - **Deterministic Reactive Database Triggers (`_ai_triggers` & `/_admin/triggers`):** Post-commit Plane A trigger runtime (0 LLM tokens, bounded `512` queue, `8` max concurrent deliveries) with safe declarative `WHEN` guard AST (`OLD.*`/`NEW.*`), `AuditDiff` changed-column logging to `_ai_audit`, SSRF-hardened RFC 2104 `HMAC-SHA256` signed outbound webhooks (DNS + private/metadata IP blocklist, redirects disabled, 3x exponential retry on `5xx`, 0 retry on `4xx`), Email/Messaging Gateway dispatch, and Admin UI toggle/test/delete controls.
  - **Native Plane A Realtime Change Streams (SSE — `/api/v1/realtime/*`):** In-process post-commit Tokio broadcast bus + bounded `Last-Event-ID` replay ring buffer strictly per `.tsr` DB (Rule 9), delivering `INSERT`/`UPDATE`/`DELETE` SSE frames with per-subscriber Plane A RLS visibility-transition safety (synthetic `INSERT`/`DELETE` on cross-tenant scope transitions with zero field leakage), typed column filters (`eq`/`neq`/`gt`/`gte`/`lt`/`lte`/`in`), `: keep-alive` heartbeats, `resync_required` lag hints, and concurrent subscriber caps.
  - **Headless DB Mode (`--headless`), Full `pgwire` v3 (`Extended Query`, DML, Transactions, Catalog, Real TLS & `SCRAM-SHA-256`) & Packaging:** Pure-Rust PostgreSQL Wire Protocol v3 listener supporting Simple + Extended Query Protocol (`Parse`/`Bind`/`Describe`/`Execute`/`Close`/`Flush`/`Sync` with `$1..$N` placeholders for `psql`, `sqlx`, `psycopg3`, `pg`, JDBC, DBeaver), real PG Type OIDs (`BOOL`/`BYTEA`/`INT8`/`TEXT`/`JSON`/`FLOAT8`/`TIMESTAMPTZ`), RLS-enforced SQL DML (`INSERT`/`UPDATE`/`DELETE`/`RETURNING`), real ACID `BEGIN`/`COMMIT`/`ROLLBACK` transactions, RBAC-sliced `information_schema`/`pg_catalog` (never leaking `_ai_*`), real `tokio-rustls` TLS upgrade (`SSLRequest -> 'S'`), RFC 5802 `SCRAM-SHA-256` per-DB users (`/_admin/db-users`), socket-layer + per-DB CIDR IP allowlists, `FROM scratch` [Dockerfile](Dockerfile), and hardened [deploy/tessera.service](deploy/tessera.service).
- **Flight 3 (v2.0+ — Planned):** **Multimodal Ingest (Media-to-Table)** for Audio, Video, PDF, and Word (`.docx`) with Admin-approved Schema Proposals, **Expanded Multimodal Query Output** (deterministic `CSV`/`JSON`/`Markdown`/`PDF`/`Word (.docx)` + generative `Audio` TTS & `Video` narrated walkthroughs + hands-free Voice-to-Voice), Wasmtime-sandboxed `.tsrskill` Community Registry, hybrid vector search (`USearch`), Managed **Tessera Cloud**, and Enterprise Attach Mode (`PostgresProvider` / `OracleProvider`).

---

## Meet the Mascots — The Two-Plane Ratels

| **Plane A · Hard at the Core** | **Plane B · Flexible at the Surface** |
| :---: | :---: |
| <img src="site/assets/mascot-ratel.jpg" alt="Tessera Armored Ratel Mascot" width="240"> | <img src="site/assets/mascot-ratel-female.jpg" alt="Tessera Adaptive Ratel Mascot" width="240"> |
| Guards `redb` ACID transactions, `O(log N)` B-Tree indexes, `CHECK`/`FK` math, and `LogicalPlan` RLS. | Compiles plain-English & voice prompts into `<5ms` Theme Contract v1 views & public portals. |

---

## License & Tessera Cloud

- **Tessera Source-Available License v1.0:** The source code is visible and **free** for personal, educational, academic research, non-profit, and non-competing local evaluation/development use. See [LICENSE](LICENSE).
- **Commercial, Enterprise, Competitors & Tessera Cloud:** Commercial/enterprise production use, any hosted/managed database service competing with **Tessera Cloud**, and **any use or modification by competing database/DBaaS/AI-platform vendors** are strictly prohibited without a written Commercial License. **Tessera** and **Tessera Cloud** trademarks, logos, and mascots are protected under [TRADEMARK.md](TRADEMARK.md).
