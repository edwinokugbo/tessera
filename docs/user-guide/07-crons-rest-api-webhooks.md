# 7. Prompt-Driven Cron Jobs, External REST API & HMAC Webhooks

Automate recurring workflows and connect external apps, mobile backends, or third-party webhooks directly to Plane A—without writing glue servers.

---

## Prompt-Driven Cron Jobs (`/_admin#crons`)

Tessera's cron engine follows the **Compile-Once, Zero-Token Run** pattern:

1. **Compile with AI (Optional):** Type a schedule in plain English, e.g.:
   > *"Every Tuesday at 9 AM UTC, email payment reminders to overdue invoices"*
   Plane B compiles this **once** into:
   - A standard **5-field UTC cron expression** (`0 9 * * 2` — `minute hour day-of-month month day-of-week`).
   - A Plane A `EXPLAIN`-verified read-only `bound_sql` query.
   - MiniJinja `subject_template` and `body_template` (e.g., `Reminder for {{ row.id }}: ${{ row.amount }} overdue`).
2. **Or Create Offline Manually:** Expand **+ Create Deterministic Cron Manually** to enter the 5-field cron expression and SQL directly without an LLM.
3. **Deterministic Zero-Token Execution:** A background Tokio scheduler ticks every 60 seconds and runs matching enabled jobs strictly in Plane A (**0 LLM tokens**), dispatching emails or messages via your database's configured plugins (or recording an `AuditSummary`) and logging every run to `_ai_audit`.
4. **Controls:** Click **Run Now** to test a job immediately, **Pause / Enable** to toggle it, or **Delete** to remove it.

### Quick 5-Field UTC Cron Cheatsheet
- `*/15 * * * *` — Every 15 minutes
- `0 9 * * 1-5` — Weekdays at 09:00 UTC
- `0 9 * * 2` — Every Tuesday at 09:00 UTC
- `30 8 1 * *` — 1st of every month at 08:30 UTC

---

## External REST / JSON API (`/api/v1/*`)

Connect external backends, scripts, Next.js/React frontends, or mobile apps using SHA-256 hashed Bearer API keys created in **`/_admin#api-webhooks`**:

### Creating an API Key
1. Enter a **Key Name** (e.g., `Mobile App Backend`) and **Bound Role ID** (e.g., `finance_manager`).
2. Choose **Scopes**:
   - `data:read` — `GET /api/v1/data/{table}` (PostgREST filters, projection, sort, exact count, cursor pagination) & `GET /api/v1/realtime/{table}`
   - `realtime:read` — Dedicated read-only scope for `GET /api/v1/realtime/{table}` and `GET /api/v1/realtime?tables=...` live SSE streams
   - `data:write` — `POST /api/v1/data/{table}` (single, bulk array, `ON CONFLICT` upsert), `PUT` / `PATCH /api/v1/data/{table}/{pk}`, filtered `PATCH` / `DELETE /api/v1/data/{table}?<filters>`, and atomic `POST /api/v1/batch`
   - `dblets:read` — `GET /api/v1/dblets/{slug}` (`<5ms` JSON hydration)
   - `ai:ask` — `POST /api/v1/ask` (opt-in natural-language JSON queries)
3. Optionally configure **Pinned IPs / CIDRs** (e.g., `10.0.0.5/32`), **Rate Limit (req/min)**, and **Static RLS Claims JSON** (e.g., `{"tenant": "acme"}`).
4. Click **Create API Key** and **copy the `tsr_live_...` token immediately**—Tessera displays it once and stores only its SHA-256 hash.

### PostgREST-Grade Query Operators (`GET /api/v1/data/{table}`)

Every column name and value is strictly validated and typed against the table's fixed `TableSchema` in Plane A—arbitrary SQL expressions are rejected with `400 Bad Request` and Row-Level Security (`USING`) is always enforced.

