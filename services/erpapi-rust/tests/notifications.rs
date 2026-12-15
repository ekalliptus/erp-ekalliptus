mod support;

use base64::Engine;
use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use serde_json::{Value, json};

const NOTIFICATIONS: &str = "/api/notifications";

const ROLE_FINANCE: &str = "00000000-0000-4000-8000-00000000f101";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000f102";

const EMP_A: &str = "00000000-0000-4000-8000-00000000f111";
const EMP_B: &str = "00000000-0000-4000-8000-00000000f112";
const ACC_FIN: &str = "00000000-0000-4000-8000-00000000f121";

// Throwaway RSA-2048 fixture used strictly to verify RS256 OAuth JWT signing offline.
const TEST_PKCS8_BODY: &str = concat!(
    "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQDERYPnIORvbb0x",
    "7NwqFsM1Nbwmn4n7w7UE/6a724SWoMfMHIC4r4jZF3TBnqjVoN7D2l7IqXZvof8Z",
    "xXQCHlXy7C6lzK6+hZaUTyWlvEeC+QAGwgTD58tXP3wvrnr34rJBjrItZcBrrg5x",
    "TJ7XZHtCoc248jI/uDAinTdwjx76AGbExgWPb6wE4uo14yh3lhd0CJT6kEgclvv/",
    "KMKTnbOvq6HOzAbsFlWb+NmPU63M2mA0OpQdSk0nfKnkyUYoTwgsZR2AQ25ebIVc",
    "+REdGXIoly4jwC12408zuldo/dnqmlh0Jl6tCmPz9SJLshDE9gk0YlRXyeVfG2gt",
    "LGJUp4vvAgMBAAECggEAASZd9rJOk3N0EHHVorEkvbMH4vswElDKDlqKfXFUIlmK",
    "WgMvUsD6b59EvNnzMhWU0zE5ut3F6PxwUbFCguXrXCX5FPoG8y1l6fhZdL+GCxBp",
    "cak5lbjZ1ygTXAqHBxAFrjkHv6FCZiSl3PJYYHKozzH5JbnsuVid74YV/g6NZgiT",
    "GaxkzoqXrkyrCWSVT0LGjMc/LXsY7JL2QruCYmbGGzAf+M243RweQJ0xLQUKvXsc",
    "mUtBNscdglXa8PLmJF5ITmiRPJDe6kAM2ZTSV5jwsjHlGkhXQ4VUmKLDcfQIT0AI",
    "fkaMrYNNkscfudG3JJ2NzOVtTS5EpIpbp4Uor3R0PQKBgQDooCggDiIrdvtCZDDc",
    "LI94QVai8Xboe9XMBQdM2QAQf8mRyjAWtl0RxKYAqo9g+7KIdR38JlPoT8lTOs6U",
    "4pODTg8v0lTmQ3EL3G4VKjevYfx1KErOiE+RV2w/AO3s4kIJV/bVr0QD49Sn2jUg",
    "/+WDDxpBnNQjfsd6SWwycJq3VQKBgQDX/jhz8qZ6+gzCqEKn9rW+HfGT/gsWp+lV",
    "ZOx25S/C3qJ6JlHHG6XthlL5V9Fa5rlCuF5Wqfk/V4/jOr5PGZzuqANoixZKmpyz",
    "+P+r6//bk97yIhHX6PL9oOuW5AaKaPWVaj8kNWPX8rdaGXn70Bp+ERnR+HxJc5OL",
    "fOBDSdTuMwKBgQCp9ID8UncifE48BkkwQxoayNnMOFAgsIDWCwJ3Yb9LTqFs82RI",
    "47mBhsOljvcr6xhX3AEpPLNm8gvr0/YkDpmpf/lWffvrM3C/Mq/2pJ6EczloOyTU",
    "WgCP9mgua7ZosDGA9BRxsBgoI2c1rxXL40nCg+Ex+KuAt1pz/HqhK2XN9QKBgEut",
    "RLZLRE0+Iw5oycHzzMWp1CSYE+aCOlyzGa6mqk9Klf7aQjjS1RYdxCCcxjtlL2/T",
    "DSqsLyokUcO5p0grnzJ3J4qPgOXuugzMpzfjXife7XREv5+4fLqkkSazCh+gmrsZ",
    "GLplAnB9GAS3fGfgCAg3kaZhu5o4pm9u91xcGADFAoGABj1S43rQdzfZ+Wy+UTtF",
    "NL0N+4q+Cos1xrH35XawaODAdbLvI0lk20+Hs42rTwfCVVcNVXbq030sJpnBcD0i",
    "1w79IfCwj0E5ogg3UbUEGdQE+2y4ZDeLo2D9UwnLiuj/QSHy+vFwNbYq1KloZxOX",
    "SxeB82/NSBAsFTv0tX1HttM="
);

