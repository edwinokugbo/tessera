# 4. Admin Governance: Schema, Templates, Roles & RLS

The **Admin Manager (`/_admin`)** is restricted strictly to accounts with `is_admin = true`. Every setting in `/_admin` is scoped to the active `.tsr` database (Rule 9).

### Tabbed Admin Workspace (`#tab-*` Deep Links)
`/_admin` organizes all administrative controls into 6 clean tabs (plus **Show All** to view everything on one page):
- **`#tab-setup` (Setup):** Databases, Inference Engine Binding (Plane B), and quick status overview.
- **`#tab-schema` (Schema & Data):** Fixed Schema Governance, ERP/HMS Templates, Migrations, and Virtual Views.
- **`#tab-access` (Access & Security):** Roles, RBAC, RLS Policies, DB Users (`pgwire`), Column Masking, and Secrets Vault.
- **`#tab-themes` (Themes & Portal):** Theme Studio presets, Light/Dark mode defaults, and Public Front Page / Portals.
- **`#tab-integrations` (Integrations):** Web Plugins, API Keys, Storage Buckets, Triggers, and Cron Jobs.
- **`#tab-ops` (Operations):** Health & Storage Diagnostics (`VACUUM` / Backups), Diagnostic Error Logs, and `_ai_audit`.

---

## Fixed Schema Governance (Section 2)

Unlike loose JSON/Markdown AI tools, Tessera enforces a **strict relational schema** in Plane A. End users can compile infinite views, but they can **never** alter tables or bypass constraints.

### Three Ways to Create Tables
1. **One-Click ERP & HMS Templates (Zero SQL):** Expand **Import Ready-Made ERP & HMS Table Templates** to import curated schemas (Finance, Accounting, Inventory, HR/Payroll, Hospital/Clinic HMS, Procurement, etc.) and optionally grant table access to a role in one click.
2. **Draft with AI (Reviewed Before Applying):** Describe the table(s) you want in plain English (e.g., *"Create a cash receipts table linked to invoices with payment method, amount > 0, and received date"*). Plane B drafts PostgreSQL-style `CREATE TABLE` DDL into the review box—it is **never auto-applied** until you inspect it and click **Apply DDL**.
3. **Direct DDL:** Paste standard `CREATE TABLE` statements (supports `TEXT`, `INTEGER`, `REAL`, `BOOLEAN`, `TIMESTAMP`, `PRIMARY KEY`, `NOT NULL`, `UNIQUE`, `DEFAULT`, `REFERENCES parent(id)`, and `CHECK (...)`). Backticks from MySQL exports are automatically normalized.

### Schema Locking
Once your production tables are finalized, click **Lock Schema**. While locked:
- No new `CREATE TABLE`, `ALTER TABLE`, `DROP TABLE`, `CREATE VIEW`, `DROP VIEW`, `CREATE INDEX`, `DROP INDEX`, `ADD COLUMN`, `CTAS` table creation, or schema migrations are allowed (`ERR_SCHEMA_VIOLATION` / `SCHEMA_LOCKED`).
- You can unlock temporarily whenever you plan a controlled migration (or pass `--unlock` explicitly to `tessera migrate` with an immutable `_ai_audit` record).

---

## Safe Schema Evolution (`ALTER TABLE`), RLS Virtual SQL Views & Versioned Migrations (`/_admin/migrations`)

Evolve production schemas safely inside a **single `redb` ACID `WriteTransaction`** with zero partial writes, dry-run diff previews, and an immutable checksum-verified migration ledger (`_ai_meta["migrations"]` per `.tsr` file, Rule 9).

