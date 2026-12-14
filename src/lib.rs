//! Tessera (`tessera-db`) — The AI-first embedded database that compiles your schema
//! into a live web application.
//!
//! Strict Two-Plane Architecture:
//! - **Plane A (Deterministic & Sacred):** `storage`, `schema`, `query`, `rbac`, `settings`, `io`
//! - **Plane B (Sandboxed & Async):** `ai`, `skills`, `mcp`
//! - **Interface & Server:** `server`, `assets`

pub mod contracts;

// Plane A — Core Storage Plane (Zero AI imports allowed)
pub mod io;
pub mod query;
pub mod rbac;
pub mod schema;
pub mod settings;
pub mod storage;

// Plane B — Agentic Execution Plane
pub mod ai;
pub mod mcp;
pub mod skills;

// Interface & Embedded HTTP/HTMX Server
pub mod assets;
pub mod server;
pub mod service;