const TEST_PUB_PKCS1_B64: &str = concat!(
    "MIIBCgKCAQEAxEWD5yDkb229MezcKhbDNTW8Jp+J+8O1BP+mu9uElqDHzByAuK+I",
    "2Rd0wZ6o1aDew9peyKl2b6H/GcV0Ah5V8uwupcyuvoWWlE8lpbxHgvkABsIEw+fL",
    "Vz98L6569+KyQY6yLWXAa64OcUye12R7QqHNuPIyP7gwIp03cI8e+gBmxMYFj2+s",
    "BOLqNeMod5YXdAiU+pBIHJb7/yjCk52zr6uhzswG7BZVm/jZj1OtzNpgNDqUHUpN",
    "J3yp5MlGKE8ILGUdgENuXmyFXPkRHRlyKJcuI8AtduNPM7pXaP3Z6ppYdCZerQpj",
    "8/UiS7IQxPYJNGJUV8nlXxtoLSxiVKeL7wIDAQAB"
);

fn test_service_account_json_for(client_email: &str) -> String {
    let pem_header = format!("-----BEGIN {}-----", "PRIVATE KEY");
    let pem_footer = format!("-----END {}-----", "PRIVATE KEY");
    let pem = format!("{pem_header}\\n{TEST_PKCS8_BODY}\\n{pem_footer}");
    json!({
        "project_id": "ekalliptus-test",
        "client_email": client_email,
        "private_key": pem,
        "token_uri": "https://oauth2.googleapis.com/token",
    })
    .to_string()
}

fn with_fcm_sessions() -> Application {
    let fcm_json = test_service_account_json_for("fcm-test@ekalliptus-test.iam.gserviceaccount.com");
    support::with_sessions_env(&[("FCM_SERVICE_ACCOUNT_JSON", &fcm_json)])
}

fn with_mw_fcm_sessions() -> Application {
    let fcm_json = test_service_account_json_for("fcm-mw@ekalliptus-test.iam.gserviceaccount.com");
    support::with_sessions_env(&[("FCM_SERVICE_ACCOUNT_JSON", &fcm_json)])
}

async fn seed_employees() -> laravel::Result<(String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_FINANCE}::uuid, 'finance', 'Finance'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for action in ["view", "create"] {
        db::query!("INSERT INTO permissions (module, action) VALUES ('finance', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {ROLE_FINANCE}::uuid, id FROM permissions WHERE module = 'finance' AND action = {action}"
        )
        .insert()
        .await?;
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({EMP_A}::uuid, {ROLE_FINANCE}::uuid, 'ntf-user-a', 'EK-N01', 'User A', 'na@example.test'),
         ({EMP_B}::uuid, {ROLE_STAFF}::uuid, 'ntf-user-b', 'EK-N02', 'User B', 'nb@example.test')"
    )
    .insert()
    .await?;

    Ok((
        support::session_token("ntf-user-a").await,
        support::session_token("ntf-user-b").await,
    ))
}

