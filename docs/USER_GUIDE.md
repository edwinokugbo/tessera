# Tessera User Guide

**Tessera — The Living Database. Flexible at the surface. Hard at the core.**

This User Guide is intentionally stored as standalone Markdown files under `docs/user-guide/`—completely decoupled from the compiled `tessera` Rust binary so your executable and `<50KB` thin frontend shell stay lean. When running Tessera, open **`/help`** in your browser (or click **User Guide** in the sidebar) to browse and search these chapters live in your database's active Theme Studio styling.

> **Custom Docs Path / Minimal Containers:** Tessera automatically looks for `docs/user-guide/` in the current working directory or beside the `tessera` executable. You can override the directory with `TESSERA_DOCS_DIR=/path/to/user-guide`, or omit the folder entirely in headless/minimal containers with zero impact on the engine.

---

## Chapters

1. **[Getting Started & Setup](user-guide/01-getting-started.md)** — Installing/running Tessera, first-boot root Admin claim, binding local LLMs (Ollama / llama.cpp) or cloud APIs (Google AI Studio / OpenAI), and hardware sizing.
2. **[Workspace, Prompts, Voice & Personal Views](user-guide/02-workspace-and-prompts.md)** — Using the floating prompt box, slash commands (`/view`, `/form`, `/ask`, `/find`), Prompt History (`Alt+H`), hands-free Voice Commands (`Alt+M` + spoken send words), pinning & sidebar menu groups, and Per-User Customized Views.
3. **[Tables, Live Filters, Forms & Semantic Errors](user-guide/03-tables-filters-and-data.md)** — Clickable column sorting, Supabase-style live column filters (`= 90`, `NOT "john"`, `EMPTY`), pagination, submitting forms, and reading plain-English Semantic Errors & Trace IDs (`Ref: TSR-XXXXXX`).
4. **[Admin Governance: Schema, Templates, Roles & RLS](user-guide/04-admin-schema-roles-rls.md)** — Admin Manager (`/_admin`), fixed relational schemas & schema locking, one-click ERP/HMS templates, AI schema drafting, editing Role table permissions, user accounts, and PostgreSQL-style Row-Level Security (`USING` & `WITH CHECK`).
5. **[Offline Admin DB Browser, Import/Export & Table Merge (CTAS)](user-guide/05-admin-browser-import-export-ctas.md)** — Multi-database `.tsr` workspace explorer, inline row editing & safe `ADD COLUMN`, SQL Console, importing `.sql` / CSV / JSON / NDJSON (`--dry-run`), zero-lock-in exports, and merging tables via Query-to-New-Table (`CTAS`).
6. **[Theme Studio, Public Forms/Reports & Per-DB Web Plugins](user-guide/06-themes-public-forms-and-plugins.md)** — 6 CSS templates, 3 app layouts, Dark Mode, branding, publishing anonymous `INSERT`-only Public Forms & `<5ms` Public Reports (`/public/{slug}`), and configuring per-DB Turnstile/hCaptcha, Google/GitHub/OIDC SSO, Email, Messaging, and Payment plugins.
7. **[Prompt-Driven Cron Jobs, External REST API & HMAC Webhooks](user-guide/07-crons-rest-api-webhooks.md)** — Zero-token scheduled crons (`_ai_crons`), Bearer API keys (`/api/v1/data/{table}`, `/api/v1/dblets/{slug}`, `/api/v1/ask`), scopes, CIDR pinning, and signed inbound webhooks (`/api/v1/webhooks/{trigger_id}`).
8. **[Headless DB Mode, `pgwire` Port, Security & Production Deployment](user-guide/08-headless-pgwire-and-deployment.md)** — Running `--headless`, connecting standard Postgres drivers (`psql`, `pg`, `psycopg`, `sqlx`) over `--db-port`, dual-layer CIDR firewalls, mandatory remote TLS (Rule 10), opt-in `--mcp`, Docker (`FROM scratch`), `systemd`, and troubleshooting.
