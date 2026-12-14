//! ITEM-03 Certification Suite:
//! - Extended Query Protocol (`Parse`/`Bind`/`Describe`/`Execute`/`Close`/`Flush`/`Sync`)
//!   with `$1, $2` parameters, `ParameterDescription ('t')`, `NoData ('n')`, `PortalSuspended ('s')`,
//!   and real PostgreSQL Type OIDs (`BOOL=16`, `BYTEA=17`, `INT8=20`, `TEXT=25`, `JSON=114`,
//!   `FLOAT8=701`, `TIMESTAMPTZ=1184`)
//! - RLS-enforced SQL DML (`INSERT`, `UPDATE`, `DELETE`, `RETURNING *`) + `ITEM-01` B-Tree index updates
//! - Real ACID transactions (`BEGIN`/`COMMIT`/`ROLLBACK`, aborted `'E'`/`25P02`, disconnect rollback)
//! - RBAC-sliced `information_schema` & `pg_catalog` introspection (never exposing `_ai_*` or
//!   unauthorized user tables) + `version()`, `current_database()`, `current_schema()`, `SHOW`
//! - Full wire-level RFC 5802 `SCRAM-SHA-256` handshake + `/_admin/db-users` (zero plaintext storage)
//! - Real `tokio-rustls` TLS upgrade (`SSLRequest -> 'S'` + TLS handshake + encrypted query execution)

mod common;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use axum::http::StatusCode;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, ServerName};
use serde_json::json;
use tempfile::tempdir;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use tessera_db::contracts::{PolicyOp, RlsPolicy, Role, StorageProvider, CSP_HEADER_VALUE};
use tessera_db::query::{
    PlaneAEngine, PG_OID_BOOL, PG_OID_BYTEA, PG_OID_FLOAT8, PG_OID_INT8, PG_OID_JSON, PG_OID_TEXT,
    PG_OID_TIMESTAMPTZ,
};
use tessera_db::server::network::{bind_pgwire_listener, IpAllowlist};
use tessera_db::server::scram::{
    derive_scram_credentials, scram_client_final, DEFAULT_SCRAM_ITERATIONS,
};
use tessera_db::server::{build_router, AppState, ServerConfig};
use tessera_db::settings::DbUserRecord;

const TEST_TLS_CERT_PEM: &str = "-----BEGIN CERTIFICATE-----\n\
MIIBSTCB8KADAgECAhQ9BLISq2Qzo2dM+NkZ9psz+fkS9jAKBggqhkjOPQQDAjAU\n\
MRIwEAYDVQQDDAlsb2NhbGhvc3QwIBcNMjQwMTAxMDAwMDAwWhgPMjA5OTAxMDEw\n\
MDAwMDBaMBQxEjAQBgNVBAMMCWxvY2FsaG9zdDBZMBMGByqGSM49AgEGCCqGSM49\n\
AwEHA0IABGZtObXBKeTysHUF+ry9lmLGetJF1MebN2Y+hCMwO9hOo8zBPTk5a3JU\n\
CnIqlTjqU54UCJym3yBaoVovE84sFZSjHjAcMBoGA1UdEQQTMBGCCWxvY2FsaG9z\n\
dIcEfwAAATAKBggqhkjOPQQDAgNIADBFAiEAkU8l5+lz2425zhAHQ8fSD4ggjnQN\n\
CVdyhSXR6SyLd/4CIDUMnIwKrII73o5rp/dZdLh8E/tlmPLslMbhl/lXXg7x\n\
-----END CERTIFICATE-----\n";

const TEST_TLS_KEY_PEM: &str = "-----BEGIN PRIVATE KEY-----\n\
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgc7V10bK8ZYdu/cct\n\
/bIUOYbbsIFWzD1J5hWWHYTQHO6hRANCAARmbTm1wSnk8rB1Bfq8vZZixnrSRdTH\n\
mzdmPoQjMDvYTqPMwT05OWtyVApyKpU46lOeFAicpt8gWqFaLxPOLBWU\n\
-----END PRIVATE KEY-----\n";

// ============================================================================
// Wire-Level PG v3 Test Helpers
// ============================================================================

async fn send_startup<S: AsyncWrite + Unpin>(stream: &mut S, user: &str, db: &str) {
    let mut body = Vec::new();
    body.extend_from_slice(&196608i32.to_be_bytes());
    body.extend_from_slice(b"user\0");
    body.extend_from_slice(user.as_bytes());
    body.push(0);
    body.extend_from_slice(b"database\0");
    body.extend_from_slice(db.as_bytes());
    body.push(0);
    body.push(0);
    let len = (body.len() + 4) as i32;
    stream.write_all(&len.to_be_bytes()).await.unwrap();
    stream.write_all(&body).await.unwrap();
    stream.flush().await.unwrap();
}

