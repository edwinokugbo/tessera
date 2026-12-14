# 8. Headless DB Mode, `pgwire` Port, Security & Production Deployment

Applications that want Tessera strictly as a deterministic relational database—without the HTMX web shell or AI Plane B—can connect over a dedicated **PostgreSQL Wire Protocol v3 (`pgwire`)** port with strict network isolation.

---

## 3-Tier Instance & Multi-DB Isolation Topology

Unlike traditional database servers where compromising one admin credential or server exposes every database on the host, Tessera lets you choose your exact **blast radius** at launch time using a simple folder convention—zero extra configuration files required:

| Tier | Mode | Launch Target | What Is Accessible | Best For |
| :--- | :--- | :--- | :--- | :--- |
| **Tier 1** | **Single-DB Isolation** | `tessera serve data/hms/hms.tsr` | Only `hms.tsr` (`hms`) | Strict tenant/app isolation, dedicated microservice ports, HIPAA/PCI boundaries |
| **Tier 2** | **Domain Group Isolation** | `tessera serve data/hms/` | All `.tsr` files inside `data/hms/` (e.g., `hms.tsr`, `account.tsr`) | One department or product suite (e.g., Hospital + Billing) isolated from ERP/HR |
| **Tier 3** | **Full Workspace** | `tessera serve data/` | All `.tsr` files in `data/` **and** 1-level subfolders (`data/hms/`, `data/erp/`, …) | Unified Admin / multi-DB platform where authorized roles switch DBs in one UI |

### Collision-Safe Slugs

When running in **Tier 3 (Full Workspace)** mode, Tessera automatically derives clean, collision-safe database slugs:
- If the file stem matches its parent subfolder (e.g. `data/hms/hms.tsr`), its slug is `hms`.
- Additional `.tsr` files in that subfolder are prefixed with the folder name (`data/hms/account.tsr` → `hms-account`).
- When launched in **Tier 2** (`tessera serve data/hms/`), `account.tsr` is simply slugged `account` since the scope is already `data/hms/`.

Hidden directories (`.git`, `.tessera`) and `*_backups` directories are automatically skipped during discovery.

### Running Multiple Isolated Services

You can run each tier as its own OS service on dedicated UI and `pgwire` ports using `tessera service install`:

```powershell
# Tier 1: Strictly isolated HMS instance on HTTP :8091 and pgwire :5434
tessera service install --name tessera-hms --db "C:\data\hms\hms.tsr" --port 8091 --db-port 5434 --start

# Tier 2: Isolated ERP group (erp.tsr + payroll.tsr) on HTTP :8092 and pgwire :5435
tessera service install --name tessera-erp --db "C:\data\erp" --port 8092 --db-port 5435 --start
```

### Connecting External Apps to Multiple Instances

When external applications (React, Next.js, Django, PHP, Java) integrate with Tessera, connection routing matches the tier you deployed:

- **Tier 2 / Tier 3 (Multi-DB on One Instance):** Keep a single host/port and select the database per request or connection:
  - Over HTTP/REST or Prompt API: pass `?db=<slug>` (or `X-Tessera-DB: <slug>`), e.g., `?db=hms` vs. `?db=hms-account`.
  - Over `pgwire`: pass `dbname=<slug>` in the Postgres connection string.
- **Tier 1 / Multi-Service (Multiple Isolated Instances):** Maintain a lightweight named connection map in your app config (for example `TESSERA_ENDPOINTS={"hms": {"http": "http://127.0.0.1:8091", "pg": "postgres://127.0.0.1:5434/hms"}, "erp": {...}}`). Each bounded context talks only to its own dedicated port and credential, preserving physical process and credential isolation.

---

## Optional `.tsr` Security Lock & `XChaCha20-Poly1305` Encryption-at-Rest

If a `.tsr` file is ever copied or stolen off a server, an **optional** DB-creation key prevents any other Tessera installation—or offline inspection of the `.tsr` file—from reading your data:

- **Create a Locked & Encrypted `.tsr` (CLI):**
  ```powershell
  tessera init data/hms/hms.tsr --db-key "your-strong-passphrase"
  ```
  By default, supplying `--db-key` (or `TESSERA_DB_KEY`) during `init` derives a 256-bit key via **Argon2id** with a random per-DB salt and encrypts all stored table records, metadata, and audit entries on disk using **`XChaCha20-Poly1305`** AEAD.
- **Create via Admin DB Browser:** When creating a new database in `/_admin/browser`, optionally fill in **Access Lock / Encryption Key (Optional)** (or leave it blank for an unlocked `.tsr`).
- **Unlock at Runtime (`serve`, `import`, `export`, `migrate`, `vacuum`, `backup`):**
  ```powershell
  # Via environment variable (recommended so secrets stay out of shell history)
  $env:TESSERA_DB_KEY = "your-strong-passphrase"
  tessera serve data/hms/hms.tsr --port 8091

  # Or via CLI flag
  tessera serve data/hms/hms.tsr --db-key "your-strong-passphrase" --port 8091
  ```
- **Access-Lock Only (`--lock-only`):** Pass `tessera init ... --db-key "..." --lock-only` if you only want Tessera's instance-level access gate without record encryption overhead.
- **Zero Impact When Unused:** Databases created without `--db-key` remain standard unlocked `.tsr` files with zero key-management or encryption overhead.

---

## Headless Mode & Dedicated `--db-port` (`pgwire`)

### Hybrid Mode (Web UI + Dedicated DB Port)
```bash
tessera serve app.tsr \
  --host 127.0.0.1 --port 8080 \
  --db-port 5433 --db-bind 127.0.0.1
```

### Pure Headless Mode (Zero UI, Zero Plane B)
Disables the HTTP server and skips initializing any LLM client completely—running as a pure Plane A ACID database daemon:
```bash
tessera serve app.tsr --headless --db-port 5433 --db-bind 127.0.0.1
```

### Connecting with Standard Postgres Clients & Drivers
Because `--db-port` speaks **PostgreSQL Wire Protocol v3 (Simple + Full Extended Query Protocol)**, existing CLI tools, ORMs, BI tools, and backend drivers (`psql`, `sqlx`, `psycopg3`, `node-postgres` / `pg`, JDBC, DBeaver, TablePlus, DataGrip) connect with zero custom SDK:

```bash
# psql CLI with TLS + SCRAM-SHA-256 DB user (or _ai_users email/password or API key)
psql "host=127.0.0.1 port=5433 user=app_writer dbname=app sslmode=require"

# Localhost loopback without TLS configured
psql "host=127.0.0.1 port=5433 user=finance@acme.com dbname=app sslmode=disable"
```

- **Multi-DB Routing:** Passing `dbname=clinic-ops` routes directly to `clinic-ops.tsr` inside the workspace directory!
- **Full Extended Query Protocol (`Parse`/`Bind`/`Describe`/`Execute`/`Close`/`Flush`/`Sync`):** Parameterized `$1..$N` prepared statements, `ParameterDescription ('t')`, `NoData ('n')`, `max_rows` cursor batching (`PortalSuspended 's'`), and per-connection memory caps (`128` prepared statements, `64` portals) so modern drivers (`sqlx`, `psycopg3`, `pg`, JDBC) work natively.
- **Real PostgreSQL Type OIDs:** `RowDescription` reports native PostgreSQL type OIDs instead of generic text-only columns:
  - `BOOL` (`16`), `BYTEA` (`17`), `INT8` (`20`), `TEXT` (`25`), `JSON` (`114`), `FLOAT8` (`701`), `TIMESTAMPTZ` (`1184`).