| Parameter / Header | Example | Meaning |
| :--- | :--- | :--- |
| `eq` / `neq` | `?status=eq.pending&region=neq.test` | Equal / not equal |
| `gt` / `gte` / `lt` / `lte` | `?amount=gte.100&amount=lte.500` | Range comparisons (repeatable per column) |
| `like` / `ilike` | `?note=ilike.*urgent*` | Case-sensitive / insensitive pattern (`*` -> `%`) |
| `in` | `?status=in.(pending,overdue)` | Set membership |
| `is` | `?note=is.null` / `?note=is.not_null` | Nullity (`is.true` / `is.false` on booleans) |
| `not.<op>` | `?status=not.eq.paid&id=not.in.(a,b)` | Negates any operator |
| `select` | `?select=id,status,amount` | Column projection |
| `order` (or legacy `sort` & `dir`) | `?order=status.asc,amount.desc` | Multi-column sorting |
| `Prefer: count=exact` (or `?count=exact`) | Header `Prefer: count=exact` | Returns post-RLS `X-Total-Count` & `Content-Range` headers + `exact_count` |
| `after_pk` & `limit` | `?order=id.asc&after_pk=inv-02&limit=50` | Keyset cursor pagination returning deterministic `next_cursor` |

### API Usage Examples

```bash
# Filter, project, multi-sort & fetch exact post-RLS total count
curl -i -H "Authorization: Bearer tsr_live_..." \
  -H "Prefer: count=exact" \
  "http://127.0.0.1:8080/api/v1/data/invoices?select=id,status,amount&amount=gte.100&status=in.(pending,overdue)&order=status.asc,amount.desc&limit=50"

# Keyset cursor pagination (pass returned next_cursor into after_pk)
curl -H "Authorization: Bearer tsr_live_..." \
  "http://127.0.0.1:8080/api/v1/data/invoices?order=id.asc&after_pk=inv-1002&limit=50"

# Insert a single row OR bulk JSON array (up to 1,000 rows / 4 MB, single ACID transaction)
curl -X POST -H "Authorization: Bearer tsr_live_..." \
  -H "Content-Type: application/json" \
  -d '[{"vendor_id":"v-1","owner_id":"u-1","amount":450.0},{"vendor_id":"v-1","owner_id":"u-1","amount":125.0}]' \
  "http://127.0.0.1:8080/api/v1/data/invoices"

# Upsert (ON CONFLICT) with merge-duplicates or ignore-duplicates (strictly RLS-enforced!)
curl -X POST -H "Authorization: Bearer tsr_live_..." \
  -H "Content-Type: application/json" \
  -H "Prefer: resolution=merge-duplicates" \
  -d '{"code":"INV-001","vendor_id":"v-1","owner_id":"u-1","amount":525.0,"status":"paid"}' \
  "http://127.0.0.1:8080/api/v1/data/invoices?on_conflict=code"

# Partial update by PK (PATCH or PUT) OR filtered PATCH / DELETE (anti-wipe guard requires filter or ?confirm_all=true)
curl -X PATCH -H "Authorization: Bearer tsr_live_..." \
  -H "Content-Type: application/json" \
  -d '{"status":"paid"}' \
  "http://127.0.0.1:8080/api/v1/data/invoices/inv-1001"

curl -X PATCH -H "Authorization: Bearer tsr_live_..." \
  -H "Content-Type: application/json" \
  -d '{"status":"archived"}' \
  "http://127.0.0.1:8080/api/v1/data/invoices?status=eq.paid&amount=lt.50"

curl -X DELETE -H "Authorization: Bearer tsr_live_..." \
  "http://127.0.0.1:8080/api/v1/data/invoices?status=eq.draft"

# Atomic multi-table transaction (POST /api/v1/batch — up to 1,000 ops / 4 MB, all-or-nothing ACID rollback!)
curl -X POST -H "Authorization: Bearer tsr_live_..." \
  -H "Content-Type: application/json" \
  -d '[
    {"op":"insert","table":"vendors","row":{"id":"v-new","name":"Horizon Ltd"}},
    {"op":"insert","table":"invoices","row":{"id":"inv-new","vendor_id":"v-new","owner_id":"u-1","amount":900.0}},
    {"op":"update","table":"invoices","primary_key":"inv-new","row":{"status":"paid"}}
  ]' \
  "http://127.0.0.1:8080/api/v1/batch"

# <5ms JSON hydration of any compiled DBlet (zero LLM calls, full RLS)
curl -H "Authorization: Bearer tsr_live_..." \
  "http://127.0.0.1:8080/api/v1/dblets/open-invoices"

# Opt-in natural-language query (requires ai:ask scope)
curl -X POST -H "Authorization: Bearer tsr_live_..." \
  -H "Content-Type: application/json" \
  -d '{"prompt":"Total overdue amount by vendor"}' \
  "http://127.0.0.1:8080/api/v1/ask"
```

---

## Inbound HMAC-SHA256 Webhooks (`/api/v1/webhooks/{trigger_id}`)