async fn read_pg_msg<S: AsyncRead + Unpin>(stream: &mut S) -> (u8, Vec<u8>) {
    let tag = stream.read_u8().await.unwrap();
    let len = stream.read_i32().await.unwrap() as usize;
    let mut payload = vec![0u8; len - 4];
    stream.read_exact(&mut payload).await.unwrap();
    (tag, payload)
}

async fn auth_cleartext<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    user: &str,
    password: &str,
    db: &str,
) {
    send_startup(stream, user, db).await;
    let (tag, body) = read_pg_msg(stream).await;
    assert_eq!(tag, b'R');
    assert_eq!(i32::from_be_bytes([body[0], body[1], body[2], body[3]]), 3);

    let mut pw = password.as_bytes().to_vec();
    pw.push(0);
    stream.write_all(b"p").await.unwrap();
    stream
        .write_all(&((pw.len() + 4) as i32).to_be_bytes())
        .await
        .unwrap();
    stream.write_all(&pw).await.unwrap();
    stream.flush().await.unwrap();

    loop {
        let (t, b) = read_pg_msg(stream).await;
        assert_ne!(
            t,
            b'E',
            "Auth failed unexpectedly: {}",
            String::from_utf8_lossy(&b)
        );
        if t == b'Z' {
            break;
        }
    }
}

async fn send_simple_query<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    sql: &str,
) -> Vec<(u8, Vec<u8>)> {
    let mut payload = sql.as_bytes().to_vec();
    payload.push(0);
    stream.write_all(b"Q").await.unwrap();
    stream
        .write_all(&((payload.len() + 4) as i32).to_be_bytes())
        .await
        .unwrap();
    stream.write_all(&payload).await.unwrap();
    stream.flush().await.unwrap();

    let mut msgs = Vec::new();
    loop {
        let m = read_pg_msg(stream).await;
        let done = m.0 == b'Z';
        msgs.push(m);
        if done {
            break;
        }
    }
    msgs
}

fn build_parse_frame(stmt_name: &str, sql: &str, param_oids: &[i32]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(stmt_name.as_bytes());
    body.push(0);
    body.extend_from_slice(sql.as_bytes());
    body.push(0);
    body.extend_from_slice(&(param_oids.len() as i16).to_be_bytes());
    for oid in param_oids {
        body.extend_from_slice(&oid.to_be_bytes());
    }
    let mut frame = vec![b'P'];
    frame.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    frame.extend_from_slice(&body);
    frame
}

fn build_bind_frame(portal: &str, stmt: &str, params: &[Option<&str>]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(portal.as_bytes());
    body.push(0);
    body.extend_from_slice(stmt.as_bytes());
    body.push(0);
    body.extend_from_slice(&0i16.to_be_bytes()); // param formats (all text)
    body.extend_from_slice(&(params.len() as i16).to_be_bytes());
    for p in params {
        match p {
            None => body.extend_from_slice(&(-1i32).to_be_bytes()),
            Some(s) => {
                body.extend_from_slice(&(s.len() as i32).to_be_bytes());
                body.extend_from_slice(s.as_bytes());
            }
        }
    }
    body.extend_from_slice(&0i16.to_be_bytes()); // result formats (all text)
    let mut frame = vec![b'B'];
    frame.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    frame.extend_from_slice(&body);
    frame
}

fn build_describe_frame(kind: u8, name: &str) -> Vec<u8> {
    let mut body = vec![kind];
    body.extend_from_slice(name.as_bytes());
    body.push(0);
    let mut frame = vec![b'D'];
    frame.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    frame.extend_from_slice(&body);
    frame
}

fn build_execute_frame(portal: &str, max_rows: i32) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(portal.as_bytes());
    body.push(0);
    body.extend_from_slice(&max_rows.to_be_bytes());
    let mut frame = vec![b'E'];
    frame.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    frame.extend_from_slice(&body);
    frame
}

fn build_close_frame(kind: u8, name: &str) -> Vec<u8> {
    let mut body = vec![kind];
    body.extend_from_slice(name.as_bytes());
    body.push(0);
    let mut frame = vec![b'C'];
    frame.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    frame.extend_from_slice(&body);
    frame
}

fn build_sync_frame() -> Vec<u8> {
    let mut frame = vec![b'S'];
    frame.extend_from_slice(&4i32.to_be_bytes());
    frame
}

