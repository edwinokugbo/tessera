# 3. Tables, Live Filters, Forms & Semantic Errors

Every data table in Tessera—whether inside the **Admin DB Browser**, the **SQL Console**, **Admin tables**, **User Guide tables**, or an **AI-compiled prompt view**—automatically receives horizontal scroll wrapping, sticky column headers, interactive sorting, live Supabase-style column filtering, and pagination without writing any frontend code.

---

## Clickable Column Sorting

- Click any **column header** once to sort ascending (`▲`), click again to sort descending (`▼`).
- Sorting is **numeric-aware**: `$1,200`, `450.50`, and `90` sort numerically (`90 < 450.50 < 1200`), not alphabetically.
- In the Admin DB Browser (`/_admin/browser/table/{name}`), sorting runs server-side across the full table before pagination. In compiled views and SQL results, sorting runs instantaneously in the browser.

---

## Live Supabase-Style Column Filters

Click the **`⧨` (Filter)** icon next to any column header to open an inline filter box for that column. You can combine filters across multiple columns at once (`AND` logic in views, or `AND`/`OR` in the DB Browser):

| Expression | Meaning | Example |
| :--- | :--- | :--- |
| `= 90` | Exact match (numeric or text) | `= 90`, `= "paid"` |
| `!= "paid"` or `<> 0` | Not equal | `!= "overdue"` |
| `> 100`, `>= 50` | Greater than / greater or equal | `> 1000` |
| `< 20`, `<= 10` | Less than / less or equal | `<= 500` |
| `NOT "john"` or `!john` | Does **not** contain text | `NOT "test"` |
| `^INV-` | Starts with prefix | `^2026-` |
| `~ acme` or `acme` | Contains substring (case-insensitive) | `northwind` |
| `EMPTY` or `NULL` | Blank / `NULL` values only | `EMPTY` |
| `!EMPTY` or `NOT NULL` | Non-blank values only | `!EMPTY` |

Click **Clear** (or clear the input and press `Enter`) to remove a column filter.

---

## Pagination

- **Admin DB Browser:** Uses server-side pagination with a **Rows per page** switcher (`25`, `50`, `100`, `250`), page indicator (`Page 1 of N`), and **Previous / Next** links that preserve your active sort and filters.
- **Prompt Views & SQL Results:** Any rendered table with more than 15 rows (or active column filters) automatically gains a compact bottom pagination toolbar (`Showing 1–15 of N`, page-size selector `15 / 25 / 50 / 100 / All rows`, and `Prev / Next` controls), while short 0–2 row tables automatically expand slightly while a column filter popover is open so filter inputs are never clipped.

---

## Submitting Forms & Fast-Path ACID Writes

When you submit a form compiled by Tessera (`POST /mutate/{table}`):

1. **Zero AI on the Happy Path:** Plane A validates your session, RBAC `can_write` permission, Row-Level Security `WITH CHECK` policy, column types, `NOT NULL`, `UNIQUE`, `FOREIGN KEY`, and `CHECK` constraints, commits atomically inside `redb`, logs to `_ai_audit`, and returns immediately.
2. **Smart Form Controls:** Columns with `CHECK (col IN (...))` constraints render as dropdowns; dates render as date pickers; primary key UUIDs and `owner_id` attribution fields are handled automatically.

---

## Understanding Semantic Errors & Trace IDs

When a write violates a database rule—such as entering a negative amount, picking an invalid status, or trying to delete a vendor that still has open invoices—Tessera's **Semantic Error Interceptor** turns the low-level database error into a clear, actionable alert:

- **Plain-English Title & Explanation:** Explains what failed and how to fix it without exposing raw table internals.
- **Trace ID (`Ref: TSR-XXXXXX`):** Every error is stamped with a unique Trace ID recorded in `_ai_audit`. Give this code to your Administrator so they can look up the exact failure in `/_admin/browser/audit` or via `/audit TSR-XXXXXX`.
- **Debug Drawer (`--debug` only):** When running locally with `--debug`, a collapsible **Debug Diagnostics** drawer displays the raw error, failing SQL, rewritten RLS plan, and table DDL. In production (without `--debug`), this drawer is completely stripped and routed privately to `--error-sink=log,email,webhook`.
- **Anti-Oracle RLS Security:** Row-Level Security denials (`ERR_RLS_DENIED`) never invoke the LLM and never confirm whether a hidden row exists.