#[laravel::test(app = support::with_sessions)]
async fn device_tokens_register_upsert_rebind_and_unregister_scoped_to_owner(app: Application) -> laravel::Result<()> {
    let (tok_a, tok_b) = seed_employees().await?;

    let token_val = "fcm-device-token-00000000000000000000000001";
    app.post(format!("{NOTIFICATIONS}/tokens"))
        .json(json!({ "token": token_val, "platform": "web" }))
        .await
        .assert_unauthorized();
    app.post(format!("{NOTIFICATIONS}/tokens/unregister"))
        .json(json!({ "token": token_val }))
        .await
        .assert_unauthorized();

    let non_obj = app
        .post(format!("{NOTIFICATIONS}/tokens"))
        .token(&tok_a)
        .json(json!(["bad"]))
        .await;
    non_obj.assert_bad_request();
    assert!(non_obj.json()["error"]["formErrors"][0].is_string());

    for (body, field) in [
        (json!({ "token": "too-short", "platform": "web" }), "token"),
        (json!({ "token": token_val, "platform": "ios" }), "platform"),
    ] {
        let res = app
            .post(format!("{NOTIFICATIONS}/tokens"))
            .token(&tok_a)
            .json(body)
            .await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let bad_unreg = app
        .post(format!("{NOTIFICATIONS}/tokens/unregister"))
        .token(&tok_a)
        .json(json!({ "token": "too-short" }))
        .await;
    bad_unreg.assert_bad_request();
    assert!(bad_unreg.json()["error"]["fieldErrors"]["token"][0].is_string());

    // Initial register
    app.post(format!("{NOTIFICATIONS}/tokens"))
        .token(&tok_a)
        .json(json!({ "token": token_val, "platform": "web" }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "registered": true }));
    app.assert_database_count("device_tokens", 1).await;
    let first_updated = db::query!("SELECT updated_at::text FROM device_tokens WHERE token = {token_val}")
        .scalar::<String>()
        .await?
        .expect("updated_at");

    // Upsert same token with new platform + clock travel
    app.travel(5.seconds());
    app.post(format!("{NOTIFICATIONS}/tokens"))
        .token(&tok_a)
        .json(json!({ "token": token_val, "platform": "flutter" }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "registered": true }));
    app.assert_database_count("device_tokens", 1).await;
    app.assert_database_has(
        "device_tokens",
        json!({ "token": token_val, "auth_user_id": "ntf-user-a", "platform": "flutter" }),
    )
    .await;
    let second_updated = db::query!("SELECT updated_at::text FROM device_tokens WHERE token = {token_val}")
        .scalar::<String>()
        .await?
        .expect("updated_at");
    assert_ne!(first_updated, second_updated);

    // Rebind ownership when user B registers the same device token
    app.post(format!("{NOTIFICATIONS}/tokens"))
        .token(&tok_b)
        .json(json!({ "token": token_val, "platform": "web" }))
        .await
        .assert_ok();
    app.assert_database_count("device_tokens", 1).await;
    app.assert_database_has(
        "device_tokens",
        json!({ "token": token_val, "auth_user_id": "ntf-user-b", "platform": "web" }),
    )
    .await;

    // User A cannot unregister B's token
    app.post(format!("{NOTIFICATIONS}/tokens/unregister"))
        .token(&tok_a)
        .json(json!({ "token": token_val }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "unregistered": 0 }));
    app.assert_database_count("device_tokens", 1).await;

    // User B unregisters cleanly
    app.post(format!("{NOTIFICATIONS}/tokens/unregister"))
        .token(&tok_b)
        .json(json!({ "token": token_val }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "unregistered": 1 }));
    app.assert_database_count("device_tokens", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn list_notifications_respects_user_scope_limit_clamping_and_unread_count(
    app: Application,
) -> laravel::Result<()> {
    let (tok_a, tok_b) = seed_employees().await?;

    app.get(NOTIFICATIONS).await.assert_unauthorized();
    app.get(format!("{NOTIFICATIONS}/unread-count"))
        .await
        .assert_unauthorized();

    let n1 = "00000000-0000-4000-8000-00000000f201";
    let n2 = "00000000-0000-4000-8000-00000000f202";
    let n3 = "00000000-0000-4000-8000-00000000f203";
    let n4 = "00000000-0000-4000-8000-00000000f204";
    let nb = "00000000-0000-4000-8000-00000000f205";

    db::query!(
        "INSERT INTO notifications (
            id, recipient_auth_user_id, actor_employee_id, module, event_type,
            title, body, entity_id, payload, pushed_at, read_at, created_at
         ) VALUES
         ({n1}::uuid, 'ntf-user-a', {EMP_B}::uuid, 'finance', 'tx', 'T1', 'B1', null, null, null, '2026-12-01T00:00:00Z'::timestamptz, '2026-12-01T01:00:00Z'::timestamptz),
         ({n2}::uuid, 'ntf-user-a', {EMP_B}::uuid, 'finance', 'tx', 'T2', 'B2', null, null, null, null, '2026-12-02T01:00:00Z'::timestamptz),
         ({n3}::uuid, 'ntf-user-a', {EMP_B}::uuid, 'finance', 'tx', 'T3', 'B3', null, null, null, null, '2026-12-03T01:00:00Z'::timestamptz),
         ({n4}::uuid, 'ntf-user-a', {EMP_B}::uuid, 'app_update', 'app_release_published', 'T4', 'B4', 'rel-1', '{{\"version\":\"1.4.0\"}}'::jsonb, '2026-12-04T01:05:00Z'::timestamptz, null, '2026-12-04T01:00:00Z'::timestamptz),
         ({nb}::uuid, 'ntf-user-b', {EMP_A}::uuid, 'payroll', 'payroll_paid', 'TB', 'BB', null, null, null, null, '2026-12-04T02:00:00Z'::timestamptz)"
    )
    .insert()
    .await?;

    let list_a = app.get(NOTIFICATIONS).token(&tok_a).await;
    list_a.assert_ok();
    let body_a = list_a.json();
    assert_eq!(body_a["unread"], 3);
    let rows_a = body_a["notifications"].as_array().expect("notifications");
    assert_eq!(rows_a.len(), 4);
    assert_eq!(
        rows_a[0],
        json!({
            "id": n4,
            "recipient_auth_user_id": "ntf-user-a",
            "actor_employee_id": EMP_B,
            "module": "app_update",
            "event_type": "app_release_published",
            "title": "T4",
            "body": "B4",
            "entity_id": "rel-1",
            "payload": { "version": "1.4.0" },
            "pushed_at": "2026-12-04T01:05:00.000Z",
            "read_at": null,
            "created_at": "2026-12-04T01:00:00.000Z"
        })
    );
    assert_eq!(rows_a[3]["id"], n1);

    let limited = app.get(format!("{NOTIFICATIONS}?limit=2")).token(&tok_a).await;
    limited.assert_ok();
    assert_eq!(limited.json()["notifications"].as_array().unwrap().len(), 2);
    assert_eq!(limited.json()["unread"], 3);

    let clamped_low = app.get(format!("{NOTIFICATIONS}?limit=0")).token(&tok_a).await;
    clamped_low.assert_ok();
    assert_eq!(clamped_low.json()["notifications"].as_array().unwrap().len(), 1);

    let bad_limit = app.get(format!("{NOTIFICATIONS}?limit=abc")).token(&tok_a).await;
    bad_limit.assert_ok();
    assert_eq!(bad_limit.json()["notifications"].as_array().unwrap().len(), 4);

    app.get(format!("{NOTIFICATIONS}/unread-count"))
        .token(&tok_a)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "unread": 3 }));
    app.get(format!("{NOTIFICATIONS}/unread-count"))
        .token(&tok_b)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "unread": 1 }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn mark_read_and_read_all_are_scoped_to_recipient(app: Application) -> laravel::Result<()> {
    let (tok_a, tok_b) = seed_employees().await?;

    let n_a1 = "00000000-0000-4000-8000-00000000f301";
    let n_a2 = "00000000-0000-4000-8000-00000000f302";
    let n_a3 = "00000000-0000-4000-8000-00000000f303";
    let n_b1 = "00000000-0000-4000-8000-00000000f304";
    let missing = "00000000-0000-4000-8000-00000000f3ff";

    db::query!(
        "INSERT INTO notifications (id, recipient_auth_user_id, module, event_type, title, body) VALUES
         ({n_a1}::uuid, 'ntf-user-a', 'finance', 'tx', 'A1', 'BA1'),
         ({n_a2}::uuid, 'ntf-user-a', 'finance', 'tx', 'A2', 'BA2'),
         ({n_a3}::uuid, 'ntf-user-a', 'finance', 'tx', 'A3', 'BA3'),
         ({n_b1}::uuid, 'ntf-user-b', 'finance', 'tx', 'B1', 'BB1')"
    )
    .insert()
    .await?;

    app.post(format!("{NOTIFICATIONS}/read-all"))
        .await
        .assert_unauthorized();
    app.post(format!("{NOTIFICATIONS}/{n_a1}/read"))
        .await
        .assert_unauthorized();

    app.post(format!("{NOTIFICATIONS}/bukan-uuid/read"))
        .token(&tok_a)
        .await
        .assert_bad_request();
    app.post(format!("{NOTIFICATIONS}/{missing}/read"))
        .token(&tok_a)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Notification not found." }));
    app.post(format!("{NOTIFICATIONS}/{n_b1}/read"))
        .token(&tok_a)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Notification not found." }));

    app.post(format!("{NOTIFICATIONS}/{n_a1}/read"))
        .token(&tok_a)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "marked": 1 }));
    app.get(format!("{NOTIFICATIONS}/unread-count"))
        .token(&tok_a)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "unread": 2 }));

    // Re-marking an already-read notification still returns marked: 1 (matches Node).
    app.post(format!("{NOTIFICATIONS}/{n_a1}/read"))
        .token(&tok_a)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "marked": 1 }));

    app.post(format!("{NOTIFICATIONS}/read-all"))
        .token(&tok_a)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "marked": 2 }));
    app.post(format!("{NOTIFICATIONS}/read-all"))
        .token(&tok_a)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "marked": 0 }));

    app.get(format!("{NOTIFICATIONS}/unread-count"))
        .token(&tok_a)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "unread": 0 }));
    app.get(format!("{NOTIFICATIONS}/unread-count"))
        .token(&tok_b)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "unread": 1 }));
    Ok(())
}

