# TESSERA — Master Specification, Architecture & Antigravity Blueprint

---

## PART 1: BRAND IDENTITY & POSITIONING

* **Project Name:** **Tessera** *(Package / Registry / GitHub: `TesseraDB` or `tessera-db`)*
* **Etymology:** From Latin *tessera* — an individual tile in a mosaic. Represents **DBlets** (compiled, role-specific UI and data tiles) snapping together dynamically to form a complete live application.
* **File Extensions:**
  * `.tsr` — Single-file database *(e.g., `acme.tsr`)*
  * `.tsrpack` — Opt-in Industry Starter Pack bundle *(schema, roles, starter DBlets)*
  * `.tsrskill` — Opt-in Wasm / declarative Skill package
* **Primary Tagline:** **Tessera — The Living Database.**
* **Secondary Tagline:** *Flexible at the surface. Hard at the core.*
* **Dev / Launch Punchline:** *Adaptive on the surface. Hard at the code.*
* **Design Philosophy:** **Zero-Bloatware, Opt-In Modularity.** The core binary is lean, blank-slate, and un-opinionated by default. Industry Starter Packs, frontend branding/themes, web plugins, custom/default Skills, and external agent connectors are strictly optional add-ons—never forced into the core setup.
* **CLI Interface:**

  ```bash
  tessera init acme.tsr                                   # Pure blank slate
  tessera init clinic.tsr --pack=healthcare-clinic        # Opt-in industry starter pack
  tessera skill install pdf-invoicer                      # Opt-in skill from community registry
  tessera serve acme.tsr --port 8080                      # Start engine, admin & thin frontend
  tessera serve acme.tsr --headless --db-port 5433        # Pure Plane A DB daemon (pgwire, localhost-only)
  tessera serve acme.tsr --db-bind 0.0.0.0:5433 --tls-cert cert.pem --tls-key key.pem --db-allow-ips 10.0.0.0/8
  tessera serve acme.tsr --debug                          # Local dev mode (127.0.0.1 diagnostic drawer)
  tessera serve acme.tsr --error-sink=log,email           # Live prod error routing with Trace IDs
  tessera serve acme.tsr --mcp                            # Optional: expose RBAC-scoped MCP bridge
  tessera export acme.tsr --table=invoices --format=csv   # Deterministic table export
  tessera export acme.tsr --full --format=sql             # Portable SQL dump (or --snapshot for hot .tsr)
  tessera import acme.tsr --table=invoices data.csv --dry-run
  ```