- **RLS-Enforced SQL DML & `RETURNING`:** Supports `INSERT [ON CONFLICT] [RETURNING]`, `UPDATE [WHERE] [RETURNING]`, and `DELETE [WHERE] [RETURNING]` over `pgwire`. Every write enforces Plane A Role `can_write`, `allowed_tables`, schema `FK`/`UNIQUE`/`CHECK`/`NOT NULL` constraints, `USING` + `WITH CHECK` RLS predicates, and atomically maintains persistent B-Tree secondary indexes.
- **Real ACID Transactions (`BEGIN` / `COMMIT` / `ROLLBACK`):** Session-scoped transactions buffer uncommitted mutations with read-your-own-writes isolation, write nothing to disk until `COMMIT`, discard all buffered changes cleanly on `ROLLBACK` or unexpected client disconnect, and report standard PostgreSQL transaction-aborted state (`SQLSTATE 25P02`, ReadyForQuery `'E'`) until `ROLLBACK`.
- **RBAC-Sliced `information_schema` & `pg_catalog`:** Full schema introspection for GUI clients and ORMs (`information_schema.tables`, `columns`, `table_constraints`, `key_column_usage`, `views`, and `pg_catalog.pg_tables`, `pg_class`, `pg_attribute`, `pg_namespace`, `pg_type`, `pg_indexes`, `pg_constraint`) plus `version()`, `current_database()`, `current_schema()`, `current_user`, and `SHOW` shims (`server_version`, `standard_conforming_strings`, `transaction_isolation`, `TimeZone`, `client_encoding`). System tables (`_ai_*`) and unauthorized user tables are **never exposed**.

---

## Dedicated DB Users & `SCRAM-SHA-256` Authentication (`/_admin/db-users`)

In addition to authenticating with `_ai_users` email/password or Bearer API keys, Admins can provision per-database PostgreSQL credentials at **`/_admin/db-users`** (stored inside the owning `.tsr` file per Rule 9):

- **RFC 5802 / RFC 7677 `SCRAM-SHA-256` SASL:** Advertised automatically via `AuthenticationSASL` (`10`) -> `SASLContinue` (`11`) -> `SASLFinal` (`12`) with server signature mutual verification (`v=`) and constant-time proof verification.
- **Zero Plaintext Passwords:** Passwords are never stored on disk—only per-user random salt, PBKDF2-HMAC-SHA256 iteration count (`4096`), `StoredKey`, and `ServerKey` are persisted alongside the assigned Role, JSON claims (used by RLS), and optional IP CIDR allowlist.
- **Strict SQLSTATE Codes:** Auth failures return `28P01` / `28000`; RBAC/RLS denials return `42501`; constraint violations return `23505` (`UNIQUE`), `23503` (`FOREIGN KEY`), `23514` (`CHECK`), `23502` (`NOT NULL`).

---

## Rule 10: Network Exposure, Real `rustls` TLS Upgrade & Dual-Layer CIDR Firewall

Tessera is **secure by default**:

1. **Local-Only Default:** Both `--host` and `--db-bind` default strictly to `127.0.0.1`. Remote connections are physically unreachable unless you opt in.
2. **Real Pure-Rust TLS Upgrade (`SSLRequest` -> `'S'`):** When `--tls-cert <cert.pem>` and `--tls-key <key.pem>` are supplied, Tessera replies `'S'` to PostgreSQL `SSLRequest` (`80877103`) and performs a real in-place `tokio-rustls` TLS 1.2/1.3 handshake (100% pure Rust with `ring`, zero OpenSSL/C dependencies so static `musl` / `FROM scratch` binaries keep working). Non-loopback plaintext startup attempts are rejected with SQLSTATE `28000` when TLS is configured.
3. **Mandatory TLS for Remote DB Exposure:** Binding `--db-bind` to a non-loopback interface (`0.0.0.0`, `::`, or a LAN/public IP) **refuses to start** unless you provide `--tls-cert <cert.pem>` and `--tls-key <key.pem>` (or pass `--unsafe-no-tls` explicitly when terminating TLS inside an encrypted WireGuard/VPC tunnel).
4. **Dual-Layer IP Whitelisting (IPv4 & IPv6 CIDRs):**
   - **Layer 1 (TCP Accept-Layer Firewall):** Pass `--db-allow-ips 127.0.0.1/32,10.0.0.0/8,203.0.113.42/32`. Unauthorized clients are dropped at the socket accept layer before any auth packets are parsed.
   - **Layer 2 (Per-Database & Per-User/Key Rules):** Configure per-DB CIDRs in **`/_admin#network-rules`** (`_ai_network_rules`), per-DB-user CIDRs in **`/_admin/db-users`**, and optionally pin individual API keys to a single static IP.

---