#[laravel::test(app = with_fcm_sessions)]
async fn fcm_dispatch_signs_rs256_groups_targets_platforms_and_prunes_dead_tokens(
    _app: Application,
) -> laravel::Result<()> {
    let _ = seed_employees().await?;

    let live_flutter = "live-flutter-token-000000000000000000001";
    let dead_flutter = "dead-flutter-token-000000000000000000002";
    let web_a = "web-token-user-a-0000000000000000000003";
    let web_b = "web-token-user-b-0000000000000000000004";

    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform) VALUES
         ('ntf-user-a', {live_flutter}, 'flutter'),
         ('ntf-user-a', {web_a}, 'web'),
         ('ntf-user-b', {dead_flutter}, 'flutter'),
         ('ntf-user-b', {web_b}, 'web')"
    )
    .insert()
    .await?;

    let now = laravel::now().timestamp();
    let old_ts = laravel::now().minus(20.minutes()).timestamp();
    let id_a = "00000000-0000-4000-8000-00000000f401";
    let id_b = "00000000-0000-4000-8000-00000000f402";
    let id_old = "00000000-0000-4000-8000-00000000f403";
    let app_payload = json!({
        "target_platform": "flutter",
        "version": "1.4.0",
        "build_number": 9,
        "release_platform": "android"
    });

    db::query!(
        "INSERT INTO notifications (id, recipient_auth_user_id, module, event_type, title, body, entity_id, payload, created_at) VALUES
         ({id_a}::uuid, 'ntf-user-a', 'app_update', 'app_release_published', 'Update v1.4.0', 'Ketuk untuk update', 'rel-9', {app_payload}, {now}),
         ({id_b}::uuid, 'ntf-user-b', 'app_update', 'app_release_published', 'Update v1.4.0', 'Ketuk untuk update', 'rel-9', {app_payload}, {now}),
         ({id_old}::uuid, 'ntf-user-a', 'finance', 'tx', 'Lama', 'Sudah lewat window', null, null, {old_ts})"
    )
    .insert()
    .await?;

    let http = client::fake()
        .with("oauth2.googleapis.com/token", |request: &client::Request| {
            let data = request.data();
            let assertion = data["assertion"].as_str().unwrap_or("");
            let parts: Vec<&str> = assertion.split('.').collect();
            if parts.len() != 3 {
                return client::response().status(400).body("bad assertion parts");
            }
            let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
            let b64_std = base64::engine::general_purpose::STANDARD;
            let claims_bytes = b64.decode(parts[1]).unwrap_or_default();
            let claims: Value = serde_json::from_slice(&claims_bytes).unwrap_or(Value::Null);
            let sig_bytes = b64.decode(parts[2]).unwrap_or_default();
            let pub_der = b64_std.decode(TEST_PUB_PKCS1_B64).expect("pub key");
            let signing_input = format!("{}.{}", parts[0], parts[1]);
            let verifier = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &pub_der);
            if verifier.verify(signing_input.as_bytes(), &sig_bytes).is_err() {
                return client::response().status(401).body("invalid rs256 signature");
            }
            if claims["iss"] != "fcm-test@ekalliptus-test.iam.gserviceaccount.com"
                || claims["aud"] != "https://oauth2.googleapis.com/token"
                || claims["scope"] != "https://www.googleapis.com/auth/firebase.messaging"
            {
                return client::response().status(400).body("unexpected claims");
            }
            client::response().json(json!({ "access_token": "ya29.test-fcm", "expires_in": 3600 }))
        })
        .with(
            "fcm.googleapis.com/v1/projects/ekalliptus-test/messages:send",
            |request: &client::Request| {
                if !request.has_header("authorization", "Bearer ya29.test-fcm") {
                    return client::response().status(401).body("missing bearer");
                }
                let data = request.data();
                let token = data["message"]["token"].as_str().unwrap_or("");
                if token == "dead-flutter-token-000000000000000000002" {
                    client::response()
                        .status(404)
                        .json(json!({ "error": { "status": "NOT_FOUND", "message": "UNREGISTERED" } }))
                } else {
                    client::response().json(json!({ "name": "projects/ekalliptus-test/messages/1" }))
                }
            },
        );

    let summary = app::actions::notifications::dispatch_pending().await;
    assert_eq!(summary.claimed, 2);
    assert_eq!(summary.sent, 1);
    assert_eq!(summary.failed, 0);
    assert_eq!(summary.dead_tokens_removed, 1);

    let pushed_old = db::query!("SELECT pushed_at IS NOT NULL FROM notifications WHERE id = {id_old}::uuid")
        .scalar::<bool>()
        .await?;
    assert_eq!(pushed_old, Some(false));
    let pushed_new = db::query!("SELECT pushed_at IS NOT NULL FROM notifications WHERE id = {id_a}::uuid")
        .scalar::<bool>()
        .await?;
    assert_eq!(pushed_new, Some(true));

    // Dead flutter token deleted; live flutter + both web tokens preserved.
    let remaining_tokens: Vec<String> = db::query!("SELECT token FROM device_tokens ORDER BY token ASC")
        .select_as::<String>()
        .await?;
    assert_eq!(remaining_tokens, vec![live_flutter, web_a, web_b]);

    http.assert_sent(|req| {
        req.url().ends_with("/messages:send")
            && req.data()["message"]["token"] == live_flutter
            && req.data()["message"]["data"]["version"] == "1.4.0"
            && req.data()["message"]["data"]["build_number"] == "9"
            && req.data()["message"]["data"]["release_platform"] == "android"
            && req.data()["message"]["webpush"]["fcm_options"]["link"] == "https://my.ekalliptus.com"
    });
    http.assert_not_sent(|req| req.data()["message"]["token"] == web_a || req.data()["message"]["token"] == web_b);
    Ok(())
}

