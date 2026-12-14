# 2. Workspace, Prompts, Voice & Personal Views

Once you log in at `/login`, Tessera opens the **Thin Frontend Shell** (`/`): a clean sidebar of your role's pinned views on the left, your live workspace stage in the center, and a **floating prompt box** docked at the bottom.

---

## Using the Floating Prompt Box

You never need to know SQL or column names to work in Tessera. The pills beside the prompt box show the business areas your role is allowed to access (e.g., `Invoices`, `Vendors`, `Cash Receipts`), and Tessera automatically maps your plain-English request onto the real schema.

### Prompt Modes & Slash Commands
Select a mode from the dropdown **or** type a slash command directly (the slash command always wins):

| Command | Mode | What It Does |
| :--- | :--- | :--- |
| *(none)* | **Auto** | Automatically detects whether you want a dashboard, table, form, or quick answer. |
| `/view` | **Table / Dashboard** | Compiles a read-only table, KPI cards, or grouped report and caches it at `/view/{slug}`. |
| `/form` | **Data Entry Form** | Compiles a clean HTMX data-entry form (with dropdowns, date pickers, auto-hidden IDs) plus a recent-records list. |
| `/ask` | **Quick Question** | Answers a one-off analytical question cleanly without cluttering your saved views list. |
| `/find` | **Saved View** | **100% deterministic `<1ms` Plane A search** across your role's saved views—uses zero AI tokens. |

**Keyboard shortcuts:**
- `Enter` — Send prompt (`Shift+Enter` for a new line).
- `Ctrl+Enter` — Submit multi-line forms or SQL Console queries from any textarea.
- `Ctrl+K` — Jump straight to the prompt box from anywhere.
- `ArrowUp` / `ArrowDown` — Cycle through your recent prompts (stored locally in your browser).
- `Alt+H` (or click **History**) — Open the clickable **Recent Prompts** popover to recall or clear past prompts.
- **Light / Dark Mode Toggle:** Click **Dark mode** / **Light mode** in the sidebar/header to switch appearance immediately without reloading or recompiling views (saved locally in your browser).

### Admin Floating Command Dock
When logged in as an Admin on `/_admin` or `/_admin/browser`, the floating bar switches into an **Admin Command Dock** supporting:
- `/schema` — Draft `CREATE TABLE` DDL in plain English for review.
- `/template` — Search & inspect built-in ERP/HMS schema templates.
- `/sql` — Run read-only SQL queries instantly.
- `/search` — Search across tables, roles, policies, and DBlets.
- `/audit` — Look up any Trace ID (`TSR-XXXXXX`) in `_ai_audit`.
- `/view` — Compile a workspace view directly.

---

## Hands-Free Voice Commands (`Alt+M`)

Click the **Voice** button (or press `Alt+M`) in either the User or Admin floating prompt bar to dictate commands hands-free:

1. **Dual-Engine Capture:** Tessera tries your browser's native Web Speech API first. If your browser lacks a cloud speech key (common in local Chromium/webview builds), Tessera seamlessly falls back to local `MediaRecorder` -> 16 kHz mono WAV -> `POST /voice/transcribe` using your configured multimodal model (e.g., `gemini-2.5-flash`).
2. **Adaptive Silence Auto-Stop:** While recording via the audio fallback, Tessera measures room noise and automatically stops and transcribes ~1.8 seconds after you finish speaking.
3. **Spoken Send Triggers:** Say any trigger phrase at the end of your sentence to submit hands-free without clicking a button:
   - **Send triggers:** `"send"`, `"send it"`, `"over"`, `"run it"`, `"execute"`, `"submit"`, `"go ahead"` (the trigger phrase is automatically stripped from your prompt before sending!).
   - **Cancel trigger:** Say `"cancel"` or `"abort"` to discard the dictation.

---

## Pinning Views & Collapsible Sidebar Menu Groups

Every compiled view gets a fast-path URL (`/view/{slug}`) that hydrates in **under 5 milliseconds with zero AI calls**:

- **Pin to Sidebar & View Actions:** Use the **View Action Bar** at the top of any compiled view to **Pin to Sidebar** (optionally typing a **Sidebar Group** such as `Treasury` or `Operations`; otherwise grouped automatically by primary table), **Rename**, **Copy Link**, or **Dismiss**.
- **Unpin Anytime:** Click the **`×`** button directly beside any pinned item in the sidebar (or click **Unpin** in the view action bar).
- **Compact Navigation:** Sidebar groups render as collapsible `<details>` folders with item counts so large workspaces never become an endless scroll list.

---

## Per-User Customized Views

Two people on the same team can work off the exact same database with completely different interfaces:

- An operations clerk might prefer a dense, compact table.
- A finance manager might prefer a 3-card KPI summary with exception highlights.

### Customizing Your View
1. Open any saved view (`/view/{slug}`).
2. Click **Customize My View** in the view header.
3. Enter your layout preference (e.g., *"Turn this into KPI summary cards grouped by status with overdue highlighted"*).
4. Click **Save Personal View**.

### Built-In Safety Guardrails
- **Zero Security Tradeoff:** Personal views pass through the exact same Plane A RBAC and Row-Level Security rewriter—you can change presentation freely, never access unauthorized rows.
- **Instant Escape Hatch:** Whenever you are viewing a personal override, a **Personal View** badge appears alongside **Switch to Default View** (`?default=1`) and **Reset to Default**—making team onboarding and IT support effortless.
- **Schema Drift Protection:** Every personal view is stamped with the database's `schema_version`. If an Admin alters the schema later, Tessera detects the version mismatch and safely displays the updated shared default with a notice so broken layouts never crash your screen.
- **Cache Cap:** Admins control whether personal views are enabled and set the per-user LRU limit (default `15`) in **`/_admin#user-ui-policy`**.