### Supported `ALTER TABLE` & `DROP TABLE` Operations
- `ALTER TABLE <t> ADD COLUMN <col_def>` — Atomically backfills `DEFAULT` values onto all existing rows; rejects `NOT NULL` without `DEFAULT` on non-empty tables.
- `ALTER TABLE <t> DROP COLUMN <col> [CASCADE]` — Refuses dropping Primary Key, FK-referenced, `CHECK`-referenced, RLS-policy-referenced, or active View-referenced columns; strips dropped keys from stored rows and drops dependent B-Tree indexes atomically.
- `ALTER TABLE <t> RENAME COLUMN <old> TO <new>` — Atomically rewrites keys in all existing rows, updates FK references, and rebuilds affected secondary indexes.
- `ALTER TABLE <t> RENAME TO <new>` — Atomically moves rows and rebuilds indexes under `<new>` (refuses if referenced by FKs or active views).
- `ALTER TABLE <t> ALTER COLUMN <col> SET NOT NULL | DROP NOT NULL | SET DEFAULT <expr> | DROP DEFAULT` — `SET NOT NULL` verifies zero existing `NULL` rows before committing.
- `ALTER TABLE <t> ADD CONSTRAINT ...` — Validates every existing row against new `CHECK`, `UNIQUE` (backfilling a unique B-Tree index), or `FOREIGN KEY` constraints; rolls back the entire migration atomically if any row violates!
- `DROP TABLE [IF EXISTS] <t> [CASCADE]` — Always blocks `_ai_*` system tables (`403 Forbidden`); blocks if another table holds a `FOREIGN KEY` referencing `<t>` unless `CASCADE` is specified; drops table data and `_ai_idx__*` indexes atomically.

### RLS-Enforced Virtual SQL Views (`CREATE [OR REPLACE] VIEW`, `DROP VIEW`)
Create reusable virtual SQL views persisted in `_ai_meta["views"]` (and exported automatically in `tessera export --full --format sql`):

```sql
CREATE OR REPLACE VIEW v_high_value_invoices AS
SELECT id, vendor_id, owner_id, amount
FROM invoices
WHERE amount > 500;
```

- **PostgreSQL `security_invoker = true` Semantics:** Views are expanded directly into their underlying `LogicalPlan::TableScan` leaves inside Plane A's `QueryEngine` and `pgwire`. Every query on a view enforces BOTH base-table RBAC (`allowed_tables` for every underlying table) AND Plane A `TableScan` Row-Level Security (`USING` predicates). A view can **never** bypass base-table RLS or expose `_ai_*` system tables.
- **Catalog Introspection:** Authorized views appear automatically in `information_schema.views` and `pg_catalog.pg_class` (`relkind = 'v'`), strictly RBAC-sliced per caller.

### Dry-Run Diff Preview, Checksum Ledger & CLI (`tessera migrate`)
- **Admin UI (`/_admin/migrations`):** Draft SQL migrations, click **Preview Diff (Dry-Run)** (`POST /_admin/migrations/preview`) to inspect added/dropped/renamed tables, columns, views, indexes, and destructive warnings without touching disk, then click **Apply Migration (ACID)** (`POST /_admin/migrations/apply`).
- **Idempotency & Checksum Drift Protection:** Every applied migration is stored with its SHA-256 checksum in `_ai_meta["migrations"]`. Re-applying an identical migration name + checksum is a clean idempotent no-op; altering an already-applied migration's SQL is rejected with a checksum drift error.
- **CLI Workflow:**
```bash
# Preview a single migration file without modifying disk
tessera migrate app.tsr --file migrations/001_add_discount.sql --dry-run

# Apply an ordered directory of *.sql migrations idempotently
tessera migrate app.tsr --dir migrations/

# Inspect the applied migration ledger
tessera migrate app.tsr --status
```

---

## Persistent Secondary B-Tree Indexes & `EXPLAIN ANALYZE`

Every `.tsr` database maintains crash-safe, order-preserving **secondary B-Tree indexes** inside the same `redb` file (`_ai_idx__<table>__<index_name>`) with metadata stored in `_ai_meta["indexes"]` (strictly scoped per database per Rule 9).

### Automatic Indexes on `CREATE TABLE`
When you create a table, Plane A automatically registers internal secondary indexes for O(log N) constraint validation:
- **`UNIQUE` columns & composite `UNIQUE (col1, col2)` constraints:** Enforced in O(log N) with PostgreSQL `NULLS DISTINCT` semantics (multiple `NULL` values are permitted in a `UNIQUE` index).
- **`FOREIGN KEY` columns:** Automatically indexed so reverse foreign-key checks on parent `DELETE` execute in O(log N) instead of full-table scans.
- **`INTEGER PRIMARY KEY` columns:** Automatically indexed so auto-increment key generation resolves `MAX(id) + 1` in O(log N).