#[laravel::test(app = with_fcm_sessions)]
async fn public_order_pushes_only_to_owner_without_contact_details(app: Application) -> laravel::Result<()> {
    seed_employees().await?;
    db::query!("UPDATE roles SET code = 'owner' WHERE code = 'finance'")
        .update()
        .await?;
    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform) VALUES
        ('ntf-user-a', 'owner-phone', 'flutter'), ('ntf-user-a', 'owner-browser', 'web'),
        ('ntf-user-b', 'staff-token', 'web')"
    )
    .insert()
    .await?;
    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({"access_token":"test-token", "expires_in":3600}),
        )
        .with(
            "fcm.googleapis.com/v1/projects/ekalliptus-test/messages:send",
            json!({"name":"mock-message"}),
        );
    app.post("/api/public/site/order")
        .header("origin", "https://ekalliptus.com")
        .json(json!({"service_type":"mobile", "customer_name":"Private Name", "whatsapp":"08123456789", "description":"Private project details"}))
        .await.assert_ok();
    for token in ["owner-phone", "owner-browser"] {
        http.assert_sent(|req| {
            let body = req.data();
            body["message"]["token"] == token
                && body["message"]["data"]["event_type"] == "website_order_created"
                && !body.to_string().contains("Private")
                && !body.to_string().contains("8123456789")
        });
    }
    http.assert_not_sent(|req| req.data()["message"]["token"] == "staff-token");
    Ok(())
}

