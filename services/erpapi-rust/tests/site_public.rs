mod support;

use std::sync::{Arc, Mutex};

use laravel::db;
use laravel::http::{Method, StatusCode, client};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const SITE_CONSULT: &str = "/api/public/site/consult";
const SITE_ORDER: &str = "/api/public/site/order";
const SITE_ADMIN: &str = "/api/public/site/consult/admin";
const SITE_SEND: &str = "/api/public/site/consult/send";
const SITE_REPLIES: &str = "/api/public/site/consult/replies";

const WEB_SUPABASE_URL: &str = "https://web-supabase.example.test";
const ORIGIN: &str = "https://ekalliptus.com";

fn with_web_site() -> Application {
    app::testing::configure()
        .with_envs([
            ("WEB_SUPABASE_URL", WEB_SUPABASE_URL),
            ("WEB_SUPABASE_SERVICE_ROLE_KEY", "web-service-role-secret"),
            ("WEB_SUPABASE_ANON_KEY", "web-anon-key"),
        ])
        .create()
}

fn with_site_and_ai_db() -> Application {
    support::sessions_builder(&[("AI_ENCRYPTION_KEY", "test-ai-encryption-key-must-be-long-enough-1234")]).create()
}

#[laravel::test]
async fn guards_reject_disallowed_origin_wrong_content_type_and_oversized_body(app: Application) {
    // Missing Origin -> 403
    app.post(SITE_ORDER)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.1")
        .json(json!({ "customer_name": "Budi" }))
        .await
        .assert_status(StatusCode::FORBIDDEN)
        .assert_header("cache-control", "no-store")
        .assert_header("x-content-type-options", "nosniff");

    // Unlisted Origin -> 403
    app.post(SITE_ORDER)
        .header("origin", "https://evil.example.com")
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.2")
        .json(json!({ "customer_name": "Budi" }))
        .await
        .assert_status(StatusCode::FORBIDDEN);

    // Wrong Content-Type -> 415
    app.post(SITE_ORDER)
        .header("origin", ORIGIN)
        .header("content-type", "text/plain")
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.3")
        .body("hello")
        .await
        .assert_status(StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // Oversized body (> 16_384 bytes) -> 413
    let huge = format!(r#"{{"customer_name":"{}"}}"#, "x".repeat(17_000));
    app.post(SITE_ORDER)
        .header("origin", ORIGIN)
        .header("content-type", "application/json")
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.4")
        .body(huge)
        .await
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE)
        .assert_exact_json(json!({ "error": "Request too large" }));
}

#[laravel::test]
async fn order_rejects_invalid_fields_before_storage(app: Application) {
    // Oversized name
    app.post(SITE_ORDER)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.10")
        .json(json!({
            "customer_name": "x".repeat(121),
            "description": "Website company profile modern",
            "whatsapp": "081999900306",
            "service_type": "web"
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "success": false, "error": "Nama tidak valid" }));

    // Non-62 international WhatsApp -> 400 (must NOT auto-prefix 62 onto German numbers)
    app.post(SITE_ORDER)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.11")
        .json(json!({
            "customer_name": "Hans Mueller",
            "description": "Need a company profile site",
            "whatsapp": "+4917612345678",
            "service_type": "web"
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "success": false, "error": "Nomor WhatsApp tidak valid" }));

    let mut invalid = order();
    invalid["request_id"] = json!("not-a-uuid");
    app.post(SITE_ORDER)
        .header("origin", ORIGIN)
        .json(invalid)
        .await
        .assert_bad_request();
}

fn order() -> Value {
    json!({
        "request_id": "11111111-1111-4111-8111-111111111111",
        "customer_name": " Siti Rahma ",
        "description": "Butuh website katalog produk ekspor lengkap",
        "whatsapp": "0819-9990-0306",
        "service_type": "web"
    })
}

#[laravel::test(app = support::with_sessions)]
async fn website_orders_are_private_and_retries_do_not_duplicate_the_order_or_notification(
    app: Application,
) -> laravel::Result<()> {
    db::query!("INSERT INTO roles (code, name) VALUES ('owner', 'Owner'), ('staff', 'Staff')")
        .insert()
        .await?;
    db::query!("INSERT INTO employees (role_id, auth_user_id, employee_code, full_name, email, is_active)
        SELECT r.id, u.uid, u.uid, u.uid, u.uid || '@example.test', u.active
        FROM (VALUES ('owner','boss',true), ('owner','inactive',false), ('staff','shop',true)) AS u(role_code, uid, active)
        JOIN roles r ON r.code = u.role_code").insert().await?;
    let owner = support::session_token("boss").await;
    let staff = support::session_token("shop").await;
    let path = "/api/website-orders";
    app.get(path).await.assert_unauthorized();
    app.get(path).token(&staff).await.assert_status(StatusCode::FORBIDDEN);
    app.get(path)
        .token(&owner)
        .await
        .assert_ok()
        .assert_exact_json(json!({"orders": [], "has_more": false}));

    let res = app.post(SITE_ORDER).header("origin", ORIGIN).json(order()).await;
    res.assert_ok().assert_header("cache-control", "no-store");
    let id = res.json()["data"]["orderId"].as_str().unwrap().to_owned();
    assert!(app::http::handlers::site_public::is_valid_uuid_v4(&id));
    assert_ne!(id, order()["request_id"]);
    res.assert_exact_json(json!({"success": true, "data": {
        "orderId": id, "customerName": "Siti Rahma", "whatsapp": "6281999900306", "serviceType": "web"
    }}));
    let retry = app.post(SITE_ORDER).header("origin", ORIGIN).json(order()).await;
    retry.assert_ok().assert_exact_json(res.json().clone());
    let mut changed = order();
    changed["customer_name"] = json!("Another customer");
    app.post(SITE_ORDER)
        .header("origin", ORIGIN)
        .json(changed)
        .await
        .assert_status(StatusCode::CONFLICT);
    app.assert_database_count("website_orders", 1).await;
    app.assert_database_count("audit_logs", 1).await;
    app.assert_database_has(
        "audit_logs",
        json!({"module":"website_orders", "action":"create", "entity_id":id}),
    )
    .await;
    app.assert_database_count("notifications", 1).await;
    app.assert_database_has(
        "notifications",
        json!({"recipient_auth_user_id":"boss", "event_type":"website_order_created", "entity_id":id}),
    )
    .await;

    let listing = app.get(path).token(&owner).await;
    listing.assert_ok().assert_header("cache-control", "no-store");
    let listed = &listing.json()["orders"][0];
    assert_eq!(listed["id"], id);
    assert_eq!(listed["customer_name"], "Siti Rahma");
    assert_eq!(listed["whatsapp"], "6281999900306");
    assert_eq!(listed["description"], order()["description"]);
    assert_eq!(listed["service_type"], "website");
    // ISO 8601 in UTC, which the Android and web apps parse with DateTime.parse and new Date().
    let created_at = listed["created_at"].as_str().expect("created_at");
    assert!(
        created_at.len() == 24 && created_at.ends_with('Z') && created_at.as_bytes()[10] == b'T',
        "expected ISO 8601 in UTC, got {created_at}"
    );
    assert!(listed.get("request_id").is_none());

    // A cached form without a request id must still work during the rollout.
    let mut legacy = order();
    legacy.as_object_mut().unwrap().remove("request_id");
    legacy["service_type"] = json!("maintenance");
    app.post(SITE_ORDER)
        .header("origin", ORIGIN)
        .json(legacy)
        .await
        .assert_ok();
    db::query!("UPDATE website_orders SET created_at = '2020-01-01' WHERE service_type = 'website'")
        .update()
        .await?;
    let first = app.get("/api/website-orders?limit=1").token(&owner).await;
    first.assert_ok();
    assert_eq!(first.json()["has_more"], true);
    assert_eq!(first.json()["orders"].as_array().unwrap().len(), 1);
    assert_eq!(first.json()["orders"][0]["service_type"], "maintenance");
    let second = app.get("/api/website-orders?limit=1&offset=1").token(&owner).await;
    second.assert_ok();
    assert_eq!(second.json()["orders"][0]["id"], id);
    assert_eq!(second.json()["has_more"], false);
    Ok(())
}

#[laravel::test(app = with_web_site)]
async fn consult_admin_send_and_replies_enforce_cookies_dedup_history_and_paginate(app: Application) {
    // Invalid history -> 400
    app.post(SITE_ADMIN)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.30")
        .json(json!({ "message": "Halo admin", "history": [null] }))
        .await
        .assert_bad_request();

    // `/consult/send` rejects body-supplied `session_id` when cookie is absent -> 403
    app.post(SITE_SEND)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.31")
        .json(json!({
            "session_id": "22222222-2222-4222-8222-222222222222",
            "message": "Pesan gelap"
        }))
        .await
        .assert_status(StatusCode::FORBIDDEN);

    // `/consult/replies` rejects missing cookie -> 403
    app.post(SITE_REPLIES)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.32")
        .json(json!({ "offset": 0 }))
        .await
        .assert_status(StatusCode::FORBIDDEN);

    // Happy path: admin handoff -> sets `consult-session` cookie, dedups last identical message -> send -> replies
    let msg_batches: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let msg_batches_c = Arc::clone(&msg_batches);

    let fake = client::fake()
        .with(
            "web-supabase.example.test/rest/v1/consultations*",
            |req: &client::Request| {
                if req.method() == Method::GET {
                    client::response().status(200).json(json!([]))
                } else {
                    client::response()
                        .status(201)
                        .json(json!([{ "id": "33333333-3333-4333-8333-333333333333" }]))
                }
            },
        )
        .with("web-supabase.example.test/rest/v1/leads*", |req: &client::Request| {
            if req.method() == Method::GET {
                client::response().status(200).json(json!([]))
            } else {
                client::response().status(201).json(json!([]))
            }
        })
        .with(
            "web-supabase.example.test/rest/v1/consultation_messages*",
            move |req: &client::Request| {
                if req.method() == Method::GET {
                    client::response().status(200).json(json!([
                        { "id": "m1", "content": "Halo, ada yang bisa dibantu?", "created_at": "2026-12-05T03:00:00Z" }
                    ]))
                } else {
                    let body = req.data();
                    msg_batches_c.lock().expect("lock").push(body);
                    client::response().status(201).json(json!([]))
                }
            },
        )
        .with(
            "web-supabase.example.test/rest/v1/audit_logs*",
            |_: &client::Request| client::response().status(201).json(json!([])),
        );

    let handoff = app
        .post(SITE_ADMIN)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.33")
        .json(json!({
            "message": "Mau konsultasi harga web",
            "visitor_name": "Andi",
            "history": [
                { "role": "assistant", "content": "Halo!" },
                { "role": "user", "content": "Mau konsultasi harga web" }
            ]
        }))
        .await;

    handoff
        .assert_ok()
        .assert_json(json!({ "success": true }))
        .assert_header_contains("set-cookie", "consult-session=")
        .assert_header_contains("set-cookie", "HttpOnly")
        .assert_header_contains("set-cookie", "SameSite=Strict");

    let sid = handoff.json()["session_id"].as_str().expect("session_id").to_owned();
    assert!(app::http::handlers::site_public::is_valid_uuid_v4(&sid));

    // Only 2 message rows inserted (assistant greeting + visitor message; duplicate tail excluded).
    let batches = msg_batches.lock().expect("lock").clone();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].as_array().expect("array").len(), 2);

    // Follow-up visitor message with valid cookie succeeds.
    app.post(SITE_SEND)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.34")
        .cookie("consult-session", &sid)
        .json(json!({ "message": "Apakah bisa pakai Nuxt?", "visitor_name": "Andi" }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "success": true }));

    // Negative offset -> 400 even with valid cookie
    app.post(SITE_REPLIES)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.35")
        .cookie("consult-session", &sid)
        .json(json!({ "offset": -1 }))
        .await
        .assert_bad_request();

    // Fetch admin replies with valid cookie
    let replies = app
        .post(SITE_REPLIES)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.36")
        .cookie("consult-session", &sid)
        .json(json!({ "offset": 0 }))
        .await;
    replies.assert_ok().assert_exact_json(json!({
        "messages": [
            { "id": "m1", "content": "Halo, ada yang bisa dibantu?", "created_at": "2026-12-05T03:00:00Z" }
        ],
        "offset": 1
    }));

    drop(fake);
}