### Custom Indexes via DDL
In **Admin Manager (`/_admin`) -> Schema DDL** (when unlocked), you can create or drop single-column and composite indexes:

```sql
CREATE INDEX IF NOT EXISTS idx_invoices_status ON invoices (status);
CREATE UNIQUE INDEX idx_users_tenant_email ON users (tenant_id, email);
DROP INDEX IF EXISTS idx_invoices_status;
```

- **Atomic Backfill & Crash Safety:** Creating an index on a populated table backfills all existing rows inside a single ACID `redb` transaction (`CREATE UNIQUE INDEX` aborts cleanly with `ERR_UNIQUE_VIOLATION` if duplicates exist). Every subsequent `INSERT`, `UPDATE`, `DELETE`, bulk import, webhook, and public form submission updates all indexes inside the **exact same ACID write transaction** as the row mutation.
- **System Table Protection:** Creating or dropping indexes on reserved `_ai_*` tables is always rejected with `ERR_FORBIDDEN`.
- **Inspecting Indexes:** Open any table in **Admin DB Browser (`/_admin/browser/table/{name}`)** to inspect its **Active B-Tree Indexes** (name, columns, `UNIQUE`/`B-TREE`, `AUTO`/`USER`, and live entry count).

### Per-Table Incremental Arrow Cache
Mutating table `A` invalidates **only** table `A`'s in-memory Arrow `MemTable` and cached query results referencing `A`. Unaffected tables keep their Arrow batches and cached results warm with zero rebuild spikes.

### `EXPLAIN ANALYZE` in Admin SQL Console
Open **Admin SQL Console (`/_admin/browser/sql`)** and check **Explain Plan (EXPLAIN ANALYZE)** (or prefix any query with `EXPLAIN ANALYZE`) to inspect:
- **Optimized Logical Plan** (including Plane A RLS `Filter:` predicates for non-admin sessions)
- **Physical Execution Plan** (Apache DataFusion operators)
- **Active Index Usage Notes** (which B-Tree indexes match your `WHERE` filter predicates)
- **Actual Row Count & Execution Time** (in microseconds)

`QueryEngine::explain_analyze_readonly` strictly enforces RBAC table authorization and Plane A `TableScan` RLS before planning or executing—non-admins can never `EXPLAIN` unauthorized tables or `_ai_*` system tables.

---

## Managing Roles (`_ai_roles`, Section 3)

Roles define **which tables** a user may see and **what actions** they may take:

- `allowed_tables`: Exact table names (e.g., `invoices, vendors, cash_receipts`) or `*` for all user tables. Reserved `_ai_*` system tables are **never** accessible to non-admin roles.
- `can_write`: Allows `INSERT`, `UPDATE`, and `DELETE` via `/mutate/{table}` and REST API.
- `can_compile_dblets`: Allows compiling new views from the floating prompt box.
- `can_use_mcp`: Allows calling the opt-in `/_mcp` JSON-RPC bridge.

### Editing Existing Roles Inline
Click **Edit** next to any role in Section 3 to check or uncheck tables via checkboxes, toggle permissions, and click **Update Role**. Changes take effect immediately—Plane A validates table permissions before planning every query and slices the DDL sent to Plane B so unauthorized tables are completely invisible.

---

## Managing Users (`_ai_users`, Section 4)

Create team members with an email, password (Argon2id hashed, never displayed), `role_id`, optional `is_admin` flag, and optional **Claims JSON** used by Row-Level Security policies:

```json
{"department": "finance", "branch_id": "lagos-hq", "clearance": 3}
```

---

## Row-Level Security Policies (`_ai_policies`, Section 5)

Tessera enforces PostgreSQL-style RLS directly at the Apache DataFusion `LogicalPlan::TableScan` leaf level (including inside `LEFT JOIN`s, CTEs, subqueries, and aggregations). Even if two users share the same role and hit the exact same cached `<5ms` DBlet, each user only sees their authorized rows.