* **Target Market Wedge (Phase 1):** Single-node, high-performance embedded/SMB tier (SQLite / PocketBase / DuckDB footprint). Targets startups, internal-ops teams, agencies, and SMBs that need structured business software (ERPs, CRMs, clinics, portals) without maintaining a 3-tier database + API + frontend engineering stack.
* **Enterprise & Cloud Expansion (Phase 2+):** Managed **Tessera Cloud** (scale-to-zero SaaS), **Cloudflare Quick Spin-Up**, **Internal Routes Engine**, streaming WAL replication, and **Attach Mode** (mounting existing PostgreSQL/Oracle databases behind Tessera's `StorageProvider` trait).

### The 90-Second "Industry Gravity" Demo Script

1. Run one command: `tessera serve acme.tsr`.
2. Open `http://localhost:8080` — a completely blank page with only a login box.
3. Log in as `Finance Manager` and type: *"Show me all unpaid invoices over \$1,000 grouped by vendor, with a button to record a partial payment."*
4. A clean, interactive web interface materializes in \~3 seconds.
5. Refresh the browser — it loads in **under 5 milliseconds** (zero AI inference; served directly from the compiled UI DBlet, automatically scoped to the user's Row-Level Security policies).
6. Submit a negative payment or attempt to delete a vendor with open invoices — instead of a cryptic SQL constraint crash, Tessera explains the exact business rule in plain English and renders a one-click fix (while routing the full Trace ID diagnostic bundle to the admin log/email in production).

---

## PART 2: PRODUCTION `README.md`

> Copy this section directly into your repository's root `README.md`.

````markdown
# Tessera — The Living Database.

**Flexible at the surface. Hard at the core.**

Tessera is a single-binary, AI-first embedded database built on a simple thesis: **80% of business software is just CRUD forms, tables, and workflows wrapped around a database.** Instead of bolting AI plugins onto a passive filing cabinet, Tessera embeds a tiered intent router, sandboxed agents, and a hypermedia UI compiler directly inside the database runtime.

You define a **fixed, admin-controlled schema**, **RBAC policies**, and **PostgreSQL-style Row-Level Security (RLS)**. You start the server on a **blank homepage**. From there, Tessera compiles role-specific dashboards, forms, reports, and multimodal outputs on demand—caching them as deterministic **UI DBlets** that hydrate in microseconds.

### Why Tessera?
- **Flexible at the Surface, Hard at the Core:** Admins lock the relational schema, foreign keys, and `CHECK` constraints. Users get infinite, role-safe UI projections without ever causing schema drift.
- **PostgreSQL-Style Row-Level Security (RLS):** Security predicates (`USING` and `WITH CHECK`) are enforced deterministically in the storage/query engine—never trusted to the LLM. This guarantees prompt-injection immunity and allows 50 users in the same role to share a single `<5ms` cached UI DBlet.
- **Built-In Admin DB Browser & Zero Lock-In:** A 100% deterministic, zero-AI database viewer (`/_admin/browser`) compiled into the binary for browsing tables, editing rows, inspecting `_ai_dblets`, `_ai_policies`, and audit logs, running raw SQL, and performing ACID table/full-DB **Import & Export** (CSV, JSON, Parquet, SQL dump, hot `.tsr` snapshots)—even if your LLM is offline.
- **Zero-Bloatware by Default:** Start from a pure blank slate, or opt in to community **Starter Packs** (`.tsrpack`), lightweight **Branding & Theme Tokens** (Semantic Vanilla CSS with a published Theme Contract), **Web Plugins** (OAuth, Turnstile), and **Modular Skills** only when you need them.
- **Fast-Path / Slow-Path Execution:** Exact lookups, mutations, and cached DBlets bypass the AI completely (<5ms). Models only wake up for new view compilation, semantic queries, or error recovery.
- **UI DBlets (Compile Once, Hydrate Fast):** Prompt a dashboard or form once; Tessera verifies the SQL, compiles an auto-escaped HTML/HTMX template, and caches it. Every subsequent load runs at native storage speed.
- **Semantic Error Handling + Debug & Prod Error Sinks:** Cryptic `FOREIGN KEY`, `CHECK`, or RLS violations are translated into plain-English explanations with actionable recovery controls. Use `--debug` locally for full SQL/RLS diagnostics, or `--error-sink=log,email` in production so end users see only a safe Trace ID while admins receive the full diagnostic bundle.
- **Linux-First, Cross-Platform Single Binary:** Ships as a zero-dependency static `musl` binary for Linux (`x86_64` & `arm64`), plus native Windows and macOS executables.
- **Model-Agnostic & Frontier-Agent Ready:** Works with local SLMs (Ollama / OpenAI-compatible endpoints), BYOK APIs, and external frontier agents (Grok, Muse, Claude, Gemini) via an opt-in, RBAC/RLS-governed **Model Context Protocol (MCP)** bridge.

### Quickstart
```bash
# 1. Initialize a blank-slate database (or pass --pack=<domain> for a turnkey start)
tessera init acme.tsr

# 2. Start the engine, admin manager, DB browser, and thin frontend shell
tessera serve acme.tsr
````

Open the one-time setup URL printed in your terminal to claim the root Admin account, bind your local model (Ollama) or BYOK API key, lock your schema, and go live.

### Architecture at a Glance

Tessera enforces a strict **Two-Plane Architecture** inside one binary:

1. **Core Storage Plane (Deterministic & Sacred):** ACID storage, WAL, fixed schema enforcement, RBAC, Row-Level Security (RLS), Admin DB Browser, Import/Export, and deterministic query execution. Zero AI runs here.
2. **Agentic Execution Plane (Sandboxed & Async):** Runs local/BYOK inference, UI DBlet compilation, Wasmtime-sandboxed agent triggers, opt-in Skills, MCP bridge, and multimodal renderers under strict memory and timeout budgets.

### Status

🚧 **Active Development (Flight 1 — Single-Node Core).** Built iteratively with automated crash-fuzzing, latency gates, and adversarial security testing.

````

---

## PART 3: COMPLETE SYSTEM ARCHITECTURE SPECIFICATION

### 1. Core Architectural Philosophy: Two-Plane Isolation
A database's #1 job is ACID durability. An embedded agent stuck in a reasoning loop or a heavy PDF/media render must **never** crash or corrupt the storage engine.

1. **Plane A — The Core Storage Plane (Deterministic & Sacred)**
   * Owns disk persistence, ACID transactions, Write-Ahead Logging (WAL), fixed schema validation, foreign keys, `CHECK` constraints, RBAC, **PostgreSQL-style Row-Level Security (RLS)**, the Admin DB Browser, **Deterministic Table & Full-DB Import/Export**, and fast-path query execution.
   * **Zero AI inference is permitted in Plane A.**
2. **Plane B — The Agentic Execution Plane (Sandboxed & Async)**
   * Owns the Tiered Intent Router, SLM/LLM inference bridge, UI DBlet compiler, Semantic Error Interceptor, Async Agent Triggers, Opt-In Skills, MCP External Agent Bridge, and Multimodal Renderers.
   * Executes inside isolated worker pools and **Wasmtime** sandboxes with hard CPU-fuel, memory, and timeout caps.

---

### 2. From-Scratch Single-Binary Tech Stack (Rust)
Built in **100% pure Rust for v0.1** to ensure effortless cross-compilation to static Linux `musl` (`x86_64` & `arm64`), Windows, and macOS binaries without C/C++ FFI build friction.

| Layer | Technology / Crate | Role in Tessera |
| :--- | :--- | :--- |
| **Core Storage (Disk)** | `redb` *(pure Rust)* | Single-file, ACID key-value storage engine with zero schema opinions. Accessed behind a custom `StorageProvider` trait. |
| **Query Execution & RLS** | `Apache DataFusion` | Extensible, vectorized SQL/DataFrame engine built on Arrow. Rewrites `LogicalPlan::TableScan` nodes to enforce RLS predicates deterministically across JOINs, CTEs, and aggregations. |
| **Vector Index** | `USearch` *(Flight 2)* | Embeddable HNSW vector index stored alongside relational keys for hybrid semantic + exact queries. |
| **Inference Bridge** | `reqwest` (Ollama / OpenAI HTTP) | Pure-Rust structured JSON inference client for v0.1 (local Ollama or BYOK APIs). Native `llama.cpp` FFI is deferred to an optional feature flag in Flight 2 to keep v0.1 cross-compilation clean. |
| **Agent/Skill Sandbox** | `Wasmtime` *(Flight 2)* | Sandboxed WebAssembly runtime for Opt-In Skills and Agent Triggers with strict memory and CPU fuel limits. |
| **External Agent Bridge** | **MCP (JSON-RPC / SSE)** | Opt-in Model Context Protocol server allowing external frontier agents (Grok, Muse, Claude, Gemini) to operate on Tessera under strict RBAC + RLS. |
| **HTTP & Hypermedia** | `Axum` + `MiniJinja` | Embedded HTTP server serving the Admin Manager, Admin DB Browser, the <50KB Thin Frontend Shell, and auto-escaped HTML/HTMX UI DBlets. |
| **Frontend Shell & Styling** | `HTMX` + **Semantic Vanilla CSS** (`PicoCSS` + Theme Contract) | Compiled statically into the binary (~10KB CSS). Zero build step, zero Tailwind JIT/CDN bloat, minimal SLM token cost, and instant global theming via `_ai_settings` CSS custom properties. |

---

### 3. Linux-First Cross-Platform Engineering Rules
Even when developed on Windows, **Linux is the primary production target** for servers, Docker containers, and cloud edge nodes. Every contributor and agent MUST follow these rules from commit #1:

1. **Static `musl` Linux Binaries:** Release builds target `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` so the exact same executable runs on Ubuntu, Debian, Alpine, RHEL, and `FROM scratch` Docker images with zero `glibc` dependencies.
2. **WSL2 / Linux Parity Testing:** The `SIGKILL` crash fuzzer and full `cargo test` suite MUST be validated on Linux (via WSL2 locally and GitHub Actions CI) on every PR.
3. **File Locking & WAL Rotation:** Windows forbids renaming or unlinking open file descriptors (`os error 32`), whereas Linux allows it. All backup, compaction, and WAL checkpoint code must be tested on both Windows and Linux.
4. **Graceful Shutdown Signals:** Wire `tokio::signal` to handle both Linux `SIGTERM` (Docker/systemd) and Windows `Ctrl+C` so Plane A always flushes its WAL cleanly before exit.
5. **Path & Case Normalization:** Linux filesystems are case-sensitive. Normalize all `.tsrpack` asset paths and DBlet slugs to lowercase UTF-8 and use `std::path::PathBuf` everywhere—never hardcode `\` or `/` string concatenation.

---

### 4. Internal System Tables (Reserved `_ai_*` Namespace)
Every `.tsr` file stores user-defined fixed tables alongside eight internal system tables (plus `_ai_api_keys`, `_ai_plugins`, and `_ai_crons` in Flight 2):

1. **`_ai_roles`**: `id`, `name`, `allowed_tables_json`, `can_write`, `can_compile_dblets`, `can_use_mcp`.
2. **`_ai_policies`** *(PostgreSQL-Style RLS)*: `id`, `table_name`, `role_id` (`'*'` or specific role), `operation` (`'SELECT'` | `'INSERT'` | `'UPDATE'` | `'DELETE'`), `using_expr` (e.g., `owner_id = :auth_uid`), `check_expr` (for `INSERT`/`UPDATE` `WITH CHECK` validation).
3. **`_ai_users`**: `id`, `email`, `password_hash` (Argon2id), `role_id`, `claims_json` (e.g., `{"dept_id": "sales", "branch_id": "accra-1"}`), `is_admin`, `active`.
4. **`_ai_settings`**: `key`, `value_json` — Optional org particulars (`org_name`, `logo_asset`, `address`, `support_email`, `admin_alert_email`, `error_webhook_url`, `phone`, `currency`, `tax_id`), Semantic Vanilla CSS theme tokens (`--tsr-primary`, `--tsr-surface`, `--tsr-text`, `--tsr-border`, `--tsr-radius`, `--tsr-font`, `layout_preset`), and optional static `custom_css` override. Ships with clean monochrome defaults.
5. **`_ai_dblets`**: `id`, `slug`, `role_id`, `user_id` *(nullable; Flight 2 personal overrides)*, `visibility` (`'role'` | `'user'` | `'public'`), `prompt_text`, `bound_sql`, `html_template`, `output_format` (`html` | `pdf` | `docx` | `md` | `audio` | `video` | `csv`), `is_pinned`, `hit_count`, `schema_version`.
6. **`_ai_triggers`**: `id`, `target_table`, `event_type` (`AFTER INSERT` | `AFTER UPDATE` | `AFTER DELETE`), `skill_id`, `instruction`, `enabled`.
7. **`_ai_skills`**: `id`, `name`, `version`, `source_url`, `wasm_blob` *(or declarative manifest)*, `permissions_json`, `required_role`, `enabled`.
8. **`_ai_audit`**: `id`, `trace_id`, `user_id`, `action_type` (`COMPILE_DBLET` | `MUTATION` | `TRIGGER_RUN` | `CRON_RUN` | `ERROR_INTERCEPT` | `RLS_DENIED` | `SCHEMA_LOCK` | `SKILL_INSTALL` | `ADMIN_SQL` | `IMPORT_EXPORT` | `MCP_CALL`), `payload_json`, `created_at`.

---

### 5. Plane A Row-Level Security (RLS) Architecture
*See `RLS_AST_REWRITER_DESIGN.md` for the complete DataFusion `LogicalPlan` rewriting specification and Rust implementation.*

* **Zero Trust in the LLM:** The SLM never has to remember to write `WHERE owner_id = :user_id`. Even if prompt-injected, Plane A physically prevents unauthorized rows from leaving the storage engine.
* **Read Enforcement (`USING`):** Before any `bound_sql` (or MCP/API read query) executes, Plane A transforms the DataFusion `LogicalPlan` by wrapping every `LogicalPlan::TableScan` leaf in a mandatory `LogicalPlan::Filter` bound to the active session's claims (`:auth_uid`, `:auth_role`, and custom claims from `_ai_users.claims_json`). Wrapping at the `TableScan` leaf preserves `LEFT JOIN`, CTE, subquery, and `GROUP BY` semantics automatically.
* **Write Enforcement (`WITH CHECK`):** On `INSERT`, `UPDATE`, or `DELETE` via `/mutate/:table` (or MCP/API), Plane A evaluates `using_expr` (for existing target rows) and `check_expr` (for incoming payloads) before committing the transaction. Violations return a sanitized `ERR_RLS_DENIED` code with the policy description—never the target row's data.
* **Shared UI DBlets:** Because RLS scopes data at hydration time, 50 users in the same role share a single compiled UI DBlet at `<5ms` latency.
* **v0.1 Performance Constraint:** To preserve the `<5ms` fast-path latency gate, v0.1 RLS expressions are restricted to **direct column-to-session-claim predicates** (e.g., `owner_id = :auth_uid`, `dept_id IN (:auth_depts)`). Subqueries inside `using_expr` are disallowed in v0.1.
* **Admin Bypass:** Only authenticated `is_admin = true` sessions (such as `/_admin/browser`) bypass RLS, and every bypass is logged to `_ai_audit`.

---

### 6. Debug Mode & Production Error Sinks
Separates local developer diagnostics from live production telemetry so admins can catch deep DB errors without ever leaking schema internals or RLS predicates to end users.

* **Local Dev Mode (`--debug`):**
  * Renders a collapsible diagnostic drawer directly below the human-like error banner containing the raw engine error, failing `bound_sql`, rewritten RLS `LogicalPlan`, and relevant table DDL.
  * **Safety Guardrail:** `--debug` forces the HTTP listener to bind to `127.0.0.1` by default (requiring an explicit `--unsafe-remote-debug` override) so schema internals are never accidentally exposed on a public VPS.
* **Production Error Sinks (`--error-sink=log|email|webhook`):**
  * On live sites, the end user **only** sees the sanitized, RBAC/RLS-safe plain-English explanation plus a short **Trace ID** (e.g., `Ref: TSR-84F2`).
  * In the background, Plane A writes the full diagnostic bundle (Trace ID, user ID, failing query, constraint/RLS violation, schema context) into `_ai_audit` and optionally dispatches an async alert to the admin email configured in `_ai_settings` (`admin_alert_email`) or a configured webhook (`error_webhook_url`).

---

### 7. Deterministic Import & Export (Tables & Full DB)
Zero lock-in is non-negotiable for developer trust. All import and export operations run **100% deterministically in Plane A**, exposed via both the CLI (`tessera import` / `tessera export`) and the Admin DB Browser (`/_admin/browser`).

* **Table Import (`CSV`, `JSON`, `NDJSON`):**
  * Executes inside a single ACID transaction validated against the fixed schema, foreign keys, and `CHECK` constraints.
  * Supports **`--dry-run`**: validates every row without committing; if rows fail constraints, the semantic error explainer summarizes the exact failing row numbers and rules for the admin.
* **Table Export (`CSV`, `JSON`, `Parquet`):**
  * Admin exports stream full tables directly from Plane A.
  * Any future user-facing export runs through the **Plane A RLS `LogicalPlan` rewriter** so users can only export rows they are authorized to see.
* **Full DB Export / Backup:**
  1. **Hot `.tsr` Snapshot (`--snapshot`):** Uses a consistent read-transaction / WAL checkpoint to write a crash-safe binary copy without stopping the live server.
  2. **Portable `.sql` Dump (`--format=sql`):** Exports the fixed DDL schema and business data, with an optional `--include-system` flag to bundle `_ai_dblets`, `_ai_policies`, and `_ai_settings`.

---

### 8. The 6-Step Boot & Deployment Sequence (Progressive Disclosure)
1. **Install & Serve Single Binary:** User runs `tessera init acme.tsr` (optionally with `--pack=<domain>`) and `tessera serve acme.tsr`. One binary launches the storage engine, HTTP server, Admin Manager & DB Browser (`/_admin`), and Thin Frontend Shell (`/`).
2. **First-Boot Admin Claim (Zero Default Passwords):** On first run (zero users in `_ai_users`), Tessera locks the public frontend and prints a single-use cryptographic setup URL to stdout (`http://localhost:8080/_admin/setup?token=...`). **Hardcoded default admin credentials are strictly forbidden.**
3. **Bind Inference Engine:** Admin configures local Ollama endpoint or BYOK API key and runs a 1-second structured-output health check.
4. **Load or Draft Fixed Schema:** Admin either accepts a loaded `.tsrpack` schema, imports SQL DDL, or prompts Tessera to draft one. Admin inspects tables, foreign keys, and `CHECK` constraints, then clicks **Lock Schema** (incrementing `schema_version`).
5. **Configure Users, RBAC, RLS & Optional Settings:** Admin creates/reviews roles, `_ai_policies` (RLS rules), and users. Optionally configures **Branding & Theme Tokens** (`_ai_settings`), **Error Sinks** (`admin_alert_email` / webhook), opt-in **Skills**, or the **MCP Agent Bridge**.
6. **Activate Frontend & Go Live:** Admin enables the public route (optionally pinning starter UI DBlets per role). The application is live.

---

### 9. Opt-In Ecosystem: Starter Packs, Themes, Open Skills Registry & MCP Bridge
* **Industry Starter Packs (`.tsrpack`):** External declarative bundles (`schema.sql`, `roles.json`, `policies.json`, pre-compiled `dblets.json`, optional `demo_seed.sql`). Boots into a <5ms working app immediately even before an LLM is bound.
* **Optional Branding & Theme Tokens (`_ai_settings`):** Editable org particulars and Semantic Vanilla CSS custom properties (`--tsr-primary`, `--tsr-radius`, etc.) injected globally into the Thin Frontend Shell and reused by future multimodal skills (PDF invoices, emails). Supports an optional static `custom_css` upload for external designers who pre-compile their own stylesheets (including Tailwind) offline.
* **Modular Skills & Community Registry (OpenClaw-Style):** Zero-bloatware `.tsrskill` Wasm/declarative packages installed via `tessera skill install <name>` from a community Git-backed registry.
* **Opt-In MCP & External Agent Bridge (`--mcp` / `/_mcp`):** Standardized, RBAC/RLS-governed MCP server exposing `tessera_introspect_schema`, `tessera_query_readonly`, `tessera_mutate`, and `tessera_compile_dblet`. Thin vendor connectors (`tessera-grok`, `tessera-muse`, `tessera-claude`) live outside the core binary.

---

### 10. Admin DB Viewer / Browser, Thin Frontend Shell & Published Theme Contract
* **Admin DB Viewer / Browser (`/_admin/browser`):** 100% deterministic (Plane A only). Table & schema explorer, paginated data grid with inline CRUD, raw DataFusion SQL console, **Table & Full-DB Import/Export UI**, and `_ai_dblets` / `_ai_policies` / `_ai_audit` (Trace ID) inspector. Works even if the LLM is offline.
* **Thin Frontend Shell (<50KB):** Embedded static HTMX + **Semantic Vanilla CSS** (`PicoCSS`) shell containing only the Auth Gate, Shell Frame (pinned DBlets sidebar + `#tsr-stage`), Prompt Bar, and Hypermedia Connector. No Tailwind JIT/CDN runtime is bundled.

#### Official Tessera Theme Contract (v1)
To guarantee visual consistency across AI-generated DBlets and let theme designers target predictable hooks via `_ai_settings.custom_css`, Tessera publishes a small, versioned CSS contract enforced in Plane B's SLM compiler prompt:

| Layer | Published Selectors / Hooks | Purpose |
| :--- | :--- | :--- |
| **1. CSS Variables (Tokens)** | `--tsr-primary`, `--tsr-surface`, `--tsr-text`, `--tsr-border`, `--tsr-radius`, `--tsr-font` | Global design tokens injected dynamically from `_ai_settings`. |
| **2. Shell Anchors (IDs)** | `#tsr-shell`, `#tsr-sidebar`, `#tsr-nav`, `#tsr-prompt-bar`, `#tsr-stage` | Fixed structural anchors inside the 50KB thin frontend shell. |
| **3. Semantic HTML5 (Default)** | `table`, `form`, `input`, `select`, `button`, `article`, `dialog`, `details`, `summary` | Styled automatically by the base stylesheet; covers ~80% of all DBlet UI with zero classes. |
| **4. Frozen Component Classes** | `.tsr-grid`, `.tsr-card`, `.tsr-kpi`, `.tsr-badge`, `.tsr-alert`, `.tsr-alert-error`, `.tsr-empty`, `.tsr-actions` | Strict whitelist of component classes for patterns raw HTML lacks. **The SLM is forbidden from inventing new class names.** |
| **5. Data-Attribute States** | `data-status="paid\|overdue\|pending\|active\|inactive"`, `aria-busy="true"` | Enables pure-CSS state styling (e.g., `[data-status="overdue"]`) and HTMX loading indicators. |

---

## PART 4: NON-NEGOTIABLE ENGINEERING RULES & SECURITY GUARDRAILS

1. **Strict Template / Data Separation:** The LLM NEVER sees raw table rows when compiling a UI DBlet template—only RBAC-filtered DDL and the user prompt. Live data is injected by `MiniJinja` with HTML auto-escaping forced ON.
2. **Mandatory CSP Header:** Every HTML response MUST include `Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none';`.
3. **Read-Only AI Execution:** All AI-generated `bound_sql` (and MCP/API read queries) MUST execute on a strictly read-only handle and pass `EXPLAIN` validation before caching.
4. **Mandatory Plane A RLS Enforcement:** Never rely on the LLM to write `WHERE owner_id = ...`. Plane A MUST rewrite every `TableScan` with active `USING` policies and validate every mutation against `WITH CHECK` policies.
5. **RBAC/RLS-Safe Semantic Error Handling & Debug Isolation:** Plain-English constraint and `ERR_RLS_DENIED` explanations MUST NEVER leak row contents or existence from unauthorized tables/records. `--debug` MUST bind to `127.0.0.1` by default; production errors MUST route raw diagnostics only to `--error-sink` (`_ai_audit` / admin email / webhook) keyed by Trace ID.
6. **Fixed Schema Governance & Zero Default Passwords:** Only authenticated `ADMIN` users can run DDL, lock schemas, run full imports/exports, approve schema proposals, or access `/_admin/browser`. First-boot always uses a one-time cryptographic token.
7. **Fast-Path Latency Gate:** Zero LLM calls on cached DBlet reads (`GET /view/:slug`), valid mutations (`POST /mutate/:table`), or Admin DB Browser operations. Fast-path p99 latency must stay **<5ms**.
8. **Blast Radius Containment:** All Plane B workers, Wasm skills, Cron jobs, and MCP/API sessions enforce strict memory, CPU fuel/rate, and timeout caps.
9. **Per-Database Scoping & Isolation (`.tsr` Self-Containment):** When a single Tessera process hosts multiple `.tsr` databases, every database-bound capability—including `_ai_settings` (branding, theme tokens, inference config, sidebar menu groups), `_ai_users`, `_ai_roles`, `_ai_policies`, `_ai_dblets`, and Flight 2+ features (`_ai_plugins` such as Google Login / Cloudflare Turnstile / payment & email gateways, `_ai_crons`, `_ai_api_keys`, `_ai_db_users`, `_ai_network_rules`, and Public Forms/Reports)—MUST be stored inside and scoped strictly to its owning `.tsr` file, NEVER shared globally across sibling databases. Moving a `.tsr` file moves the entire self-contained application cleanly with zero cross-database leakage.
10. **Headless DB Mode, Secure-by-Default Network Exposure & Dual-Layer IP Whitelisting:** Direct database listeners (`--db-port`, `pgwire`) MUST bind strictly to `127.0.0.1` (or a local Unix domain socket) by default so remote traffic is unreachable unless explicitly opted in. Exposing `--db-bind` to a non-loopback address MUST require TLS (`--tls-cert`/`--tls-key`) and refuse to start without it unless an explicit `--unsafe-no-tls` override is passed. Dual-layer CIDR IP whitelisting (TCP-accept-layer firewall via `--db-allow-ips` / `_ai_network_rules` PLUS per-credential IP pinning) drops unauthorized connections before authentication packets are parsed, and every direct DB session (`_ai_db_users` via SCRAM-SHA-256 or optional mTLS) remains bound to a Plane A Role + RLS policy so external apps can NEVER bypass fixed schema or Row-Level Security.

---

## PART 5: PHASED ROADMAP & UPCOMING FEATURES PARKING LOT

| Phase | Target Milestone | Key Deliverables |
| :--- | :--- | :--- |
| **Flight 1 (v0.1)** | Proof-of-Thesis Binary | Pure-Rust single binary (`linux-musl` x86_64/arm64, `windows`, `macos`), `redb` + `DataFusion` core, fixed admin schema + RBAC + **Plane A RLS (`_ai_policies`)**, first-boot Admin Claim, 50KB HTMX + **Semantic Vanilla CSS (Theme Contract v1)** shell, cached UI DBlets (`<5ms`), Semantic Error Interceptor + **`--debug` & `--error-sink` (Trace IDs)**, deterministic Admin DB Browser (`/_admin/browser`), **Table & Full-DB Import/Export**, optional `.tsrpack` loader & `_ai_settings` (with optional static `custom_css` override), and Static-Fire Test Stand. |
| **Flight 2 (v1.0)** | Production Self-Hosted, Theme Studio, Headless DB Port, Plugins, Automation & External API | **CSS Theme Templates, Layouts, Branding & Dark Mode Studio (Per-DB `_ai_settings`):** Curated zero-CDN CSS Theme Templates (*Minimal Monochrome*, *Ocean Enterprise*, *Emerald Ledger*, *Midnight Obsidian Dark*, *Warm Editorial*, *Aurora Studio*), instant Light/Dark/Auto color mode (with user shell toggle), switchable App Layouts (*Sidebar App*, *Top Navigation Bar*, *Compact Ops Density*), branded login/header monograms & taglines, and universal clickable column sorting, live Supabase-style inline column filters (`= 90`, `NOT "john"`, `> 100`, `EMPTY`), and pagination across all DB Browser and prompt-compiled tables—re-theming every DBlet, Admin page, and Public Form in `<1ms` with zero AI recompilation.<br>**Headless DB-Only Mode, Dedicated `--db-port` (`pgwire`) & Network Firewall (Plane A):** Passing `--headless` disables the HTTP UI and Plane B completely for pure database-daemon deployments. A dedicated `--db-port` (default `127.0.0.1:5433` or Unix socket) speaks the **PostgreSQL Wire Protocol (`pgwire`)** with **SCRAM-SHA-256** (plus optional `--db-mtls-ca` client certificates), letting any backend (Node `pg`, Python `psycopg`, Go, Rust `sqlx`, PHP `PDO`, Java) connect with standard Postgres drivers while still flowing through Plane A's fixed schema, RBAC, and RLS `TableScan` rewriter. Remote non-loopback exposure enforces **mandatory TLS** (`--tls-cert`/`--tls-key`) and **Dual-Layer CIDR IP Whitelisting** (TCP-accept-layer `--db-allow-ips` / `_ai_network_rules` + per-credential IP pinning).<br>**Authenticated External REST/JSON API Layer (Plane A):** Auto-generated `/api/v1/data/:table` CRUD, `/api/v1/dblets/:slug` JSON hydration (<5ms), `/api/v1/webhooks/:trigger_id` with **HMAC-SHA256** signature + 5-minute replay protection, and opt-in `/api/v1/ask` (`ai:prompt` scope). Secured via hashed, role/RLS-scoped **API Keys (`_ai_api_keys`)**, short-lived **Ed25519 JWTs** with rotating refresh tokens, and per-key token-bucket rate limiting.<br>**Instant Public Forms & Reports:** One-click `visibility = 'public'` publishing for prompted forms (anonymous `INSERT`-only Plane A route with zero `SELECT` access, rate-limited) and public read-only cached reports.<br>**Opt-In Web Plugins (`_ai_plugins`):** Modular Plane A hooks for OAuth/SSO (**Google, GitHub, OIDC**), Bot Guards (**Cloudflare Turnstile, hCaptcha**), and Transport Gateways (**SMTP/Resend, Twilio/WhatsApp, Stripe**).<br>**Prompt-Driven Cron Engine (`_ai_crons`):** Admins prompt recurring schedules (*"Send payment reminders every Tuesday"*, *"Send appointment reminders 24h ahead"*); Plane B compiles once into deterministic `cron_expr` + `bound_sql` + notification skill executing with zero LLM tokens.<br>**Voice Prompt Input:** Hands-free mic button in `#tsr-prompt-bar` (Web Speech API + adaptive VAD `MediaRecorder` multimodal audio fallback + spoken send-word triggers), feeding directly into the RBAC/RLS-governed Intent Router.<br>**Admin Table Merge & Query-to-New-Table:** Prompt-assisted `CREATE TABLE AS SELECT` (CTAS) and multi-table merges inside Admin DDL / `/_admin/browser` with mandatory dry-run preview (inferred types, row counts, duplicate/null conflicts).<br>**Per-User Customized Views:** Personal `user_id` DBlet overrides with `schema_version` staleness tracking, per-user cache caps, and instant *"Switch to Default View"* toggle.<br>**Async Agents & Ecosystem:** Async WAL dispatcher + Wasmtime-sandboxed Agent Triggers & `.tsrskill` runtime, OpenClaw-style Community Skills Registry, opt-in MCP Server (`--mcp`) + thin Grok/Muse/Claude connectors, hybrid vector search (`USearch`), official Docker (`FROM scratch`) & `systemd` units. |
| **Flight 3 (v2.0+ Upcoming)** | **Multimodal, Routes, Cloud & Edge Scale** | **Multimodal Ingest (Media-to-Table):** Upload **Audio, Video, PDF, or Word (`.docx`)**; Plane B extracts structured records and validates atomically against Plane A's fixed schema (rejecting invalid data with plain-English explanations). If no matching table exists, Plane B emits an Admin-approved **Schema Proposal** (proposed DDL + preview rows) rather than silently altering the schema.<br>**Expanded Multimodal Query Output:** Deterministic Plane A renderers for **`CSV`, `JSON`, `Markdown`, `PDF`, and `Word (.docx)`** styled with `_ai_settings` org branding, plus generative Plane B renderers for **`Audio` (TTS briefings)** and **`Video` (narrated data walkthroughs)**—enabling hands-free **Voice-to-Voice** workflows.<br>**Internal Routes Engine:** Declarative URL-prefix routing (e.g., `/public/catalog/*`, `/partners/orders/*`, `/ops/*`) that scopes allowed dataset slices *above* RBAC/RLS so one `.tsr` file safely serves public storefronts, partner portals, and internal ERPs simultaneously.<br>**Tessera Cloud (Managed SaaS):** Supabase-style hosted platform running isolated scale-to-zero micro-VMs/containers per `.tsr` workspace, automated WAL streaming backups to S3/R2, custom domains, TLS, SSO, and pooled inference credits.<br>**Cloudflare Quick Spin-Up:** Turnkey **Cloudflare Containers** deployment template (zero-rewrite native binary + R2 WAL backup + Workers AI), plus an optional **Cloudflare Workers + SQLite Durable Objects** serverless edge runtime.<br>**Enterprise Attach Mode:** `PostgresProvider` / `OracleProvider` implementations of `StorageProvider`. |

---

## PART 6: THE "STATIC-FIRE" AUTOMATED TEST STAND

Every PR and agent loop iteration MUST pass all four gates on Linux CI:
1. **ACID & Crash Fuzzing:** Hammer concurrent writes, imports, and DBlet compilations, send `SIGKILL` randomly 1,000+ times, restart, and verify zero corrupted records.
2. **Fast-Path Latency Benchmark:** Assert p99 latency **<5ms** for cached UI DBlet hydration (with RLS active) and deterministic mutations under 100 concurrent connections.
3. **Adversarial Security Red-Team Suite:** Automated attacks testing stored prompt injection $\rightarrow$ XSS, SQLi via prompt bar, **RLS bypass attempts across JOINs/CTEs/aggregations and `WITH CHECK` forged `owner_id` inserts**, cross-role RBAC escalation, unauthorized `/_admin/browser` or `/_mcp` access, and verifying production error responses never leak raw SQL/schema details (only Trace ID + sanitized text).
4. **Schema Contract & Import/Export Verification:** Verify foreign keys, `CHECK` constraints, and `NOT NULL` rules cannot be bypassed by any generated form, MCP mutation, or CSV/JSON import, and verify round-trip `.sql` / `.tsr` snapshot integrity.

---

## PART 7: POST-v1.0 OPEN-SOURCE TRACTION & AI LAB PARTNERSHIP PLAYBOOK

* **Phase A — Launch for Developer Gravity:** Publish the 90-second unedited terminal-to-browser demo video on Hacker News (`Show HN`), `r/rust`, `r/LocalLLaMA`, and X alongside Static-Fire benchmarks and 3 turnkey `.tsrpack` demos.
* **Phase B — Seed the Ecosystem Moat:** Grow the community `.tsrpack` and `.tsrskill` registries and publish 3–5 real SMB/internal-ops production case studies.
* **Phase C — Approach Major AI Labs (xAI / Grok, Meta / Muse, OpenAI, Anthropic):** Pitch Tessera as **"The Governed Body for Frontier Agents."** Ship thin open-source MCP connectors (`tessera-grok`, `tessera-muse`), record a 60-second video of their flagship model turning a blank `.tsr` file into a 2ms live ERP, and engage their DevRel and Ecosystem leads directly on X/GitHub.

---

## PART 8: ANTIGRAVITY ORCHESTRATOR KICKOFF PROMPT (PARALLEL MULTI-AGENT EDITION)

> Copy and paste the entire block below into **Google Antigravity (Orchestrator Mode)** to lock the Phase 0 contracts and fan out 4 parallel specialized build agents.

```text
You are the Principal Systems Architect & Lead Orchestrator for **Tessera** (`tessera-db`) — *The Living Database. Flexible at the surface. Hard at the core.* — an AI-first embedded database written from scratch in pure Rust.

### MISSION OBJECTIVE
Build **Flight 1 (v0.1)** of Tessera: a single-binary, Linux-first cross-platform database engine (`.tsr` file format) that boots to a blank login page and compiles a fixed, admin-controlled relational schema into cached, interactive HTML/HTMX web applications ("UI DBlets") with PostgreSQL-style Row-Level Security (RLS), plain-English semantic error handling (with `--debug` and production `--error-sink`), deterministic Table/Full-DB Import & Export, and a built-in deterministic Admin DB Browser.

*(Note: External REST/JSON API, Public Forms, Web Plugins, Cron Engine, Voice Prompt, Table Merge/CTAS, Per-User Views, and Multimodal Ingest/Output are intentionally staged for Flight 2 / v1.0 and Flight 3 / v2.0+—do NOT build them in Flight 1.)*

### NON-NEGOTIABLE ARCHITECTURE & PLATFORM RULES
1. **Two-Plane Isolation:**
   - **Plane A (Deterministic & Sacred):** `redb` (behind `StorageProvider` trait) + `Apache DataFusion` + fixed schema enforcement + RBAC + **PostgreSQL-style RLS (`_ai_policies`)** + Admin DB Browser (`/_admin/browser`) + Deterministic Import/Export. ZERO AI imports or LLM calls allowed in Plane A.
   - **Plane B (Sandboxed & Async):** Pure-Rust HTTP structured-JSON inference client (Ollama / OpenAI-compatible), UI DBlet Compiler, Semantic Error Interceptor + Error Sink dispatcher, and clean opt-in boundaries for `skills/` and `mcp/`.
2. **Linux-First Cross-Platform Parity:**
   - Keep v0.1 **100% pure Rust** (no C/C++ FFI) so it cross-compiles cleanly to static `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, Windows, and macOS.
   - Use `std::path::PathBuf`, normalize slugs/paths to lowercase UTF-8, handle both `SIGTERM` and `Ctrl+C` via `tokio::signal`, and avoid Windows open-file rename/unlink traps (`os error 32`).
3. **Tessera Theme Contract v1 (Zero Build Step):**
   - Use **Semantic Vanilla CSS** (`PicoCSS` + CSS Custom Properties `--tsr-primary`, `--tsr-surface`, `--tsr-text`, `--tsr-border`, `--tsr-radius`, `--tsr-font` from `_ai_settings`). Do NOT bundle Tailwind CSS or any JS CSS-in-JS runtime.
   - Shell anchors MUST use fixed IDs: `#tsr-shell`, `#tsr-sidebar`, `#tsr-nav`, `#tsr-prompt-bar`, `#tsr-stage`.
   - The Plane B SLM compiler prompt MUST enforce the frozen component class whitelist: `.tsr-grid`, `.tsr-card`, `.tsr-kpi`, `.tsr-badge`, `.tsr-alert`, `.tsr-alert-error`, `.tsr-empty`, `.tsr-actions`, plus `data-status` attributes. Forbid the SLM from inventing arbitrary class names.
   - Support an optional static `custom_css` override in `_ai_settings`.
4. **Security Guardrails:**
   - **Zero Default Passwords:** First-boot prints a one-time cryptographic Admin claim token to stdout.
   - **Plane A RLS Enforcement:** Rewrite DataFusion `LogicalPlan::TableScan` leaves to inject `USING` predicates bound to `SessionClaims` (preserving `LEFT JOIN`, CTE, and aggregation semantics). Enforce `WITH CHECK` on all mutations. Never trust the LLM to enforce row-level security.
   - **Debug & Error Sink Isolation:** `--debug` MUST bind to `127.0.0.1` by default (unless `--unsafe-remote-debug` is passed) and shows a collapsible diagnostic drawer. Production (`--error-sink=log|email|webhook`) returns ONLY a sanitized explanation + Trace ID (`Ref: TSR-XXXX`) to users while logging/routing full diagnostics to `_ai_audit` and optional admin email/webhook.
   - **Strict Template/Data Separation:** Never send raw table rows to the LLM during DBlet compilation—only RBAC-filtered DDL + prompt. Render via `MiniJinja` with HTML auto-escaping forced ON.
   - **Strict CSP:** `Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none';` on every HTML response.
   - **Read-Only AI Queries:** All `bound_sql` must pass `EXPLAIN` and run on a read-only handle.
   - **Fast-Path Latency:** Cached DBlets (`GET /view/:slug`, with RLS active), valid mutations (`POST /mutate/:table`), and Admin DB Browser queries must execute in <5ms with zero LLM calls.

### EXECUTION PROTOCOL: TWO-PHASE PARALLEL FAN-OUT

#### PHASE 0 — SEQUENTIAL CONTRACT LOCK (ORCHESTRATOR ONLY)
Before spawning any parallel agents, YOU must initialize the Cargo workspace, `README.md`, and `src/contracts.rs` defining all shared types and Rust traits:
- `StorageProvider` (`get`, `put`, `delete`, `scan_prefix`, `begin_tx`, `commit_tx`, `introspect_schema`, `snapshot`)
- `InferenceProvider` (`compile_dblet`, `explain_error`, `health_check`)
- `RbacGuard` (`authenticate`, `slice_schema_for_role`, `authorize_mutation`, `get_rls_policies`)
- `RlsRewriter` (`rewrite_logical_plan`, `evaluate_with_check`)
- `ErrorSink` (`emit_diagnostic(trace_id, diagnostic_bundle)`)
- Shared domain structs (`Role`, `RlsPolicy`, `SessionClaims`, `User`, `Dblet`, `OrgSettings`, `AuditEvent`, `DiagnosticBundle`, `TesseraError` including `RlsDenied`)
- Verify `cargo check` passes cleanly. **Do not spawn Phase 1 agents until Phase 0 compiles.**

#### PHASE 1 — PARALLEL AGENT FAN-OUT (STRICT FILE-OWNERSHIP LOCKS)
Spawn **4 parallel specialized sub-agents** simultaneously. Each agent is strictly confined to its owned directories and implements against `src/contracts.rs`:

1. **Agent 1 — Plane A Core Agent (Storage, Schema, Query, RBAC, RLS & Import/Export)**
   - **Owns:** `src/storage/`, `src/schema/`, `src/query/`, `src/rbac/`, `src/settings/`, `src/io/`, `packs/`
   - **Tasks:** Implement `RedbProvider` (including hot `.tsr` snapshot), fixed schema DDL registry & constraint validator, `_ai_*` system tables (including `_ai_policies`), optional `.tsrpack` loader, `_ai_settings` store, DataFusion `LogicalPlan::TableScan` RLS rewriter (following `RLS_AST_REWRITER_DESIGN.md`), `WITH CHECK` mutation evaluator, ACID Table Import (`CSV`/`JSON`/`NDJSON` with `--dry-run`) & Export (`CSV`/`JSON`/`Parquet` + portable `.sql` dump), Argon2id auth, and first-boot one-time Admin claim token.
   - **Constraint:** Zero imports from `src/ai/`.

2. **Agent 2 — Plane B AI & Ecosystem Agent (DBlet Compiler, Errors, Sinks & Boundaries)**
   - **Owns:** `src/ai/`, `src/skills/`, `src/mcp/`
   - **Tasks:** Implement pure-Rust structured JSON `InferenceProvider` (Ollama/OpenAI-compatible), UI DBlet compiler with `EXPLAIN` validation + up to 2 self-correction retries (strictly enforcing **Tessera Theme Contract v1**: semantic HTML5 + frozen `.tsr-*` class whitelist + `data-status` attributes), RBAC/RLS-safe Semantic Error Interceptor (generating Trace IDs, handling `TesseraError::RlsDenied`, and dispatching async `ErrorSink` alerts to `_ai_audit` / email / webhook), and clean opt-in trait boundaries for `skills/` (Wasmtime) and `mcp/` (JSON-RPC/SSE).

3. **Agent 3 — Interface & Server Agent (Axum, Thin Shell & Admin DB Browser)**
   - **Owns:** `src/server/`, `src/assets/`, `src/main.rs`
   - **Tasks:** Implement CLI (`tessera init [--pack]`, `tessera serve [--debug] [--error-sink] [--mcp]`, `tessera import`, `tessera export`), `127.0.0.1` debug bind guardrail, `tokio::signal` graceful shutdown, Axum routes (`/_admin`, `/_admin/browser`, `/login`, `/prompt`, `/view/:slug`, `/mutate/:table`), strict CSP middleware, the <50KB embedded HTMX + **Semantic Vanilla CSS (Theme Contract v1)** Thin Frontend Shell (`#tsr-shell`, `#tsr-sidebar`, `#tsr-nav`, `#tsr-prompt-bar`, `#tsr-stage`, `--tsr-*` token injection, optional `custom_css` override, and `--debug` collapsible diagnostic drawer), Admin Manager (including `_ai_policies` and Error Sink settings), and the 100% deterministic Admin DB Browser (`/_admin/browser` with table explorer, paginated CRUD, raw SQL console, Import/Export UI, and DBlet/Audit Trace ID inspector).

4. **Agent 4 — Static-Fire Test-Stand & Security Red-Team Agent**
   - **Owns:** `tests/`
   - **Tasks:** Build `tests/acid_fuzz.rs` (`SIGKILL` crash recovery harness), `tests/latency_gate.rs` (<5ms p99 benchmark gate with RLS active), `tests/security_redteam.rs` (stored prompt injection -> XSS, SQLi, RLS bypass across `LEFT JOIN`/CTEs/aggregations, `WITH CHECK` forged `owner_id` attacks, verifying prod error responses never leak raw SQL/schema, `/_admin/browser` auth tests), `tests/import_export.rs` (dry-run constraint checks + round-trip `.sql`/snapshot integrity), and `tests/e2e_demo.rs` (verifying the full 90-second demo script).

#### PHASE 2 — ARCHITECTURE REVIEW & ZERO-EXCEPTION MERGE GATE
Once all 4 parallel agents complete their modules, spawn **Agent 5 — Architecture Reviewer Agent** operating strictly under **PART 9 (Review Agent Hard-Gate Checklist)**.
- Every milestone is **`BLOCKED` by default** and may ONLY transition to **`APPROVED`** when 100% of Gates 1–7 pass with verifiable automated command/test output (never self-attestation).
- Agent 5 MUST terminate every review cycle with the machine-readable YAML verdict block defined in Part 9 and route any failed gate back to its owning agent in a continuous loop until 100% green.

Begin **Phase 0 (Contract Lock)** immediately and report your milestone plan.
````

---

## PART 9: REVIEW AGENT HARD-GATE CHECKLIST (ZERO-EXCEPTION MERGE POLICY)

Every Review Agent operates under a **Zero-Exception Merge Policy**: a PR or milestone is `BLOCKED` by default and can only transition to `APPROVED` when **100% of the gates below pass with verifiable automated evidence** (test logs, benchmark outputs, or static-analysis checks—never agent self-attestation).

### Gate 1: Two-Plane Isolation & Architectural Discipline

* **1.1 Zero Plane B Leakage into Plane A:** Static import analysis confirms `storage/`, `schema/`, `query/`, `rbac/`, `settings/`, and `io/` have **zero** imports, dependencies, or synchronous calls to `ai/`, `skills/`, or `mcp/`.
* **1.2 File-Ownership Lock Compliance:** Parallel build agents only modified files inside their assigned lanes; `src/contracts.rs` cannot be altered without an explicit Orchestrator contract-revision pass.
* **1.3 Pure-Rust Core (v0.1):** Zero C/C++ FFI bindings (e.g., native `llama.cpp`) are linked into the default build.
* **1.4 Zero Scope Creep:** No Flight 2+ features (External REST API, Public Forms, Web Plugins, Cron Engine, Voice Prompt, Tailwind JIT/CDN, hardcoded industry packs) or bloatware dependencies have been introduced into the Flight 1 binary.

### Gate 2: ACID Durability & Data Integrity (The Crash Stand)

* **2.1 `SIGKILL` Crash-Fuzzing Survival:** Killing `tessera` mid-write (`SIGKILL`) at least **1,000 randomized times** results in zero corrupted database pages, zero partial transactions, zero orphaned `_ai_dblets`, and clean automatic WAL recovery on restart.
* **2.2 Rigid Schema Enforcement:** Every write path atomically enforces `FOREIGN KEY`, `NOT NULL`, `UNIQUE`, data-type, and `CHECK` constraints before commit. No AI output can alter schema structure outside an authenticated Admin DDL flow.
* **2.3 Deterministic Import/Export Integrity:** Table CSV/JSON imports run in a single ACID transaction with a working `--dry-run` mode reporting exact failing rows without mutating disk state. Hot `.tsr` binary snapshots produce byte-valid databases under concurrent write load.
* **2.4 Clean Shutdown:** Both Linux `SIGTERM` and Windows `Ctrl+C` flush the WAL cleanly and exit with code `0`.

### Gate 3: Security, RBAC & Row-Level Security (The Red-Team Stand)

* **3.1 Plane A RLS Completeness:** Every non-admin read query is rewritten at the `LogicalPlan::TableScan` level in Plane A. Red-team suite passes with **zero** cross-user/cross-tenant leaks across standard `SELECT`/`WHERE`, `INNER JOIN` & `LEFT JOIN`, CTEs (`WITH ...`), subqueries, and `GROUP BY`/`COUNT(*)` aggregations.
* **3.2 `WITH CHECK` Write Enforcement:** Submitting a forged `owner_id`, `org_id`, or unauthorized target row ID to `/mutate/:table` (`INSERT`, `UPDATE`, `DELETE`) is deterministically rejected by Plane A before storage commit.
* **3.3 Zero Live-Data Exposure to Compiler:** Automated payload inspection confirms Plane B's DBlet compiler receives **only** RBAC-filtered `CREATE TABLE` DDL and the user prompt—never live row values.
* **3.4 Read-Only AI Execution:** All AI-generated `SELECT` queries execute strictly on a read-only handle; injected `DROP`, `ALTER`, `INSERT`, `UPDATE`, or `ATTACH` statements fail hard at the storage layer.
* **3.5 XSS & Stored Prompt-Injection Immunity:** Storing `<script>` tags and adversarial prompt-injection strings in table rows and rendering them via UI DBlets produces strictly HTML-escaped output with zero script execution.
* **3.6 Strict CSP Header:** Every HTML response carries `Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none';`.
* **3.7 Zero Default Credentials:** No hardcoded default admin password exists anywhere in the codebase or starter packs. First boot requires the terminal-printed one-time setup token, and session cookies enforce `HttpOnly` and `SameSite`.

### Gate 4: Performance & Fast-Path Latency

* **4.1 `<5ms` Fast-Path Gate:** Automated load benchmarks confirm cached UI DBlet hydration (with RLS active) and deterministic lookups complete in **under 5ms (p99)** with **zero** LLM or external network calls.
* **4.2 Zero AI on Happy-Path Mutations:** Valid form submissions to `/mutate/:table` execute purely in Plane A with zero calls to Plane B.
* **4.3 Thin Shell Payload Budget:** The embedded frontend shell (HTML frame + HTMX + Semantic Vanilla CSS) stays strictly under **50KB** total and operates **100% offline** with zero required external CDN fetches.

### Gate 5: Semantic Errors, Debug Mode & Admin Independence

* **5.1 Zero-Leakage Production Errors:** In default (non-debug) mode, constraint and RLS failures return only a sanitized plain-English explanation plus a `Trace ID` (`Ref: TSR-xxxx`). Raw SQL errors, table DDL, and unauthorized row data never appear in the HTTP response.
* **5.2 Debug Mode Localhost Lock:** Running with `--debug` refuses to bind to `0.0.0.0` or any non-loopback interface unless `--unsafe-remote-debug` is explicitly passed.
* **5.3 Error Sink Delivery:** Every failed write or query writes a complete diagnostic record (Trace ID, user ID, failing SQL/plan, raw error) to `_ai_audit` and dispatches asynchronously to `--error-sink` (`log`, `email`, or `webhook`) without blocking the user response.
* **5.4 Offline Admin DB Browser (`/_admin/browser`):** All Admin DB Browser functional tests (schema view, paginated inline CRUD, raw SQL console, CSV/JSON export, `_ai_dblets` and `_ai_audit` inspection) pass with **Plane B completely disabled/offline**.

### Gate 6: Tessera Theme Contract v1 & UI Determinism

* **6.1 Strict HTML & Class Whitelist:** Automated HTML AST linting verifies Plane B's compiled templates emit valid semantic HTML5, use **only** the frozen `.tsr-*` class whitelist and `data-status` attributes, and contain zero invented utility classes or inline `<style>`/`<script>` tags.
* **6.2 Instant Global Re-Theming:** Updating `--tsr-*` CSS variables or `custom_css` in `_ai_settings` visually restyles all previously cached UI DBlets immediately on next page load without recompiling a single DBlet.
* **6.3 Blank-Slate Boot Verification:** Initializing a fresh `.tsr` file boots cleanly to the locked setup/login gate with zero broken asset links, console errors, or missing templates.

### Gate 7: Linux-First Cross-Platform Readiness

* **7.1 Static Linux `musl` Build & Test:** Full `cargo test` and Static-Fire suite pass on Linux, and release builds produce truly static `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` binaries (`ldd` reports "not a dynamic executable" / zero `glibc` links).
* **7.2 Multi-OS Parity:** CI passes cleanly on `windows-x86_64` and `macos-arm64` in addition to Linux.
* **7.3 Windows File-Locking Safety:** WAL checkpoints, hot backups, and DB exports execute cleanly on Windows with zero `os error 32` (sharing violation) failures.
* **7.4 Path & Case Hygiene:** All `.tsrpack` asset paths and DBlet slugs normalize to lowercase UTF-8 using `std::path::PathBuf` with zero hardcoded path-separator assumptions.

### Mandatory Review Agent Output Protocol

Agent 5 MUST terminate every review cycle with this exact machine-readable verdict block:

```yaml
verdict: BLOCKED | APPROVED
failed_gates: [] # e.g., [Gate 3.1 (LEFT JOIN RLS leak), Gate 4.1 (p99=8.2ms)]
blocking_evidence:
  - test: "" # e.g., tests/security_redteam.rs::test_left_join_leak
    output: "" # Exact failing assertion or metric
required_action: "" # e.g., "Route back to Agent 1 (Plane A); do not merge."
```