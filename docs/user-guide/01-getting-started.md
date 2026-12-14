# 1. Getting Started & First-Boot Setup

Tessera is a single-binary embedded database that turns your fixed relational schema into a live, role-aware web application—while keeping your core data 100% deterministic and ACID-safe.

## Understanding the Two Planes

Everything in Tessera obeys a strict architectural split:

- **Plane A (Hard Core — Zero AI):** Stores your `.tsr` database (`redb`), enforces `PRIMARY KEY`, `FOREIGN KEY`, `NOT NULL`, `UNIQUE`, and `CHECK` constraints, executes SQL in Apache DataFusion, applies PostgreSQL-style Row-Level Security (RLS), serves cached `<5ms` views, powers the Offline Admin DB Browser, and runs external REST/pgwire connections. **Plane A works 100% offline even when no AI model is configured.**
- **Plane B (Adaptive Surface — Sandboxed AI):** Compiles natural-language prompts into verified HTML + SQL views (**UI DBlets**), drafts DDL/CTAS/Cron proposals for Admin review, transcribes voice commands, and translates raw database constraint errors into plain English. **Plane B never sees your live database rows**—only the user's permitted table DDL.

---

## Starting Your First Database

### Option A: Blank Slate
```bash
tessera init acme.tsr
tessera serve acme.tsr --port 8080 --debug
```

### Option B: Turnkey Demo (`acme-billing` Starter Pack)
Includes `vendors` and `invoices` tables, a `finance_manager` role, RLS policies, sample rows, and pre-compiled `<5ms` views:
```bash
tessera init demo.tsr --pack=acme-billing --demo-seed
tessera serve demo.tsr --port 8080 --debug
```

> **Tip (`--debug` safety lock):** Passing `--debug` enables the collapsible diagnostic drawer on error banners so you can inspect raw SQL, rewritten RLS plans, and table DDL. For safety, `--debug` refuses to bind beyond `127.0.0.1` unless you explicitly pass `--unsafe-remote-debug`.

---

## Step 1: Claim the Root Admin Account

Tessera ships with **zero default passwords**. When a `.tsr` database has zero users, `/` displays a locked setup notice and your terminal prints a single-use cryptographic setup URL:

```text
FIRST-BOOT ADMIN SETUP (one-time cryptographic token):
  http://127.0.0.1:8080/_admin/setup?token=<64-hex-token>
```

1. Open that URL in your browser.
2. Enter your Admin email and a strong password (minimum 8 characters, hashed with Argon2id).
3. Click **Create Root Admin**. The setup token is immediately invalidated forever and you are redirected to **`/_admin`** (Admin Manager).

---

## Step 2: Connect an AI Model (Plane B)

Open **Admin Manager (`/_admin`) -> Section 1: Inference Engine Binding (Plane B)**. Tessera works with any OpenAI-compatible `/v1/chat/completions` endpoint:

| Setup | Provider | Base URL | Example Model | Notes |
| :--- | :--- | :--- | :--- | :--- |
| **Google AI Studio (Fastest Cloud)** | `gemini` | `https://generativelanguage.googleapis.com/v1beta/openai` | `gemini-2.5-flash` | Blazing fast; also supports native audio voice transcription |
| **OpenAI** | `openai` | `https://api.openai.com/v1` | `gpt-4o-mini` | Requires OpenAI API key |
| **Local Ollama** | `ollama` | `http://127.0.0.1:11434/v1` | `qwen2.5-coder:7b` | 100% private & free; leave API Key blank |
| **Local llama.cpp / llama-server** | `ollama` | `http://127.0.0.1:8081/v1` | `ggml-org/LFM2.5-24B-A2B-GGUF:Q4_K_M` | Match the exact model alias returned by `/v1/models` |

### Choosing a Local Model for Your Hardware
- **4 GB VRAM GPU + 16–32 GB RAM:** Use a compact GPU-resident model (e.g., `qwen2.5-coder:3b`, `LFM3-Omni-2B`, or a Q4 MoE model with 2B active parameters like `LFM2.5-24B-A2B:Q4_K_M`) and set Timeout to `60–120` seconds.
- **8–16 GB VRAM GPU:** `qwen2.5-coder:7b` or `14b` runs at sub-second speed.
- **Need instant speed without GPU tuning?** Use a cloud API key (e.g., Google AI Studio `gemini-2.5-flash`)—remember that cached views hydrate in `<5ms` with **0 LLM calls**, so AI tokens are only spent when compiling a brand-new view.

Click **Save Inference Config**, then click **Run Structured Health Check** to verify structured JSON responses work cleanly.