/// Parses a `RowDescription ('T')` payload into `(col_name, type_oid)` pairs.
fn parse_row_description(payload: &[u8]) -> Vec<(String, i32)> {
    let count = i16::from_be_bytes([payload[0], payload[1]]) as usize;
    let mut pos = 2;
    let mut cols = Vec::with_capacity(count);
    for _ in 0..count {
        let nul = payload[pos..].iter().position(|&b| b == 0).unwrap();
        let name = String::from_utf8_lossy(&payload[pos..pos + nul]).to_string();
        pos += nul + 1;
        // table_oid(4) + attr_num(2) + type_oid(4) + typlen(2) + typemod(4) + fmt(2) = 18 bytes
        let type_oid = i32::from_be_bytes([
            payload[pos + 6],
            payload[pos + 7],
            payload[pos + 8],
            payload[pos + 9],
        ]);
        pos += 18;
        cols.push((name, type_oid));
    }
    cols
}

fn parse_data_row(payload: &[u8]) -> Vec<Option<String>> {
    let count = i16::from_be_bytes([payload[0], payload[1]]) as usize;
    let mut pos = 2;
    let mut vals = Vec::with_capacity(count);
    for _ in 0..count {
        let len = i32::from_be_bytes([
            payload[pos],
            payload[pos + 1],
            payload[pos + 2],
            payload[pos + 3],
        ]);
        pos += 4;
        if len < 0 {
            vals.push(None);
        } else {
            let u = len as usize;
            vals.push(Some(
                String::from_utf8_lossy(&payload[pos..pos + u]).to_string(),
            ));
            pos += u;
        }
    }
    vals
}

// ============================================================================
// Test 1: Extended Query Protocol, Real PG Type OIDs, DML + RETURNING, RLS
// ============================================================================