## Opt-In MCP JSON-RPC Bridge (`--mcp`)

Start Tessera with `--mcp` to expose `/_mcp` for AI coding agents and desktop assistants:
- Strictly requires an authenticated session whose Role has `can_use_mcp = true`.
- Exposes `tessera_get_schema`, `tessera_query`, `tessera_mutate`, and `tessera_compile_view`—every call obeys RBAC, RLS, and writes an `_ai_audit` record.

---

## Production Deployment

### Docker (`FROM scratch` Minimal Image)
Tessera ships with a multi-stage static `musl` [Dockerfile](../../Dockerfile):
```bash
docker build -t tessera:latest .
docker run -d --name tessera \
  -p 127.0.0.1:8080:8080 \
  -p 127.0.0.1:5433:5433 \
  -v tessera_data:/data \
  tessera:latest
```

### Linux `systemd` Service
A hardened service unit is provided in `deploy/tessera.service` (`NoNewPrivileges=yes`, `ProtectSystem=strict`, `SIGTERM` graceful WAL flush):
```bash
sudo cp target/release/tessera /usr/local/bin/tessera
sudo cp deploy/tessera.service /etc/systemd/system/tessera.service
sudo systemctl daemon-reload && sudo systemctl enable --now tessera
```

---

## Online `VACUUM`, Rotating Verified Backups & Health Probes (`/_admin/health`)

Tessera includes built-in production operations with zero external cron scripts:

### Liveness & Readiness Probes (Kubernetes / Docker / Load Balancers)
- **`GET /healthz`**: Unauthenticated liveness check returning `200 OK` (`{"status":"ok","version":"..."}`). Leaks zero paths, table names, or internal metrics.
- **`GET /readyz`**: Unauthenticated readiness check verifying a live `redb` read transaction (`200 OK` when ready, `503 Service Unavailable` otherwise).

### Admin Health Dashboard (`/_admin/health` & `?format=json`)
Displays live disk size, per-table row counts and approximate byte sizes, per-index B-Tree entry counts, blob storage usage, Arrow cache hit rate, DBlet hydration hits, active SSE / `pgwire` stream counts, and uptime.

### Online `VACUUM` Storage Compaction
Reclaim freed B-Tree pages after large deletes or blob cleanups without taking the database offline:
- **In-Browser:** Click **Run VACUUM Compaction Now** in `/_admin/health`.
- **CLI:** `tessera vacuum app.tsr`

### Rotating Hot `.tsr` Backups with SHA-256 Verification
- **In-Browser (`/_admin/health`):** Run an immediate backup or enable an automated **5-field UTC Cron backup schedule** (runs with 0 LLM tokens).
- **CLI:** `tessera backup app.tsr --out-dir ./backups --retain 7 --verify`
- **Integrity-Before-Rotation Guarantee:** Every backup writes a `.tsr` snapshot and `.sha256` manifest, verifies both the SHA-256 digest and `redb` readability, and **only then** prunes older snapshots beyond `retention_count`.

---

## Troubleshooting & FAQ

- **Error banner says `Ref: TSR-XXXXXX` — how do I see the cause?**
  - Locally: restart with `--debug` to reveal the collapsible diagnostic drawer.
  - Production: log in as Admin, open `/_admin/browser/audit` (or type `/audit TSR-XXXXXX` in the Admin command bar) to inspect the stored `DiagnosticBundle`.
- **Voice button says `Voice error: network` or stops immediately:**
  - Some Chromium webviews lack Google's browser speech key. Tessera automatically switches to `MediaRecorder` WAV capture -> `POST /voice/transcribe`. Make sure your configured Plane B model supports audio input (e.g., `gemini-2.5-flash`).
- **A user cannot see a table they should have access to:**
  - Open `/_admin -> Section 3 (Roles)`, click **Edit** on their role, check the table checkbox, and click **Update Role**. Also verify any `SELECT` RLS policy in Section 5 matches the user's `claims_json`.
- **Where is the User Guide loaded from?**
  - Directly from `docs/user-guide/*.md` on disk (or `TESSERA_DOCS_DIR`). You can customize or localize the Markdown files for your organization without recompiling Tessera!