#[laravel::test(app = with_mw_fcm_sessions)]
async fn post_mutation_middleware_auto_dispatches_fcm_when_configured(app: Application) -> laravel::Result<()> {
    let (tok_a, _) = seed_employees().await?;

    // Give Finance `finance:approve` so direct posted tx creation passes, and Staff `finance:view` for notifications.
    db::query!("INSERT INTO permissions (module, action) VALUES ('finance', 'approve') ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT {ROLE_FINANCE}::uuid, id FROM permissions WHERE module = 'finance' AND action = 'approve'
         ON CONFLICT DO NOTHING"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT {ROLE_STAFF}::uuid, id FROM permissions WHERE module = 'finance' AND action = 'view'
         ON CONFLICT DO NOTHING"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance) VALUES ({ACC_FIN}::uuid, 'Kas Push', 'cash', 100000)"
    )
    .insert()
    .await?;
    let peer_web_token = "peer-web-token-00000000000000000000000009";
    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform) VALUES ('ntf-user-b', {peer_web_token}, 'web')"
    )
    .insert()
    .await?;

    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "ya29.mw-fcm", "expires_in": 3600 }),
        )
        .with(
            "fcm.googleapis.com/v1/projects/ekalliptus-test/messages:send",
            json!({ "name": "projects/ekalliptus-test/messages/mw1" }),
        );

    app.post("/api/finance/transactions")
        .token(&tok_a)
        .json(json!({
            "account_id": ACC_FIN,
            "type": "income",
            "amount": 50000,
            "description": "Uji auto push"
        }))
        .await
        .assert_created();

    let pushed = db::query!(
        "SELECT pushed_at IS NOT NULL FROM notifications WHERE recipient_auth_user_id = 'ntf-user-b' LIMIT 1"
    )
    .scalar::<bool>()
    .await?;
    assert_eq!(pushed, Some(true));

    http.assert_sent(|req| {
        req.url().ends_with("/messages:send")
            && req.data()["message"]["token"] == peer_web_token
            && req.data()["message"]["data"]["module"] == "finance"
            && req.data()["message"]["data"]["event_type"] == "transaction_recorded"
    });
    Ok(())
}