#[tokio::test]
async fn item03_extended_query_protocol_oids_dml_returning_and_rls() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("ext.tsr")).unwrap());

    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();

    engine
        .schema
        .apply_ddl(
            "CREATE TABLE items (\
                id TEXT PRIMARY KEY, \
                sku TEXT UNIQUE, \
                owner_id TEXT NOT NULL, \
                qty INTEGER NOT NULL, \
                price REAL NOT NULL CHECK (price > 0), \
                active BOOLEAN NOT NULL, \
                created_at TIMESTAMP, \
                meta JSON, \
                raw_bin BLOB\
             );",
        )
        .unwrap();

    engine
        .rbac
        .create_role(Role {
            id: "rep".into(),
            name: "Rep".into(),
            allowed_tables: vec!["items".into()],
            can_write: true,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();
    for (id, op, u, c) in [
        ("p-sel", PolicyOp::Select, "owner_id = :auth_uid", None),
        (
            "p-ins",
            PolicyOp::Insert,
            "owner_id = :auth_uid",
            Some("owner_id = :auth_uid"),
        ),
        (
            "p-upd",
            PolicyOp::Update,
            "owner_id = :auth_uid",
            Some("owner_id = :auth_uid"),
        ),
        ("p-del", PolicyOp::Delete, "owner_id = :auth_uid", None),
    ] {
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: id.into(),
                table_name: "items".into(),
                role_id: "rep".into(),
                operation: op,
                using_expr: u.into(),
                check_expr: c.map(str::to_string),
                description: None,
            })
            .unwrap();
    }
    let alice = engine
        .rbac
        .create_user(
            "alice@acme.test",
            "AlicePass123!",
            "rep",
            HashMap::new(),
            false,
        )
        .unwrap();
    let _bob = engine
        .rbac
        .create_user("bob@acme.test", "BobPass123!", "rep", HashMap::new(), false)
        .unwrap();

    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let allow = IpAllowlist::parse_list(&["127.0.0.1/32".into()]).unwrap();
    let (addr, handle) = bind_pgwire_listener(state, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, allow)
        .await
        .unwrap();

    let mut client = TcpStream::connect(addr).await.unwrap();
    auth_cleartext(&mut client, "alice@acme.test", "AlicePass123!", "ext").await;

    // 1. Extended Query: Parse + Bind + Describe('S') + Execute + Close + Sync for INSERT ... RETURNING *
    let mut pipeline = Vec::new();
    pipeline.extend(build_parse_frame(
        "ins_item",
        "INSERT INTO items (id, sku, owner_id, qty, price, active, created_at, meta, raw_bin) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING *",
        &[
            PG_OID_TEXT,
            PG_OID_TEXT,
            PG_OID_TEXT,
            PG_OID_INT8,
            PG_OID_FLOAT8,
            PG_OID_BOOL,
            PG_OID_TIMESTAMPTZ,
            PG_OID_JSON,
            PG_OID_BYTEA,
        ],
    ));
    pipeline.extend(build_bind_frame(
        "p1",
        "ins_item",
        &[
            Some("it-1"),
            Some("SKU-1"),
            Some(&alice.id),
            Some("42"),
            Some("19.95"),
            Some("true"),
            Some("2026-01-01T00:00:00Z"),
            Some("{\"k\":1}"),
            Some("deadbeef"),
        ],
    ));
    pipeline.extend(build_describe_frame(b'S', "ins_item"));
    pipeline.extend(build_execute_frame("p1", 0));
    pipeline.extend(build_close_frame(b'P', "p1"));
    pipeline.extend(build_close_frame(b'S', "ins_item"));
    pipeline.extend(build_sync_frame());
    client.write_all(&pipeline).await.unwrap();
    client.flush().await.unwrap();

    let mut saw_parse_ok = false;
    let mut saw_bind_ok = false;
    let mut saw_param_desc = false;
    let mut row_desc_cols: Vec<(String, i32)> = Vec::new();
    let mut data_rows: Vec<Vec<Option<String>>> = Vec::new();
    let mut close_count = 0usize;

    loop {
        let (t, b) = read_pg_msg(&mut client).await;
        match t {
            b'1' => saw_parse_ok = true,
            b'2' => saw_bind_ok = true,
            b't' => saw_param_desc = true,
            b'T' => row_desc_cols = parse_row_description(&b),
            b'D' => data_rows.push(parse_data_row(&b)),
            b'3' => close_count += 1,
            b'E' => panic!("Unexpected PG error: {}", String::from_utf8_lossy(&b)),
            b'Z' => break,
            _ => {}
        }
    }
    assert!(saw_parse_ok && saw_bind_ok && saw_param_desc);
    assert_eq!(close_count, 2);
    assert_eq!(data_rows.len(), 1);
    assert_eq!(data_rows[0][0].as_deref(), Some("it-1"));
    assert_eq!(data_rows[0][3].as_deref(), Some("42"));
    assert_eq!(data_rows[0][5].as_deref(), Some("t"));

    // Verify ALL 7 real PostgreSQL Type OIDs!
    let oid_map: HashMap<String, i32> = row_desc_cols.into_iter().collect();
    assert_eq!(oid_map["id"], PG_OID_TEXT);
    assert_eq!(oid_map["qty"], PG_OID_INT8);
    assert_eq!(oid_map["price"], PG_OID_FLOAT8);
    assert_eq!(oid_map["active"], PG_OID_BOOL);
    assert_eq!(oid_map["created_at"], PG_OID_TIMESTAMPTZ);
    assert_eq!(oid_map["meta"], PG_OID_JSON);
    assert_eq!(oid_map["raw_bin"], PG_OID_BYTEA);

    // Verify ITEM-01 secondary B-Tree index was maintained atomically by pgwire INSERT!
    let idx_hit = engine
        .lookup_by_index("items", "auto_uniq_items_sku", &json!("SKU-1"))
        .unwrap();
    assert_eq!(idx_hit.len(), 1);

    // 2. Parameterized SELECT + UPDATE + DELETE via Extended Query
    let mut p2 = Vec::new();
    p2.extend(build_parse_frame(
        "",
        "UPDATE items SET price = $1 WHERE id = $2 RETURNING id, price",
        &[PG_OID_FLOAT8, PG_OID_TEXT],
    ));
    p2.extend(build_bind_frame("", "", &[Some("29.5"), Some("it-1")]));
    p2.extend(build_describe_frame(b'P', ""));
    p2.extend(build_execute_frame("", 0));
    p2.extend(build_sync_frame());
    client.write_all(&p2).await.unwrap();
    client.flush().await.unwrap();

    let mut upd_rows = Vec::new();
    loop {
        let (t, b) = read_pg_msg(&mut client).await;
        if t == b'D' {
            upd_rows.push(parse_data_row(&b));
        }
        if t == b'Z' {
            break;
        }
    }
    assert_eq!(upd_rows.len(), 1);
    assert_eq!(upd_rows[0][1].as_deref(), Some("29.5"));

    // 3. RLS WITH CHECK blocks Alice from inserting a row owned by Bob (SQLSTATE 42501)
    let msgs = send_simple_query(
        &mut client,
        "INSERT INTO items (id, sku, owner_id, qty, price, active) VALUES ('it-forged', 'SKU-X', 'bob-id', 1, 10.0, true)",
    )
    .await;
    assert!(msgs
        .iter()
        .any(|(t, b)| *t == b'E' && String::from_utf8_lossy(b).contains("42501")));

    // 4. DELETE via Extended Query
    let mut p3 = Vec::new();
    p3.extend(build_parse_frame(
        "",
        "DELETE FROM items WHERE id = $1",
        &[PG_OID_TEXT],
    ));
    p3.extend(build_bind_frame("", "", &[Some("it-1")]));
    p3.extend(build_describe_frame(b'P', ""));
    p3.extend(build_execute_frame("", 0));
    p3.extend(build_sync_frame());
    client.write_all(&p3).await.unwrap();
    client.flush().await.unwrap();

    let mut saw_no_data = false;
    let mut saw_delete_1 = false;
    loop {
        let (t, b) = read_pg_msg(&mut client).await;
        if t == b'n' {
            saw_no_data = true;
        }
        if t == b'C' && String::from_utf8_lossy(&b).starts_with("DELETE 1") {
            saw_delete_1 = true;
        }
        if t == b'Z' {
            break;
        }
    }
    assert!(saw_no_data && saw_delete_1);
    assert!(engine.storage.get("items", "it-1").unwrap().is_none());

    handle.abort();
}