#[laravel::test(app = with_site_and_ai_db)]
async fn site_consult_status_chat_sanitization_and_cors_preflight(app: Application) -> laravel::Result<()> {
    // Seed default AI rows first so `handoff_phrases` defaults stay intact.
    app.get(SITE_CONSULT).await.assert_ok();
    db::query!(
        "UPDATE ai_feature_configs
         SET assistant_name = 'eBot Web',
             greeting_message = 'Hai, ada yang bisa dibantu?',
             is_enabled = true
         WHERE feature_key = 'consult'"
    )
    .update()
    .await?;

    // GET /api/public/site/consult matches /api/consult shape
    app.get(SITE_CONSULT)
        .await
        .assert_ok()
        .assert_header_contains("cache-control", "max-age=15")
        .assert_exact_json(json!({
            "enabled": true,
            "ready": false,
            "assistant_name": "eBot Web",
            "greeting_message": "Hai, ada yang bisa dibantu?"
        }));

    // CORS preflight from https://ekalliptus.com advertises credentials=true
    app.request(Method::OPTIONS, SITE_ORDER)
        .header("origin", ORIGIN)
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "content-type")
        .await
        .assert_header("access-control-allow-origin", ORIGIN)
        .assert_header("access-control-allow-credentials", "true");

    // Sanitizer strips script tags + inline events + replaces em dashes
    let cleaned = app::http::handlers::site_public::sanitize_consult_message(
        "<script>alert(1)</script><p onclick=\"evil()\">Halo \u{2014} mau tanya</p>",
    );
    assert_eq!(cleaned, "<p >Halo ,  mau tanya</p>");

    // Handoff phrase triggers WhatsApp handoff immediately cleanly
    app.post(SITE_CONSULT)
        .header("origin", ORIGIN)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.40")
        .json(json!({
            "messages": [{ "role": "user", "content": "Saya mau bicara dengan admin" }],
            "locale": "id"
        }))
        .await
        .assert_ok()
        .assert_json(json!({ "handoff": true }));

    Ok(())
}
