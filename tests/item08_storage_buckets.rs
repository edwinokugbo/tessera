use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value as JsonValue};
use tempfile::tempdir;
use tower::ServiceExt;

use tessera_db::contracts::{RbacGuard, Role, StorageProvider, CSP_HEADER_VALUE};
use tessera_db::query::PlaneAEngine;
use tessera_db::server::api_v1::sha256_hex;
use tessera_db::server::{build_router, AppState, ServerConfig};
use tessera_db::settings::ApiKeyRecord;

async fn setup_app() -> (tempfile::TempDir, Arc<AppState>, axum::Router, String) {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("item08.tsr");
    let engine = Arc::new(PlaneAEngine::open(&db_path).unwrap());

    let token = engine.rbac.generate_setup_token();
    let _admin = engine
        .rbac
        .claim_admin(&token, "admin@acme.test", "StrongPass123!")
        .unwrap();
    let admin_claims = engine
        .rbac
        .authenticate("admin@acme.test", "StrongPass123!")
        .unwrap();
    let admin_cookie = format!("tsr_session={}", engine.rbac.create_session(admin_claims));

    let state = Arc::new(AppState::new(engine, ServerConfig::default(), None));
    let router = build_router(Arc::clone(&state));
    (dir, state, router, admin_cookie)
}