Receive verified push events from external services (Stripe, payment gateways, IoT sensors, CRM platforms) directly into a target table:

1. Create a webhook in **`/_admin#api-webhooks`** by naming it and choosing a **Target Table**. Copy the generated signing secret (`whsec_...`).
2. External callers POST a JSON object matching the table's schema with two required headers:
   - `X-Tessera-Timestamp`: Current Unix timestamp in seconds (must be within **±300 seconds / 5 minutes** to prevent replay attacks).
   - `X-Tessera-Signature`: `sha256=<hex(HMAC-SHA256(secret, "{timestamp}.{raw_body}"))>`
3. Tessera verifies the signature in constant time, validates the JSON row against Plane A's schema constraints, commits atomically, publishes a post-commit Realtime event, and logs the delivery to `_ai_audit`.

---

## Native Plane A Realtime Change Streams (SSE — `/api/v1/realtime/*`)

Turn any Tessera table into a live reactive stream (order boards, clinic waiting rooms, live dashboards, webhook consumers) over standard **Server-Sent Events (`text/event-stream`)**—with zero external Redis/Elixir brokers and strict Plane A security.

### Endpoints & Query Parameters
- **Single Table:** `GET /api/v1/realtime/{table}`
- **Multi-Table:** `GET /api/v1/realtime?tables=invoices,vendors`
- **Authentication:** Supply either `Authorization: Bearer <api_key>` (requires `realtime:read` or `data:read` scope; enforces CIDR & RPM) **or** a logged-in `tsr_session` browser cookie.
- **Event Filter:** `?events=INSERT,UPDATE,DELETE` (optional; defaults to all three).
- **Typed Column Filters:** Supply `?filter=status=eq.paid;amount=gte.500` or direct query params `?status=eq.paid&amount=gte.500` (`eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `in.(a,b)` — schema-validated before opening the stream).
- **Reconnect Replay:** Send standard HTTP header `Last-Event-ID: <seq>` (or `?last_event_id=<seq>` / `?since=<seq>`) to replay missed events from the per-DB bounded replay ring buffer (`512` events). If a slow consumer falls behind or the replay buffer was truncated, Tessera emits `event: resync_required` with `{"reason":"lagged"|"replay_truncated","latest_seq":...}` so clients can re-fetch cleanly.
- **Keepalive & Multi-DB Isolation:** Emits `: keep-alive` heartbeats every 15 seconds, caps concurrent subscribers per DB (`256` default -> `429 Too Many Requests`), and strictly isolates each `.tsr` database's event bus (`?db=<name>`, Rule 9).

### Security & Post-Commit Guarantees
1. **Strictly Post-Commit:** Events are broadcast **only after** `redb::WriteTransaction::commit()` succeeds across all mutation paths (REST API, `/api/v1/batch`, `/mutate`, `pgwire` DML/`COMMIT`, public forms, webhooks, and imports). Failed `CHECK`/`FK`/`UNIQUE`/`RLS` writes and rolled-back transactions emit **zero** events.
2. **Per-Subscriber RLS Visibility-Transition Safety:** Every event is evaluated against the subscriber's live RBAC `allowed_tables` and `PolicyOp::Select` RLS predicates on both `old_record` and `record`:
   - `INSERT`: delivered only if `record` passes `SELECT` RLS.
   - `DELETE`: delivered only if `old_record` passed `SELECT` RLS.
   - `UPDATE` crossing RLS boundaries (e.g., ownership transfer from Tenant A -> Tenant B): Tenant A receives a sanitized synthetic `DELETE` (`record: null`, zero Tenant B fields leaked); Tenant B receives a synthetic `INSERT` (`old_record: null`, zero Tenant A fields leaked).
3. **System Table Silence:** `_ai_*` system tables are never broadcast and return `403 Forbidden` before opening an SSE stream.

### Realtime Usage Examples

```bash
# Stream paid invoices >= $500 using curl with Last-Event-ID replay
curl -N -H "Authorization: Bearer tsr_live_..." \
  -H "Last-Event-ID: 42" \
  "http://127.0.0.1:8080/api/v1/realtime/invoices?status=eq.paid&amount=gte.500"
```

```javascript
// Browser EventSource using your logged-in tsr_session cookie
const es = new EventSource("/api/v1/realtime/invoices?events=INSERT,UPDATE,DELETE");
es.addEventListener("INSERT", (e) => console.log("Inserted:", JSON.parse(e.data)));
es.addEventListener("UPDATE", (e) => console.log("Updated:", JSON.parse(e.data)));
es.addEventListener("DELETE", (e) => console.log("Deleted:", JSON.parse(e.data)));
es.addEventListener("resync_required", () => refreshTableSnapshot());
```

---

## Deterministic Reactive Database Triggers (`/_admin/triggers` & `_ai_triggers`)

Automate event-driven workflows (`AFTER INSERT`, `AFTER UPDATE`, `AFTER DELETE`, `AFTER ANY`) with **zero LLM tokens per execution**—persisted strictly inside each database's `_ai_triggers` table (Rule 9).

### Capabilities & Actions
- **Safe Declarative `WHEN` Guards:** Filter trigger execution with PostgreSQL-style expressions evaluated deterministically in Plane A (e.g. `OLD.status != NEW.status AND NEW.amount > 1000`, `NEW.region IN ('us', 'eu')`, `OLD.note IS NULL AND NEW.note IS NOT NULL`). Subqueries and UDF calls are strictly rejected.
- **4 Built-In Deterministic Actions:**
  1. **`audit_diff`:** Computes an exact changed-column `{ "old": ..., "new": ... }` diff and writes an immutable `AuditEvent` (`AuditActionType::TriggerRun`) to `_ai_audit`.
  2. **`outbound_webhook`:** Dispatches a JSON `POST` signed with RFC 2104 `HMAC-SHA256` (`X-Tessera-Timestamp`, `X-Tessera-Trigger-Id`, `X-Tessera-Delivery-Id`, `X-Tessera-Event-Id`, `X-Tessera-Signature: sha256=<hex(HMAC-SHA256(secret, "{ts}.{body}"))>`), 10-second per-attempt timeout, up to 3 attempts with exponential backoff on `5xx`/network errors, and **zero retries on `4xx`**.
  3. **`email_gateway`:** Renders MiniJinja `subject_template` / `body_template` and dispatches via the database's configured Email Gateway plugin.
  4. **`messaging_gateway`:** Renders MiniJinja `body_template` and dispatches via the database's configured Messaging Gateway plugin.

### Hardened Security & Blast-Radius Guardrails
- **Strictly Post-Commit & Non-Blocking:** Triggers subscribe to `RealtimeHub` via a bounded `512`-slot queue and `8`-permit concurrency semaphore—rolled-back or failed mutations fire **zero** triggers, and slow webhook endpoints never stall `<5ms` ACID commits.
- **SSRF Defense (Default-Deny Private Targets):** Outbound webhooks require `http://` or `https://`, disable HTTP redirects, resolve DNS before connecting, and block loopback (`127.0.0.0/8`, `::1`), RFC 1918 private networks (`10/8`, `172.16/12`, `192.168/16`), link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`, `*.internal`), ULA (`fc00::/7`), and CGNAT (`100.64.0.0/10`) by default (explicit opt-in via `TESSERA_ALLOW_PRIVATE_WEBHOOKS=1` for trusted private networks).
- **System-Table & Recursion Guard:** Triggers cannot target reserved `_ai_*` tables (`403 Forbidden`), preventing infinite recursion on `_ai_audit` writes.
- **Admin UI Controls (`/_admin/triggers`):** Create, pause/enable (`POST /_admin/triggers/{id}/toggle`), dry-run test (`POST /_admin/triggers/{id}/test`), and delete (`POST /_admin/triggers/{id}/delete`) triggers while tracking per-trigger `run_count`, `failure_count`, and `last_status`.

---

## 7. Per-DB Object & File Storage Buckets (`_ai_buckets`)

Tessera embeds a **Supabase Storage-style Object & File Storage engine** directly inside every `.tsr` database (`_ai_buckets`, `_ai_objects`, `_ai_blob_chunks`, `_ai_blob_chunk_refs`)—keeping your relational tables and uploaded files (invoice PDFs, lab reports, avatars, attachments) 100% portable in a single file and atomically captured by hot `.tsr` snapshots!

### Architecture & Guarantees
- **Content-Addressed 256 KB Deduplicated Chunks:** Every uploaded object is split into `256 KB` chunks keyed by `SHA-256` with ACID reference counting inside `redb`. Identical chunks across objects or buckets are stored once, and orphaned chunks are automatically garbage-collected inside the same `WriteTransaction` when objects or buckets are deleted.
- **Strict Path Hygiene:** Object paths are normalized and validated to reject `..`, `.`, leading/trailing `/`, backslashes (`\`), drive colons (`:`), NUL/control bytes, empty segments, and segments `> 255` bytes (`400 Bad Request`).
- **Quota & MIME Security:** Per-bucket `max_file_bytes` (default `10 MB`) and `quota_bytes` (default `250 MB`) are checked *before* committing chunks (`413 Payload Too Large`). Optional `allowed_mime_types` (supporting exact matches like `application/pdf` and wildcards like `image/*`) are enforced against both declared `Content-Type` and leading magic-byte sniffing (`<html`, `<script`, `<svg`) so disguised HTML/SVG payloads cannot bypass allowlists (`415 Unsupported Media Type`).
- **Mandatory Anti-XSS Serving Headers:** Every object download response sets:
  - `X-Content-Type-Options: nosniff`
  - `Content-Security-Policy: default-src 'none'; sandbox`
  - `Content-Disposition: attachment; filename="<sanitized>"` for active/dangerous or non-passive types (`text/html`, `image/svg+xml`, JavaScript, XML, or sniffed HTML/SVG) so uploaded files can **never** execute scripts on Tessera's origin.
  - `ETag: "<sha256_hex>"` with conditional `If-None-Match` → `304 Not Modified`.

### Endpoints & Admin Management

| Endpoint | Auth | Purpose |
| :--- | :--- | :--- |
| `GET/POST /_admin/storage` & `/_admin/storage/buckets` | Admin | Manage per-DB buckets, quotas, MIME allowlists, roles, and chunk stats |
| `POST /_admin/storage/buckets/{name}/toggle` & `/delete` | Admin | Toggle public/private visibility or delete bucket + GC chunks |
| `POST /api/v1/storage/{bucket}/upload` (`?path=` / `X-Object-Path` / multipart) | Bearer (`storage:write` / `data:write`) or Session | Upload multipart or raw binary file into bucket |
| `POST /api/v1/storage/{bucket}/{*path}` | Bearer (`storage:write` / `data:write`) or Session | Direct-path raw binary or multipart upload |
| `GET /api/v1/storage/{bucket}` & `/list` (`?prefix=`) | Bearer (`storage:read` / `data:read`) or Session (or anon if public) | List readable objects (strictly filtered to owner, `read_roles`, public, or Admin) |
| `GET /api/v1/storage/{bucket}/object/{*path}` & `/{*path}` | Bearer / Session / Public / Signed (`?exp=&token=`) | Download object with `ETag` + Anti-XSS headers |
| `DELETE /api/v1/storage/{bucket}/object/{*path}` & `/{*path}` | Owner or Admin | Delete object and GC unreferenced 256 KB chunks |
| `POST /api/v1/storage/{bucket}/sign` & `/sign/{*path}` | Bearer (`storage:read` / `data:read`) or Session | Issue constant-time HMAC-SHA256 signed download URL (`expires_in: 1..=86400`, default `300s`) |
| `GET /storage/v1/signed/{bucket}/{*path}?exp=<ts>&sig=<hex>` | Stateless HMAC-SHA256 | Anonymous time-limited download (rejects expired/tampered tokens with `403`) |
| `GET /storage/v1/public/{bucket}/{*path}` | Anonymous (`is_public == true` only) | Public bucket asset download (private buckets always return `403`) |

### Quick Example (`curl`)

```bash
# 1. Create a private bucket (as Admin)
curl -X POST http://127.0.0.1:8080/_admin/storage/buckets \
  -H "Cookie: tsr_session=<admin>" -H "Content-Type: application/json" \
  -d '{"name":"invoices","is_public":false,"max_file_bytes":10485760,"quota_bytes":262144000,"allowed_mime_types":["application/pdf","image/*"]}'

# 2. Upload an invoice PDF with a Bearer API key
curl -X POST http://127.0.0.1:8080/api/v1/storage/invoices/2026/inv-1001.pdf \
  -H "Authorization: Bearer tsr_live_..." \
  -H "Content-Type: application/pdf" --data-binary @inv-1001.pdf

# 3. Issue a 5-minute signed download link and download anonymously
curl -X POST http://127.0.0.1:8080/api/v1/storage/invoices/sign/2026/inv-1001.pdf \
  -H "Authorization: Bearer tsr_live_..." -H "Content-Type: application/json" \
  -d '{"expires_in": 300}'
```