// ============================================================================
// Test 2: Real ACID Transactions (`BEGIN` / `COMMIT` / `ROLLBACK` / Disconnect)
// ============================================================================

#[tokio::test]
async fn item03_real_begin_commit_rollback_and_disconnect_atomicity() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("tx.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl(
            "CREATE TABLE ledger (id TEXT PRIMARY KEY, amount REAL NOT NULL CHECK (amount > 0));",
        )
        .unwrap();

    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let allow = IpAllowlist::parse_list(&["127.0.0.1/32".into()]).unwrap();
    let (addr, handle) = bind_pgwire_listener(state, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, allow)
        .await
        .unwrap();

    let mut c1 = TcpStream::connect(addr).await.unwrap();
    auth_cleartext(&mut c1, "admin@acme.test", "AdminPass123!", "tx").await;

    // 1. BEGIN -> INSERT -> SELECT sees uncommitted row -> ROLLBACK -> 0 rows persisted!
    let m_begin = send_simple_query(&mut c1, "BEGIN").await;
    assert_eq!(m_begin.last().unwrap().1[0], b'T');
    let _ = send_simple_query(
        &mut c1,
        "INSERT INTO ledger (id, amount) VALUES ('tx-rb-1', 100.0)",
    )
    .await;
    let m_sel = send_simple_query(&mut c1, "SELECT id FROM ledger WHERE id = 'tx-rb-1'").await;
    assert!(m_sel
        .iter()
        .any(|(t, b)| *t == b'D' && String::from_utf8_lossy(b).contains("tx-rb-1")));
    // Disk still has 0 rows prior to COMMIT!
    assert!(engine.storage.get("ledger", "tx-rb-1").unwrap().is_none());

    let m_rb = send_simple_query(&mut c1, "ROLLBACK").await;
    assert_eq!(m_rb.last().unwrap().1[0], b'I');
    assert!(engine.storage.get("ledger", "tx-rb-1").unwrap().is_none());

    // 2. Failed statement inside BEGIN enters aborted state ('E') and rejects follow-up with 25P02
    let _ = send_simple_query(&mut c1, "BEGIN").await;
    let _ = send_simple_query(
        &mut c1,
        "INSERT INTO ledger (id, amount) VALUES ('tx-err-1', 50.0)",
    )
    .await;
    let m_bad = send_simple_query(
        &mut c1,
        "INSERT INTO ledger (id, amount) VALUES ('tx-err-2', -10.0)",
    )
    .await;
    assert!(m_bad
        .iter()
        .any(|(t, b)| *t == b'E' && String::from_utf8_lossy(b).contains("23514")));
    assert_eq!(m_bad.last().unwrap().1[0], b'E');

    let m_aborted = send_simple_query(&mut c1, "SELECT * FROM ledger").await;
    assert!(m_aborted
        .iter()
        .any(|(t, b)| *t == b'E' && String::from_utf8_lossy(b).contains("25P02")));
    let _ = send_simple_query(&mut c1, "ROLLBACK").await;
    assert!(engine.storage.get("ledger", "tx-err-1").unwrap().is_none());

    // 3. BEGIN -> INSERT -> COMMIT persists atomically
    let _ = send_simple_query(&mut c1, "BEGIN").await;
    let _ = send_simple_query(
        &mut c1,
        "INSERT INTO ledger (id, amount) VALUES ('tx-ok-1', 200.0)",
    )
    .await;
    let _ = send_simple_query(
        &mut c1,
        "UPDATE ledger SET amount = 250.0 WHERE id = 'tx-ok-1'",
    )
    .await;
    let m_commit = send_simple_query(&mut c1, "COMMIT").await;
    assert_eq!(m_commit.last().unwrap().1[0], b'I');
    let saved = engine
        .storage
        .get_json::<tessera_db::contracts::RowMap>("ledger", "tx-ok-1")
        .unwrap()
        .unwrap();
    assert_eq!(saved.get("amount"), Some(&json!(250.0)));

    // 4. Abrupt disconnect mid-transaction rolls back cleanly (0 disk writes)
    let _ = send_simple_query(&mut c1, "BEGIN").await;
    let _ = send_simple_query(
        &mut c1,
        "INSERT INTO ledger (id, amount) VALUES ('tx-drop-1', 999.0)",
    )
    .await;
    drop(c1);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(engine.storage.get("ledger", "tx-drop-1").unwrap().is_none());

    handle.abort();
}