async fn read_body_bytes(resp: axum::response::Response) -> Vec<u8> {
    resp.into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

fn create_api_key(state: &AppState, id: &str, raw_token: &str, role_id: &str, scopes: &[&str]) {
    let rec = ApiKeyRecord {
        id: id.to_string(),
        name: format!("{id}-key"),
        key_hash: sha256_hex(raw_token),
        key_prefix: raw_token.chars().take(12).collect(),
        role_id: role_id.to_string(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        claims: HashMap::new(),
        allowed_ips: vec![],
        rate_limit_rpm: 600,
        active: true,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    state.engine.settings.upsert_api_key(rec).unwrap();
}

#[tokio::test]
async fn item08_chunked_dedup_etag_304_quota_mime_and_hot_snapshot() {
    let (dir, state, router, admin_cookie) = setup_app().await;

    // 1. Admin UI route is strictly Admin-gated and Gate 3.6 CSP-compliant
    let unauth_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/_admin/storage")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        unauth_resp.status() == StatusCode::UNAUTHORIZED
            || unauth_resp.status() == StatusCode::SEE_OTHER
    );

    let admin_html_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/_admin/storage")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(admin_html_resp.status(), StatusCode::OK);
    assert_eq!(
        admin_html_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let html_str = String::from_utf8(read_body_bytes(admin_html_resp).await).unwrap();
    assert!(!html_str.contains("<script"));
    assert!(!html_str.contains("<style"));
    assert!(!html_str.contains("style="));
    assert!(!html_str.contains("onclick="));

    // 2. Create private bucket with 1 MB max_file_bytes, 1.5 MB quota, PDF + text/plain allowlist
    let create_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/_admin/storage/buckets")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, "application/json")
                .body(Body::from(
                    json!({
                        "name": "docs",
                        "is_public": false,
                        "max_file_bytes": 1_048_576,
                        "quota_bytes": 1_500_000,
                        "allowed_mime_types": ["application/pdf", "text/plain"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);

    // 3. Upload 650 KB (> 600 KB -> 3 x 256 KB chunks) via direct raw binary route
    let mut payload = vec![0u8; 650 * 1024];
    for (i, b) in payload.iter_mut().enumerate() {
        *b = ((i * 17 + 5) % 251) as u8;
    }

    let up1 = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/docs/reports/q1.pdf")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/pdf")
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(up1.status(), StatusCode::CREATED);
    let up1_json: JsonValue = serde_json::from_slice(&read_body_bytes(up1).await).unwrap();
    assert_eq!(up1_json["object"]["chunk_count"], 3);
    assert_eq!(up1_json["object"]["size_bytes"], payload.len() as u64);
    let sha1 = up1_json["object"]["sha256_hex"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(state.engine.buckets.chunk_count().unwrap(), 3);

    // 4. Upload identical 650 KB payload via multipart /upload route -> deduplicated (still 3 chunks!)
    let boundary = "----TesseraBoundary12345";
    let mut mp_body = Vec::new();
    mp_body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"q1-dup.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"
        )
        .as_bytes(),
    );
    mp_body.extend_from_slice(&payload);
    mp_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let up2 = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/docs/upload?path=reports/q1-dup.pdf")
                .header(header::COOKIE, &admin_cookie)
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(mp_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(up2.status(), StatusCode::CREATED);
    assert_eq!(
        state.engine.buckets.chunk_count().unwrap(),
        3,
        "Identical 256 KB chunks must be content-addressed deduplicated"
    );

    // 5. Download round-trip + ETag + 304 Not Modified
    let dl1 = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/storage/docs/reports/q1.pdf")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl1.status(), StatusCode::OK);
    let etag = dl1
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(etag, format!("\"{sha1}\""));
    let dl1_bytes = read_body_bytes(dl1).await;
    assert_eq!(dl1_bytes, payload);

    let dl_304 = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/storage/docs/reports/q1.pdf")
                .header(header::COOKIE, &admin_cookie)
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_304.status(), StatusCode::NOT_MODIFIED);

    // 6. Hot .tsr snapshot captures all chunked objects atomically
    let snap_path = dir.path().join("hot_snap.tsr");
    state.engine.storage.snapshot(&snap_path).unwrap();
    let snap_engine = PlaneAEngine::open(&snap_path).unwrap();
    let admin_claims = state
        .engine
        .rbac
        .validate_session(admin_cookie.strip_prefix("tsr_session=").unwrap())
        .unwrap();
    let (_, snap_bytes) = snap_engine
        .buckets
        .get_object("docs", "reports/q1.pdf", Some(&admin_claims), false)
        .unwrap();
    assert_eq!(snap_bytes, payload);
    drop(snap_engine);

    // 7. Quota (413) & max_file_bytes (413) & MIME allowlist (415) enforcement
    let too_big_file = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/docs/huge.pdf")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/pdf")
                .body(Body::from(vec![1u8; 1_100_000]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(too_big_file.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Bucket currently holds 1.3 MB (2 x 650 KB); adding 300 KB exceeds 1.5 MB quota -> 413
    let over_quota = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/docs/over-quota.txt")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "text/plain")
                .body(Body::from(vec![b'A'; 300 * 1024]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(over_quota.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(state.engine.buckets.chunk_count().unwrap(), 3);

    // Disallowed MIME (image/png) -> 415
    let bad_mime = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/docs/pic.png")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "image/png")
                .body(Body::from(vec![0x89, b'P', b'N', b'G']))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_mime.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // Disguised HTML uploaded as text/plain -> 415
    let disguised_html = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/docs/sneaky.txt")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "text/plain")
                .body(Body::from("<!DOCTYPE html><script>alert(1)</script>"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disguised_html.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // 8. Delete first copy -> refcount 2->1 (chunks stay alive); delete second copy -> 0 chunks (GC!)
    let del1 = router
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/v1/storage/docs/reports/q1.pdf")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del1.status(), StatusCode::OK);
    assert_eq!(state.engine.buckets.chunk_count().unwrap(), 3);

    let dl2 = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/storage/docs/object/reports/q1-dup.pdf")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl2.status(), StatusCode::OK);
    assert_eq!(read_body_bytes(dl2).await, payload);

    let del2 = router
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/v1/storage/docs/object/reports/q1-dup.pdf")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del2.status(), StatusCode::OK);
    assert_eq!(
        state.engine.buckets.chunk_count().unwrap(),
        0,
        "Unreferenced blob chunks must be garbage-collected on object delete"
    );
}

#[tokio::test]
async fn item08_redteam_rbac_signed_urls_traversal_and_anti_xss_headers() {
    let (_dir, state, router, admin_cookie) = setup_app().await;

    // Create a non-admin role + two users (Alice & Bob) + Bearer API keys
    state
        .engine
        .rbac
        .create_role(Role {
            id: "staff".into(),
            name: "Staff".into(),
            allowed_tables: vec![],
            can_write: true,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();
    let alice_token = "tsr_live_alice_storage_key_0001";
    let bob_token = "tsr_live_bob_storage_key_0002";
    create_api_key(
        &state,
        "alice",
        alice_token,
        "staff",
        &["storage:read", "storage:write"],
    );
    create_api_key(
        &state,
        "bob",
        bob_token,
        "staff",
        &["storage:read", "storage:write"],
    );

    // Create private bucket (`priv`) and public bucket (`pubassets`)
    for body in [
        json!({
            "name": "priv",
            "is_public": false,
            "write_roles": ["staff"]
        }),
        json!({
            "name": "pubassets",
            "is_public": true,
            "write_roles": ["staff"]
        }),
    ] {
        let r = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/_admin/storage/buckets")
                    .header(header::COOKIE, &admin_cookie)
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::ACCEPT, "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::CREATED);
    }

    // 1. Path traversal attacks MUST be rejected with 400 Bad Request
    for bad_uri in [
        "/api/v1/storage/priv/upload?path=../../etc/passwd",
        "/api/v1/storage/priv/upload?path=a%5C..%5Cb.txt",
        "/api/v1/storage/priv/upload?path=%2e%2e%2fsecret.txt",
        "/api/v1/storage/priv/upload?path=/leading/slash.txt",
    ] {
        let resp = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(bad_uri)
                    .header(header::AUTHORIZATION, format!("Bearer {alice_token}"))
                    .header(header::CONTENT_TYPE, "text/plain")
                    .body(Body::from("nope"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "Expected 400 for traversal URI {bad_uri}"
        );
    }

    // 2. Alice uploads private object; verify private isolation from public endpoint & from Bob
    let up_priv = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/priv/upload")
                .header(header::AUTHORIZATION, format!("Bearer {alice_token}"))
                .header("x-object-path", "alice/tax-2026.pdf")
                .header(header::CONTENT_TYPE, "application/pdf")
                .body(Body::from("CONFIDENTIAL-ALICE-PDF"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(up_priv.status(), StatusCode::CREATED);

    // Private bucket MUST NEVER serve via /storage/v1/public/*
    let pub_priv = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/storage/v1/public/priv/alice/tax-2026.pdf")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pub_priv.status(), StatusCode::FORBIDDEN);

    // Bob cannot list, read, or delete Alice's private object
    let bob_list = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/storage/priv/list")
                .header(header::AUTHORIZATION, format!("Bearer {bob_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bob_list.status(), StatusCode::OK);
    let bob_list_json: JsonValue =
        serde_json::from_slice(&read_body_bytes(bob_list).await).unwrap();
    assert_eq!(bob_list_json["count"], 0);

    let bob_get = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/storage/priv/object/alice/tax-2026.pdf")
                .header(header::AUTHORIZATION, format!("Bearer {bob_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bob_get.status(), StatusCode::FORBIDDEN);

    let bob_del = router
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/v1/storage/priv/object/alice/tax-2026.pdf")
                .header(header::AUTHORIZATION, format!("Bearer {bob_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bob_del.status(), StatusCode::FORBIDDEN);

    // 3. HMAC-SHA256 Signed URLs: valid succeeds anonymously; tampered/expired returns 403
    let sign_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/storage/priv/sign")
                .header(header::AUTHORIZATION, format!("Bearer {alice_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "path": "alice/tax-2026.pdf", "expires_in": 120 }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sign_resp.status(), StatusCode::OK);
    let sign_json: JsonValue = serde_json::from_slice(&read_body_bytes(sign_resp).await).unwrap();
    let signed_url = sign_json["signed_url"].as_str().unwrap();
    let object_url = sign_json["object_url"].as_str().unwrap();
    let exp = sign_json["exp"].as_i64().unwrap();
    let sig = sign_json["sig"].as_str().unwrap();

    // Valid anonymous signed download via BOTH /storage/v1/signed/* and /api/v1/storage/.../object/*
    for url in [signed_url, object_url] {
        let dl = router
            .clone()
            .oneshot(Request::builder().uri(url).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(dl.status(), StatusCode::OK);
        assert_eq!(
            dl.headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox")
        );
        assert_eq!(
            dl.headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(read_body_bytes(dl).await, b"CONFIDENTIAL-ALICE-PDF");
    }

    // Tampered exp, tampered sig, tampered path, and expired timestamp MUST return 403
    for bad_signed in [
        format!("/storage/v1/signed/priv/alice/tax-2026.pdf?exp={}&sig={sig}", exp + 10),
        format!("/storage/v1/signed/priv/alice/tax-2026.pdf?exp={exp}&sig=0000000000000000000000000000000000000000000000000000000000000000"),
        format!("/storage/v1/signed/priv/alice/other.pdf?exp={exp}&sig={sig}"),
        format!("/storage/v1/signed/priv/alice/tax-2026.pdf?exp=1&sig={sig}"),
    ] {
        let r = router
            .clone()
            .oneshot(Request::builder().uri(&bad_signed).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::FORBIDDEN,
            "Expected 403 for tampered/expired signed URL {bad_signed}"
        );
    }

    // 4. Anti-XSS Serving Headers on uploaded evil.html, evil.svg, and safe.png in public bucket
    for (fname, ct, body) in [
        (
            "evil.html",
            "text/html",
            b"<!doctype html><html><script>alert('xss')</script></html>".as_slice(),
        ),
        (
            "evil.svg",
            "image/svg+xml",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert('xss')\"></svg>".as_slice(),
        ),
        (
            "safe.png",
            "image/png",
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A],
        ),
    ] {
        let r = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/storage/pubassets/{fname}"))
                    .header(header::AUTHORIZATION, format!("Bearer {alice_token}"))
                    .header(header::CONTENT_TYPE, ct)
                    .body(Body::from(body.to_vec()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::CREATED);
    }

    for dangerous in ["evil.html", "evil.svg"] {
        let dl = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/storage/v1/public/pubassets/{dangerous}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dl.status(), StatusCode::OK);
        assert_eq!(
            dl.headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox"),
            "CSP middleware must NOT weaken storage sandbox CSP on {dangerous}"
        );
        assert_eq!(
            dl.headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let disp = dl
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            disp.starts_with("attachment; filename="),
            "Expected attachment Content-Disposition for {dangerous}, got '{disp}'"
        );
    }

    let safe_dl = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/storage/v1/public/pubassets/safe.png")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(safe_dl.status(), StatusCode::OK);
    assert_eq!(
        safe_dl
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some("default-src 'none'; sandbox")
    );
    assert_eq!(
        safe_dl
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok()),
        Some("inline; filename=\"safe.png\"")
    );
}