### Policy Expressions
- **`USING` expression:** Filters rows visible on `SELECT`, `UPDATE`, and `DELETE`.
- **`WITH CHECK` expression:** Validates incoming rows on `INSERT` and `UPDATE` (prevents a user from forging another user's `owner_id` or `tenant_id`).
- **Session Claim Variables:**
  - `:auth_uid` — Current user's `user_id`
  - `:auth_email` — Current user's email
  - `:auth_role` — Current user's `role_id`
  - `:auth_<key>` — Any custom key from the user's `claims_json` (e.g., `:auth_branch_id`, `:auth_tenant`)

### Common RLS Examples

| Use Case | Operation | `USING` / `WITH CHECK` Expression |
| :--- | :--- | :--- |
| Users only see their own records | `SELECT` | `owner_id = :auth_uid` |
| Users can only insert records under their own ID | `INSERT` | `owner_id = :auth_uid` |
| Branch isolation across offices | `SELECT` | `branch_id = :auth_branch_id` |
| Multi-tenant SaaS API key isolation | `SELECT` | `tenant_id = :auth_tenant` |
| Department + status filter | `SELECT` | `department = :auth_department AND status != 'archived'` |

---

## Column-Level Security & Dynamic Data Masking (`/_admin/security` & `/_admin/column-policies`)

Protect sensitive PII columns (`ssn`, `email`, `salary`, `tax_id`, `notes`) when a role needs access to a row *without* seeing raw sensitive values. Policies are persisted per `.tsr` database (`_ai_settings["column_policies"]`, Rule 9) and automatically bump `policy_epoch` so cached query results invalidate immediately.

### 6 Deterministic Masking Modes
| Mode | Output for Non-Admin Role | Behavior |
| :--- | :--- | :--- |
| `deny` | Hidden / Rejected | Omitted from Plane B DDL & `information_schema.columns`, stripped from `SELECT *` & SSE, and explicit SQL references (`SELECT ssn AS x`, subqueries, `WHERE ssn = ...`) return `403 Forbidden`. |
| `nullify` | `null` | Replaces value with SQL `NULL`. |
| `redact` | `"[REDACTED]"` | Replaces any non-null value with `"[REDACTED]"`. |
| `mask_last4` | `"****1234"` | Preserves only the last 4 characters. |
| `mask_email` | `"a***@domain.com"` | Preserves the first character and email domain. |
| `hash_sha256` | 16-char hex digest | Deterministic SHA-256 prefix for privacy-preserving joins/counts. |

- **Alias, Subquery, View & Oracle Bypass Immunity:** Masking is applied in Plane A at the source `TableScan`/`MemTable` boundary **before** Apache DataFusion evaluates aliases (`SELECT ssn AS x`), subqueries, CTEs, virtual SQL views, expressions, or `WHERE` filters—enforced uniformly across `QueryEngine`, `/api/v1/data/{table}`, `/api/v1/dblets/{slug}`, `pgwire` (`SELECT` & `RETURNING`), and Realtime SSE streams.

---

## Pure-Rust Encrypted Secrets Vault (`_ai_vault` & `/_admin/vault`)

Encrypt third-party secrets (webhook signing secrets, Email/Messaging/OAuth/Payment plugin keys, inference API keys) at rest inside each `.tsr` database using audited pure-Rust **`XChaCha20-Poly1305`** (192-bit OS random nonce + per-DB/per-secret AAD `"{db_filename}:{secret_name}"`, zero OpenSSL/C dependencies).

### Master Key Configuration (Fail-Closed)
Master keys **never** live inside the `.tsr` file and never fall back to a default key:
- Set environment variable **`TESSERA_VAULT_KEY`** (64-char hex, 32-byte base64, or passphrase), **or**
- Pass **`--vault-key-file <path>`** to `tessera serve`.
- If neither is configured, Vault remains **locked** and fails closed (`403 Forbidden`) on secret reads/writes.

### Transparent `vault://` Secret References
Store secrets once at **`/_admin/vault`** (or `/_admin/security`) and reference them as `vault://<secret_name>` in reactive trigger webhook secrets, web plugin credentials, and inference API keys:
- `_ai_vault` is strictly inaccessible to non-admin queries (`_ai_*` guard).
- `tessera export --full --format sql` **never** exports `_ai_vault` even with `--include-system`.
- Admin UI & JSON listings show only secret names, descriptions, and timestamps—decrypted values are **never** echoed back.
