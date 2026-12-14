# 6. Theme Studio, Public Forms/Reports & Per-DB Web Plugins

Turn any Tessera database from a plain workspace into a branded, public-facing portal—scoped strictly to that `.tsr` database so each project has its own identity and integrations.

---

## Theme Studio, Layouts & Dark Mode (`/_admin` -> Section 6)

Because every Tessera UI DBlet adheres to **Theme Contract v1** (`--tsr-*` CSS custom properties + semantic HTML), changing a theme restyles the login screen, every compiled DBlet, the User Guide, and every public form **instantly with zero AI recompilation**.

### 6 Built-In CSS Templates
1. **Minimal Mono** — Crisp editorial Swiss monochrome.
2. **Ocean Enterprise** — Executive slate-and-cobalt SaaS dashboard.
3. **Emerald Ledger** — Calm financial green & warm alabaster.
4. **Midnight Obsidian** — Deep obsidian dark-first operations console.
5. **Warm Editorial** — Cream parchment with terracotta accents.
6. **Aurora Studio** — Vibrant indigo-violet modern workspace.

### Layouts, Color Mode & Branding
- **App Layout:** Choose **Sidebar App** (`sidebar`), **Top Navigation Bar** (`topnav`), or **Compact Ops Density** (`compact`).
- **Default Color Mode:** Set `Light`, `Dark`, or `Auto (Follow OS)`. Every user also has an instant **Dark mode / Light mode** toggle button in the sidebar/header.
- **Branding:** Customize **Org / App Name** (automatically generates a crisp monogram badge), **Brand Tagline**, individual `--tsr-*` tokens, or add **Custom CSS Override**.

---

## Public Front Page Studio (`/` & `/public`)

Turn any `.tsr` database into a branded public website or service portal in **`/_admin#public-home-studio`**:

- **4 Zero-Code Layout Templates** (styled automatically by your active Theme Studio preset & Dark Mode):
  1. **SaaS / Business Landing (`saas-landing`)** — Top navbar, bold hero with primary & secondary CTAs, highlight cards, embedded forms/reports, and footer.
  2. **Service Portal & Intake Hub (`service-portal`)** — Directory-first portal showcasing all published `/public/{slug}` forms & reports as clickable cards.
  3. **Live Public Dashboard (`live-dashboard`)** — Compact header leading straight into embedded `<5ms` live public reports.
  4. **Minimal Editorial (`minimal-editorial`)** — Centered typography-first layout with a focused call-to-action.
- **Embed Live Forms & Reports Directly:** Check any published `/public/{slug}` form (anonymous `INSERT`-only, zero `SELECT`) or `<5ms` public report to render it directly on your front page.
- **Optional AI Enhancement (Compile-Once, `<5ms` Serve):** Prompt Plane B to tailor your front page layout; Tessera AST-validates the output against Theme Contract v1 (zero `<script>`, zero inline styles) and caches it so visitors never trigger runtime AI calls. Click **Reset to Structured Layout Template** anytime.
- **Safe Private-by-Default Switch (`Enable Public Front Page on /`):**
  - **OFF (default):** Unauthenticated `GET /` stays the blank **Sign in** screen; preview your front page anytime at `/public`.
  - **ON:** Unauthenticated `GET /` serves your Public Front Page (with a top-right **Sign in** button linking to `/login`); authenticated team members go straight to their workspace (`/` or `/app`).

---

## Instant Public Forms & Public Reports (`/_admin#public-plugins`)

Publish forms or live reports to the public internet at `/public/{slug}`—no user login required for visitors:

### Public Forms (Anonymous `INSERT`-Only)
- Select **Type: Public Form**, pick a **Public Slug** (e.g., `vendor-onboarding`), set a **Title**, and choose the **Target Table**.
- **Strict Security Guarantee:** Public Forms execute **ZERO `SELECT` queries** against the target table. Anonymous visitors can never see existing rows.
- **Abuse Controls:** Every public form is guarded by an automatic per-IP sliding-window rate limiter, optional **Max Submissions** cap (returns HTTP `410 Gone` once reached), optional **Expiration Date** (`YYYY-MM-DD`), custom **Success Message**, and optional **Bot Guard** verification.
- Every anonymous submission still runs through Plane A's `CHECK`, `NOT NULL`, `UNIQUE`, and `FOREIGN KEY` validators and logs to `_ai_audit`.

### Public Reports (`<5ms` Read-Only)
- Select **Type: Public Report**, pick a slug (e.g., `q4-status`), and bind any compiled read-only **DBlet**.
- Visitors open `/public/q4-status` and receive a branded, sortable, filterable report hydrated in `<5ms` with zero LLM calls.

Click **Unpublish** at any time to immediately revoke a public link.

---

## Per-DB Opt-In Web Plugins (`_ai_plugins`)

Configure external web infrastructure plugins under **`/_admin#public-plugins`**. All secrets are preserved when left blank on subsequent saves and stay strictly inside that `.tsr` file:

| Plugin | Providers Supported | Where It Activates |
| :--- | :--- | :--- |
| **Bot Guard** | Cloudflare Turnstile, hCaptcha | Auto-verifies tokens server-side on Public Forms and optionally on `/login`. |
| **OAuth / SSO Login** | Google, GitHub, Generic OIDC | Adds a **"Continue with Google / GitHub / OIDC"** button on `/login` (`/auth/oauth/start` & `/auth/oauth/callback`). Matches existing users by email or auto-provisions under an optional `default_role_id`. |
| **Email Gateway** | Resend, HTTP/SMTP Relay | Used by Prompt-Driven Cron Jobs to send scheduled email reminders and digests. |
| **Messaging Gateway** | Webhook, Twilio, WhatsApp, Telegram | Used by Prompt-Driven Cron Jobs to send SMS/chat alerts. |
| **Payment Gateway** | Stripe, Flutterwave | Stores per-DB public/secret/webhook keys for payment integrations. |