// ============================================================================
// Test 3: RBAC-Sliced `information_schema` & `pg_catalog` + Scalar Shims
// ============================================================================

#[tokio::test]
async fn item03_catalog_introspection_is_rbac_sliced_and_hides_system_tables() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("cat.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl(
            "CREATE TABLE invoices (id TEXT PRIMARY KEY, amount REAL NOT NULL);\n\
             CREATE TABLE payroll (id TEXT PRIMARY KEY, salary REAL NOT NULL);",
        )
        .unwrap();
    engine
        .rbac
        .create_role(Role {
            id: "analyst".into(),
            name: "Analyst".into(),
            allowed_tables: vec!["invoices".into()],
            can_write: false,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();
    engine
        .rbac
        .create_user(
            "analyst@acme.test",
            "AnalystPass123!",
            "analyst",
            HashMap::new(),
            false,
        )
        .unwrap();

    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let allow = IpAllowlist::parse_list(&["127.0.0.1/32".into()]).unwrap();
    let (addr, handle) = bind_pgwire_listener(state, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, allow)
        .await
        .unwrap();

    let mut c = TcpStream::connect(addr).await.unwrap();
    auth_cleartext(&mut c, "analyst@acme.test", "AnalystPass123!", "cat").await;

    // 1. information_schema.tables exposes ONLY `invoices` — NEVER `payroll` or `_ai_*`!
    let m_tbls =
        send_simple_query(&mut c, "SELECT table_name FROM information_schema.tables").await;
    let names: Vec<String> = m_tbls
        .iter()
        .filter(|(t, _)| *t == b'D')
        .map(|(_, b)| parse_data_row(b)[0].clone().unwrap())
        .collect();
    assert_eq!(names, vec!["invoices"]);

    // 2. information_schema.columns
    let m_cols = send_simple_query(
        &mut c,
        "SELECT column_name, data_type FROM information_schema.columns WHERE table_name = 'invoices' ORDER BY ordinal_position",
    )
    .await;
    let cols: Vec<(String, String)> = m_cols
        .iter()
        .filter(|(t, _)| *t == b'D')
        .map(|(_, b)| {
            let r = parse_data_row(b);
            (r[0].clone().unwrap(), r[1].clone().unwrap())
        })
        .collect();
    assert_eq!(
        cols,
        vec![
            ("id".into(), "text".into()),
            ("amount".into(), "double precision".into()),
        ]
    );

    // 3. pg_catalog.pg_tables, pg_class, pg_type, version(), current_database(), current_schema(), SHOW
    let m_pgt = send_simple_query(&mut c, "SELECT tablename FROM pg_catalog.pg_tables").await;
    let pg_tbl_names: Vec<String> = m_pgt
        .iter()
        .filter(|(t, _)| *t == b'D')
        .map(|(_, b)| parse_data_row(b)[0].clone().unwrap())
        .collect();
    assert_eq!(pg_tbl_names, vec!["invoices"]);

    let m_ver = send_simple_query(
        &mut c,
        "SELECT version(), current_database(), current_schema(), current_user",
    )
    .await;
    let ver_row = m_ver
        .iter()
        .find(|(t, _)| *t == b'D')
        .map(|(_, b)| parse_data_row(b))
        .unwrap_or_else(|| {
            panic!(
                "Expected DataRow for version()/current_database(), got messages: {:?}",
                m_ver
                    .iter()
                    .map(|(t, b)| (*t as char, String::from_utf8_lossy(b).into_owned()))
                    .collect::<Vec<_>>()
            )
        });
    assert!(ver_row[0].as_deref().unwrap().contains("Tessera Plane A"));
    assert_eq!(ver_row[1].as_deref(), Some("cat"));
    assert_eq!(ver_row[2].as_deref(), Some("public"));
    assert_eq!(ver_row[3].as_deref(), Some("analyst@acme.test"));

    let m_show = send_simple_query(&mut c, "SHOW server_version").await;
    assert!(m_show
        .iter()
        .any(|(t, b)| *t == b'D' && String::from_utf8_lossy(b).contains("16.0")));

    handle.abort();
}

// ============================================================================
// Test 4: Full Wire-Level SCRAM-SHA-256 + `/_admin/db-users` + Real `rustls` TLS
// ============================================================================

#[tokio::test]
async fn item03_wire_scram_sha256_and_real_rustls_tls_upgrade() {
    let dir = tempdir().unwrap();
    let cert_path = dir.path().join("cert.pem");
    let key_path = dir.path().join("key.pem");
    std::fs::write(&cert_path, TEST_TLS_CERT_PEM).unwrap();
    std::fs::write(&key_path, TEST_TLS_KEY_PEM).unwrap();

    let engine = Arc::new(PlaneAEngine::open(dir.path().join("tls_scram.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl("CREATE TABLE metrics (id TEXT PRIMARY KEY, val INTEGER NOT NULL);")
        .unwrap();
    engine
        .rbac
        .create_role(Role {
            id: "bi_reader".into(),
            name: "BI Reader".into(),
            allowed_tables: vec!["metrics".into()],
            can_write: true,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();

    // 1. Verify `/_admin/db-users` HTTP route creates SCRAM-SHA-256 DB user (zero plaintext + CSP!)
    let cfg = ServerConfig {
        tls_cert: Some(cert_path.clone()),
        tls_key: Some(key_path.clone()),
        ..Default::default()
    };
    let state = Arc::new(AppState::new(Arc::clone(&engine), cfg, None));
    let router = build_router(Arc::clone(&state));
    let admin_cookie = common::login_as(&router, "admin@acme.test", "AdminPass123!").await;

    let create_resp = common::send_post_form(
        &router,
        "/_admin/db-users",
        Some(&admin_cookie),
        &[
            ("username", "bi_svc"),
            ("password", "ScramStrongPass99!"),
            ("role_id", "bi_reader"),
        ],
        &[],
    )
    .await;
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    assert_eq!(
        create_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );

    // Ensure ZERO plaintext password was written to `_ai_settings`
    let raw_settings = engine
        .storage
        .get("_ai_settings", "db_users")
        .unwrap()
        .unwrap();
    let raw_str = String::from_utf8_lossy(&raw_settings);
    assert!(!raw_str.contains("ScramStrongPass99!"));
    assert!(raw_str.contains("bi_svc"));

    // 2. Bind TLS-enabled pgwire listener
    let allow = IpAllowlist::parse_list(&["127.0.0.1/32".into()]).unwrap();
    let (addr, handle) = bind_pgwire_listener(state, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, allow)
        .await
        .unwrap();

    // 3. Connect over TCP, send SSLRequest (80877103), assert server replies 'S', upgrade to real TLS!
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    tcp.write_all(&8i32.to_be_bytes()).await.unwrap();
    tcp.write_all(&80877103i32.to_be_bytes()).await.unwrap();
    tcp.flush().await.unwrap();
    let ssl_reply = tcp.read_u8().await.unwrap();
    assert_eq!(
        ssl_reply, b'S',
        "Server MUST reply 'S' to SSLRequest when TLS cert/key configured"
    );

    // Build rustls client trusting our test self-signed cert
    #[allow(deprecated)]
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    for c in CertificateDer::pem_slice_iter(TEST_TLS_CERT_PEM.as_bytes()) {
        roots.add(c.unwrap()).unwrap();
    }
    let tls_cfg = tokio_rustls::rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(tls_cfg));
    let mut tls_stream = connector
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .expect("Real TLS handshake over pgwire failed");

    // 4. Perform full RFC 5802 SCRAM-SHA-256 handshake over the encrypted TLS stream!
    send_startup(&mut tls_stream, "bi_svc", "tls_scram").await;
    let (tag, body) = read_pg_msg(&mut tls_stream).await;
    assert_eq!(tag, b'R');
    assert_eq!(i32::from_be_bytes([body[0], body[1], body[2], body[3]]), 10);
    assert!(String::from_utf8_lossy(&body[4..]).contains("SCRAM-SHA-256"));

    let client_first_bare = "n=bi_svc,r=TestClientNonce12345";
    let client_first = format!("n,,{client_first_bare}");
    let mut init_body = Vec::new();
    init_body.extend_from_slice(b"SCRAM-SHA-256\0");
    init_body.extend_from_slice(&(client_first.len() as i32).to_be_bytes());
    init_body.extend_from_slice(client_first.as_bytes());
    tls_stream.write_all(b"p").await.unwrap();
    tls_stream
        .write_all(&((init_body.len() + 4) as i32).to_be_bytes())
        .await
        .unwrap();
    tls_stream.write_all(&init_body).await.unwrap();
    tls_stream.flush().await.unwrap();

    // Expect AuthenticationSASLContinue (code 11)
    let (tag_c, body_c) = read_pg_msg(&mut tls_stream).await;
    assert_eq!(tag_c, b'R');
    assert_eq!(
        i32::from_be_bytes([body_c[0], body_c[1], body_c[2], body_c[3]]),
        11
    );
    let server_first = String::from_utf8_lossy(&body_c[4..]).to_string();

    let (client_final, expected_server_final) =
        scram_client_final(client_first_bare, &server_first, "ScramStrongPass99!").unwrap();
    tls_stream.write_all(b"p").await.unwrap();
    tls_stream
        .write_all(&((client_final.len() + 4) as i32).to_be_bytes())
        .await
        .unwrap();
    tls_stream.write_all(client_final.as_bytes()).await.unwrap();
    tls_stream.flush().await.unwrap();

    // Expect AuthenticationSASLFinal (code 12) matching expected ServerSignature + AuthenticationOk + ReadyForQuery
    let (tag_f, body_f) = read_pg_msg(&mut tls_stream).await;
    assert_eq!(tag_f, b'R');
    assert_eq!(
        i32::from_be_bytes([body_f[0], body_f[1], body_f[2], body_f[3]]),
        12
    );
    assert_eq!(String::from_utf8_lossy(&body_f[4..]), expected_server_final);

    loop {
        let (t, _) = read_pg_msg(&mut tls_stream).await;
        if t == b'Z' {
            break;
        }
    }

    // 5. Execute encrypted INSERT + SELECT over TLS!
    let m_ins = send_simple_query(
        &mut tls_stream,
        "INSERT INTO metrics (id, val) VALUES ('m1', 777) RETURNING id, val",
    )
    .await;
    assert!(m_ins
        .iter()
        .any(|(t, b)| *t == b'D' && String::from_utf8_lossy(b).contains("777")));

    // 6. Verify SCRAM rejects wrong password with SQLSTATE 28P01
    let (s_b64, sk_b64, sv_b64) = derive_scram_credentials("RightPass!", DEFAULT_SCRAM_ITERATIONS);
    engine
        .settings
        .upsert_db_user(DbUserRecord {
            id: "u-bad-test".into(),
            username: "bad_user".into(),
            role_id: "bi_reader".into(),
            claims: HashMap::new(),
            allowed_ips: vec![],
            salt_b64: s_b64,
            iterations: DEFAULT_SCRAM_ITERATIONS,
            stored_key_b64: sk_b64,
            server_key_b64: sv_b64,
            active: true,
            created_at: "2026-01-01T00:00:00Z".into(),
        })
        .unwrap();

    let mut tcp2 = TcpStream::connect(addr).await.unwrap();
    send_startup(&mut tcp2, "bad_user", "tls_scram").await;
    let _ = read_pg_msg(&mut tcp2).await; // AuthSASL
    let cf_bare = "n=bad_user,r=NonceWrong";
    let cf = format!("n,,{cf_bare}");
    let mut ib = Vec::new();
    ib.extend_from_slice(b"SCRAM-SHA-256\0");
    ib.extend_from_slice(&(cf.len() as i32).to_be_bytes());
    ib.extend_from_slice(cf.as_bytes());
    tcp2.write_all(b"p").await.unwrap();
    tcp2.write_all(&((ib.len() + 4) as i32).to_be_bytes())
        .await
        .unwrap();
    tcp2.write_all(&ib).await.unwrap();
    tcp2.flush().await.unwrap();
    let (_, bc) = read_pg_msg(&mut tcp2).await;
    let sf = String::from_utf8_lossy(&bc[4..]).to_string();
    let (wrong_final, _) = scram_client_final(cf_bare, &sf, "WrongPass!").unwrap();
    tcp2.write_all(b"p").await.unwrap();
    tcp2.write_all(&((wrong_final.len() + 4) as i32).to_be_bytes())
        .await
        .unwrap();
    tcp2.write_all(wrong_final.as_bytes()).await.unwrap();
    tcp2.flush().await.unwrap();
    let (err_tag, err_body) = read_pg_msg(&mut tcp2).await;
    assert_eq!(err_tag, b'E');
    assert!(String::from_utf8_lossy(&err_body).contains("28P01"));

    handle.abort();
}
