(function () {
  "use strict";

  var d = document;
  var w = window;

  // Theme toggle
  var themeBtn = d.getElementById("theme-toggle");
  function applyTheme(mode) {
    d.documentElement.setAttribute("data-theme", mode);
    if (themeBtn) {
      themeBtn.textContent = mode === "light" ? "Dark Mode" : "Light Mode";
      themeBtn.setAttribute("aria-pressed", mode === "light" ? "false" : "true");
    }
    try {
      w.localStorage.setItem("tessera_site_theme", mode);
    } catch (_e) {}
  }

  try {
    var saved = w.localStorage.getItem("tessera_site_theme");
    if (saved === "light" || saved === "dark") {
      applyTheme(saved);
    } else {
      applyTheme("dark");
    }
  } catch (_e) {
    applyTheme("dark");
  }

  if (themeBtn) {
    themeBtn.addEventListener("click", function () {
      var cur = d.documentElement.getAttribute("data-theme") || "dark";
      applyTheme(cur === "dark" ? "light" : "dark");
    });
  }

  // Copy buttons
  d.addEventListener("click", function (ev) {
    var btn = ev.target && ev.target.closest ? ev.target.closest("[data-copy]") : null;
    if (!btn) return;
    var text = btn.getAttribute("data-copy") || "";
    var orig = btn.textContent;
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () {
        btn.textContent = "Copied!";
        w.setTimeout(function () {
          btn.textContent = orig;
        }, 1600);
      }).catch(function () {});
    }
  });

  // Generic tab groups
  var tabGroups = d.querySelectorAll("[data-tab-group]");
  tabGroups.forEach(function (group) {
    var buttons = group.querySelectorAll("[data-tab-target]");
    var panels = group.querySelectorAll("[data-tab-panel]");
    buttons.forEach(function (btn) {
      btn.addEventListener("click", function () {
        var target = btn.getAttribute("data-tab-target");
        buttons.forEach(function (b) {
          b.setAttribute("aria-selected", b === btn ? "true" : "false");
        });
        panels.forEach(function (p) {
          if (p.getAttribute("data-tab-panel") === target) {
            p.removeAttribute("hidden");
          } else {
            p.setAttribute("hidden", "");
          }
        });
      });
    });
  });

  // 10-Plate Keynote Gallery
  var slides = [
    {
      src: "assets/plates/01_hero_living_database.jpg",
      title: "01 · Tessera: The Living Database",
      desc: "One pure-Rust binary and one .tsr file. Flexible at the surface, hard at the core."
    },
    {
      src: "assets/plates/02_problem_markdown_vs_acid.jpg",
      title: "02 · Why AI Apps Need a Real ACID Core",
      desc: "Loose Markdown/JSON files fail under concurrent agents, foreign-key math, and row isolation. Tessera enforces serializable redb ACID guarantees."
    },
    {
      src: "assets/plates/03_two_plane_architecture.jpg",
      title: "03 · The Two-Plane Architecture",
      desc: "Plane A (Zero-AI deterministic Rust core) never imports Plane B (compile-once AI DBlet surface that only sees Schema DDL)."
    },
    {
      src: "assets/plates/04_natural_language_and_voice.jpg",
      title: "04 · Natural Language & Voice to Cached App",
      desc: "Prompt or speak a view or form once. Plane B compiles it into Theme Contract v1; every future visit hydrates in <5ms with 0 LLM tokens."
    },
    {
      src: "assets/plates/05_rls_and_column_masking.jpg",
      title: "05 · LogicalPlan RLS, Column Masking & Vault",
      desc: "AST-level Row-Level Security, 6-mode dynamic column masking, and XChaCha20-Poly1305 vault:// secrets across SQL, REST, pgwire, and SSE."
    },
    {
      src: "assets/plates/06_postgres_wire_and_rest.jpg",
      title: "06 · PostgreSQL & Supabase Parity Built In",
      desc: "Speak pgwire Extended Protocol (TLS + SCRAM-SHA-256) to psql/sqlx/psycopg, or hit the PostgREST-grade /api/v1 REST & atomic batch endpoints."
    },
    {
      src: "assets/plates/07_realtime_crons_triggers.jpg",
      title: "07 · Realtime SSE, Triggers & Zero-Token Crons",
      desc: "Post-commit SSE streams with Last-Event-ID replay, SSRF-hardened HMAC webhooks, and compile-once UTC cron jobs."
    },
    {
      src: "assets/plates/08_theme_studio_and_public_portal.jpg",
      title: "08 · Theme Studio, Personal Views & Public Portals",
      desc: "6 built-in themes, Light/Dark mode, per-user personalized workspaces, and branded anonymous INSERT-only public forms & reports."
    },
    {
      src: "assets/plates/09_storage_migrations_operations.jpg",
      title: "09 · Production-Grade Operations in One .tsr File",
      desc: "256 KB deduplicated Object Storage Buckets, dry-run Schema Migrations, security_invoker Virtual Views, online VACUUM, and SHA-256 hot backups."
    },
    {
      src: "assets/plates/10_single_binary_cta.jpg",
      title: "10 · One Binary. Zero Runtime Dependencies.",
      desc: "50 KB offline thin shell, strict Content-Security-Policy, and 145 passing static-fire verification tests."
    }
  ];

  var mainImg = d.getElementById("gallery-main-img");
  var titleEl = d.getElementById("gallery-title");
  var descEl = d.getElementById("gallery-desc");
  var counterEl = d.getElementById("gallery-counter");
  var thumbs = d.querySelectorAll("[data-slide-idx]");
  var prevBtn = d.getElementById("gallery-prev");
  var nextBtn = d.getElementById("gallery-next");
  var currentIdx = 0;

  function showSlide(idx) {
    currentIdx = (idx + slides.length) % slides.length;
    var s = slides[currentIdx];
    if (mainImg) {
      mainImg.src = s.src;
      mainImg.alt = s.title;
    }
    if (titleEl) titleEl.textContent = s.title;
    if (descEl) descEl.textContent = s.desc;
    if (counterEl) counterEl.textContent = (currentIdx + 1) + " / " + slides.length;
    thumbs.forEach(function (t, i) {
      t.setAttribute("aria-current", i === currentIdx ? "true" : "false");
    });
  }

  thumbs.forEach(function (t) {
    t.addEventListener("click", function () {
      var idx = parseInt(t.getAttribute("data-slide-idx"), 10);
      if (!isNaN(idx)) showSlide(idx);
    });
  });

  if (prevBtn) prevBtn.addEventListener("click", function () { showSlide(currentIdx - 1); });
  if (nextBtn) nextBtn.addEventListener("click", function () { showSlide(currentIdx + 1); });
})();
