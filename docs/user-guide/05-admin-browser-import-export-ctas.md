# 5. Offline Admin DB Browser, Import/Export & Table Merge (CTAS)

The **Admin DB Browser (`/_admin/browser`)** gives database administrators a classic **Database -> Table -> Rows** interface powered 100% by Plane A. It operates with **zero AI calls** even when your inference server is offline.

---

## Multi-Database Management (`1 Database = 1 .tsr File`)

Tessera keeps every database as a portable, crash-isolated `.tsr` file inside your workspace directory:

1. At the top of `/_admin/browser`, the **Databases** bar lists every `.tsr` file in the directory along with its file size.
2. Click any database badge to inspect its tables, rows, SQL console, imports, and exports.
3. Click **`+ Create New Database (.tsr)`** to spin up a fresh isolated database—blank, initialized with the `acme-billing` starter pack, or pre-loaded with any ERP/HMS template.

---

## Browsing Tables, Inline Row CRUD & Safe `ADD COLUMN`

Click any user table (or `_ai_*` system table) to open its grid view:

- **Clickable Column Headers:** Sort ascending/descending (numeric-aware).
- **Conditional Multi-Field Filter Bar:** Build complex `AND` / `OR` filters across columns (`=`, `!=`, `>`, `>=`, `<`, `<=`, `contains`, `not_contains`, `starts_with`, `is_null`, `is_not_null`) or type quick expressions directly.
- **Pagination:** Switch between `25`, `50`, `100`, or `250` rows per page.
- **Inline Insert / Update / Delete:** Edit rows directly through Plane A's full ACID constraint validator.
- **Safe `ADD COLUMN`:** When the schema is unlocked, add a new nullable column (or non-null column with a `DEFAULT`) directly from the table view without dropping data.

---

## Raw SQL Console, DBlets, Policies & Audit Inspector

Use the Admin sidebar to jump straight to specialized Plane A views:
- **SQL Console (`/_admin/browser/sql`):** Run arbitrary read-only DataFusion SQL queries across the selected `.tsr` database (MySQL-style backticks are normalized automatically).
- **DBlets (`/_admin/browser/dblets`):** Inspect compiled SQL, hit counts, schema versions, and pin/unpin status for every view.
- **RLS Policies (`/_admin/browser/policies`):** Review active row-level security predicates.
- **Audit & Trace IDs (`/_admin/browser/audit`):** Filter `_ai_audit` by **Trace ID** (`TSR-XXXXXX`) to diagnose any user error banner or review cron/webhook/mutation history.

---

## ACID Data Import (`.sql`, CSV, JSON, NDJSON)

On `/_admin/browser#import`, you can upload a file (up to 16 MB in-browser) or paste data directly:

1. **Import from `.sql` File:** Supports `CREATE TABLE` and `INSERT INTO` statements from PostgreSQL, Tessera exports, and MySQL dumps (automatically stripping MySQL backticks and conditional comments).
2. **Import Table Rows (CSV / JSON / NDJSON):** Select the target table, upload a `.csv`, `.json`, or `.ndjson` file, and choose **Dry Run** to validate every single row against `NOT NULL`, `UNIQUE`, `CHECK`, and `FOREIGN KEY` constraints **before** committing.
3. **All-or-Nothing ACID Safety:** If row 499 of 500 fails a constraint, the entire transaction rolls back cleanly with zero partial corruption and reports the exact failing row number and reason.

### CLI Bulk Import
For very large files, use the CLI directly:
```bash
tessera import app.tsr --table invoices ./invoices.csv --dry-run
tessera import app.tsr --table invoices ./invoices.csv
```

---

## Zero Lock-In Export & Hot Snapshots

Export any single table or your entire database at any time—no proprietary lock-in:

- **In-Browser (`/_admin/browser`):** One-click **CSV**, **JSON**, and **Parquet** per table, plus **Export Portable SQL** (with or without `_ai_*` system tables).
- **CLI Hot Snapshot (Crash-Safe Backup):**
```bash
tessera export app.tsr --snapshot -o app-backup.tsr
tessera export app.tsr --full --format sql --include-system -o full-dump.sql
tessera export app.tsr --table invoices --format parquet -o invoices.parquet
```

---

## Merge Tables & Query-to-New-Table (`CTAS`)

Need to combine `leads_2025` and `leads_2026` into `all_leads`, or materialize a joined reporting table? Expand **Merge Tables / Query to New Table (`/_admin/browser#ctas`)**:

1. **Optional AI Draft:** Describe the merge in plain English (e.g., *"Merge leads_2025 and leads_2026 into all_leads deduplicated by email"*) and click **Draft CTAS SQL with AI**—or write your `SELECT` / `UNION` / `JOIN` query directly.
2. **Mandatory Dry-Run Preview:** Click **Preview Schema, Row Count & Conflicts**. Plane A executes the query read-only, infers column types (`INTEGER`, `REAL`, `BOOLEAN`, `TEXT`), generates the proposed `CREATE TABLE` DDL, checks for duplicate or `NULL` primary keys, and shows a 10-row sample **without modifying the database**.
3. **Atomic Commit:** Once conflicts are zero and the schema is unlocked, click **Commit New Table**. Tessera registers the new table and inserts all rows in a single ACID transaction, logging the event to `_ai_audit`.
