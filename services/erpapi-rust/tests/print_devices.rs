mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use ring::digest::{SHA256, digest};
use serde_json::json;

const DEVICES: &str = "/api/print/devices";
const ACTOR: &str = "00000000-0000-4000-8000-000000000092";
const MISSING_DEVICE: &str = "11111111-1111-4111-8111-111111111999";

async fn device_user(role_code: &str, actions: &[&str]) -> laravel::Result<String> {
    let role_name = if role_code == "owner" { "Owner" } else { "Staff" };
    db::query!("INSERT INTO roles (code, name) VALUES ({role_code}, {role_name}) ON CONFLICT (code) DO NOTHING")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
         SELECT {ACTOR}::uuid, id, 'printer-op', 'EK-DEV', 'Printer Operator', 'printer-op@example.test'
         FROM roles WHERE code = {role_code}"
    )
    .insert()
    .await?;

    for &action in actions {
        db::query!("INSERT INTO permissions (module, action) VALUES ('printer', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT r.id, p.id FROM roles r, permissions p
             WHERE r.code = {role_code} AND p.module = 'printer' AND p.action = {action}
             ON CONFLICT DO NOTHING"
        )
        .insert()
        .await?;
    }

    Ok(support::session_token("printer-op").await)
}

fn sha256_hex(raw: &str) -> String {
    let hash = digest(&SHA256, raw.trim().as_bytes());
    let mut out = String::with_capacity(64);
    for byte in hash.as_ref() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[laravel::test(app = support::with_sessions)]
async fn get_devices_orders_by_created_at_desc_and_gates_pairing_secrets(app: Application) -> laravel::Result<()> {
    app.get(DEVICES).await.assert_unauthorized();

    db::query!("INSERT INTO roles (code, name) VALUES ('viewer_none', 'NoPerm')")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO employees (role_id, auth_user_id, employee_code, full_name, email)
         SELECT id, 'no-perm', 'EK-NOP', 'No Perm', 'noperm@example.test' FROM roles WHERE code = 'viewer_none'"
    )
    .insert()
    .await?;
    let no_perm_token = support::session_token("no-perm").await;
    app.get(DEVICES)
        .token(&no_perm_token)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:view",
            "role": "viewer_none",
        }));

    app.freeze_time();
    let now = laravel::now().timestamp();
    let older_hb = now.checked_sub(5.minutes()).expect("valid ts");
    let recent_qr = now.checked_sub(10.seconds()).expect("valid ts");
    let older_created = now.checked_sub(2.hours()).expect("valid ts");
    let newer_created = now.checked_sub(5.minutes()).expect("valid ts");

    db::query!(
        "INSERT INTO print_devices (id, device_name, host, model, agent_token_hash, is_active, last_heartbeat_at, openwa_status, openwa_qr_code, openwa_link_code, openwa_qr_updated_at, pending_command, pending_command_payload, created_at, updated_at)
         VALUES
         ('11111111-1111-4111-8111-111111111101'::uuid, 'Older QR', '192.168.1.10', 'HP 580', 'secret-hash-1', true, {older_hb}, 'qr_required', '2@qr-payload', 'ABCD-1234', {recent_qr}, 'pair_link_code', '{{\"phone\":\"628111\"}}'::jsonb, {older_created}, {older_created}),
         ('11111111-1111-4111-8111-111111111102'::uuid, 'Newer Connected', '192.168.1.11', 'HP 583', 'secret-hash-2', true, {older_hb}, 'connected', '2@stale-qr', '9999-0000', {recent_qr}, null, '{{}}'::jsonb, {newer_created}, {newer_created})"
    )
    .insert()
    .await?;

    let token = device_user("staff", &["view", "update"]).await?;

    let res = app.get(DEVICES).token(&token).header("x-platform", "web").await;
    res.assert_ok().assert_json_count_at("devices", 2).assert_json(json!({
        "devices": [
            {
                "id": "11111111-1111-4111-8111-111111111102",
                "device_name": "Newer Connected",
                "is_online": true,
                "openwa_status": "connected",
                "openwa_qr_code": null,
                "openwa_link_code": null,
                "openwa_qr_updated_at": null,
            },
            {
                "id": "11111111-1111-4111-8111-111111111101",
                "device_name": "Older QR",
                "is_online": true,
                "openwa_status": "qr_required",
                "openwa_qr_code": "2@qr-payload",
                "openwa_link_code": "ABCD-1234",
            }
        ]
    }));
    res.assert_json_missing_path("devices.0.agent_token_hash")
        .assert_json_missing_path("devices.0.pending_command_payload")
        .assert_json_missing_path("devices.1.agent_token_hash")
        .assert_json_missing_path("devices.1.pending_command_payload");
    assert!(res.json()["devices"][1]["openwa_qr_updated_at"].is_string());

    // Flutter also receives pairing codes when the caller has update permission.
    let flutter_res = app.get(DEVICES).token(&token).header("x-platform", "flutter").await;
    flutter_res.assert_ok().assert_json(json!({
        "devices": [
            { "id": "11111111-1111-4111-8111-111111111102" },
            {
                "id": "11111111-1111-4111-8111-111111111101",
                "openwa_qr_code": "2@qr-payload",
                "openwa_link_code": "ABCD-1234",
            }
        ]
    }));
    assert!(flutter_res.json()["devices"][1]["openwa_qr_updated_at"].is_string());

    // View-only web user must not receive pairing codes.
    db::query!("DELETE FROM role_permissions").delete().await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT r.id, p.id FROM roles r, permissions p
         WHERE r.code = 'staff' AND p.module = 'printer' AND p.action = 'view'"
    )
    .insert()
    .await?;
    app.get(DEVICES)
        .token(&token)
        .header("x-platform", "web")
        .await
        .assert_ok()
        .assert_json(json!({
            "devices": [
                { "id": "11111111-1111-4111-8111-111111111102" },
                {
                    "id": "11111111-1111-4111-8111-111111111101",
                    "openwa_qr_code": null,
                    "openwa_link_code": null,
                    "openwa_qr_updated_at": null,
                }
            ]
        }));

    // Owner web user gets pairing codes when QR is fresh, then expires after 95 seconds, then offline after 8 hours.
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES ('22222222-2222-4222-8222-222222222222'::uuid, 'owner', 'Owner')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO employees (role_id, auth_user_id, employee_code, full_name, email)
         VALUES ('22222222-2222-4222-8222-222222222222'::uuid, 'owner-op', 'EK-OWN', 'Owner', 'owner@example.test')"
    )
    .insert()
    .await?;
    let owner_token = support::session_token("owner-op").await;

    app.get(DEVICES)
        .token(&owner_token)
        .header("x-platform", "web")
        .await
        .assert_ok()
        .assert_json(json!({
            "devices": [
                { "id": "11111111-1111-4111-8111-111111111102" },
                {
                    "id": "11111111-1111-4111-8111-111111111101",
                    "is_online": true,
                    "openwa_qr_code": "2@qr-payload",
                }
            ]
        }));

    app.travel(95.seconds());
    app.get(DEVICES)
        .token(&owner_token)
        .header("x-platform", "web")
        .await
        .assert_ok()
        .assert_json(json!({
            "devices": [
                { "id": "11111111-1111-4111-8111-111111111102", "is_online": true },
                {
                    "id": "11111111-1111-4111-8111-111111111101",
                    "is_online": true,
                    "openwa_qr_code": null,
                    "openwa_link_code": null,
                    "openwa_qr_updated_at": null,
                }
            ]
        }));

    app.travel(8.hours());
    let owner_token = support::session_token("owner-op").await;
    app.get(DEVICES)
        .token(&owner_token)
        .header("x-platform", "web")
        .await
        .assert_ok()
        .assert_json(json!({
            "devices": [
                { "id": "11111111-1111-4111-8111-111111111102", "is_online": false },
                {
                    "id": "11111111-1111-4111-8111-111111111101",
                    "is_online": false,
                    "openwa_qr_code": null,
                }
            ]
        }));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn post_devices_requires_create_validates_and_audits(app: Application) -> laravel::Result<()> {
    let body = json!({ "device_name": "Kasir Depan" });
    app.post(DEVICES).json(body.clone()).await.assert_unauthorized();

    let view_only = device_user("staff", &["view"]).await?;
    app.post(DEVICES)
        .token(&view_only)
        .json(body)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:create",
            "role": "staff",
        }));

    db::query!(
        "INSERT INTO permissions (module, action) VALUES ('printer', 'create');
         INSERT INTO role_permissions (role_id, permission_id)
         SELECT r.id, p.id FROM roles r, permissions p
         WHERE r.code = 'staff' AND p.module = 'printer' AND p.action = 'create'"
    )
    .unprepared()
    .await?;

    // Invalid payloads must return 400 and never write.
    let non_object = app.post(DEVICES).token(&view_only).json(json!(["bad"])).await;
    non_object.assert_bad_request();
    assert!(non_object.json()["error"]["formErrors"][0].is_string());

    for (field, bad_body) in [
        ("device_name", json!({ "device_name": " A " })),
        ("device_name", json!({ "device_name": "x".repeat(121) })),
        (
            "host",
            json!({ "device_name": "Valid Printer", "host": "h".repeat(121) }),
        ),
        (
            "mdns_host",
            json!({ "device_name": "Valid Printer", "mdns_host": "m".repeat(161) }),
        ),
        ("model", json!({ "device_name": "Valid Printer", "model": 123 })),
    ] {
        let resp = app.post(DEVICES).token(&view_only).json(bad_body).await;
        resp.assert_bad_request();
        assert!(resp.json()["error"]["fieldErrors"][field][0].is_string());
    }
    app.assert_database_count("print_devices", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    app.assert_database_count("erp_events", 0).await;

    // Happy path with trimmed device_name and default model.
    let created = app
        .post(DEVICES)
        .token(&view_only)
        .header("x-platform", "flutter")
        .json(json!({
            "device_name": "  Printer Toko Utama  ",
            "host": " 192.168.1.55 ",
            "mdns_host": null,
            "model": null,
        }))
        .await;
    created
        .assert_created()
        .assert_json(json!({
            "device": {
                "device_name": "Printer Toko Utama",
                "host": "192.168.1.55",
                "mdns_host": null,
                "model": "HP Smart Tank 580-590 series",
                "is_active": true,
                "is_online": false,
                "dry_run_mode": false,
                "created_by": ACTOR,
            }
        }))
        .assert_json_missing_path("device.agent_token_hash")
        .assert_json_missing_path("device.pending_command_payload");

    let json = created.json();
    let device_id = json["device"]["id"].as_str().expect("id string");
    let raw_token = json["agent_token"].as_str().expect("agent_token string");
    assert!(raw_token.starts_with("ekp_"));
    assert_eq!(raw_token.len(), 68);

    let stored_hash = db::query!("SELECT agent_token_hash FROM print_devices WHERE id = {device_id}::uuid")
        .scalar::<String>()
        .await?
        .expect("device exists");
    assert_eq!(stored_hash, sha256_hex(raw_token));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "flutter",
            "module": "printer",
            "action": "register_device",
            "entity_id": device_id,
            "after_data": {
                "device_name": "Printer Toko Utama",
                "host": "192.168.1.55",
                "mdns_host": null,
                "model": "HP Smart Tank 580-590 series",
            }
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "device_registered",
            "payload": {
                "device_id": device_id,
                "device_name": "Printer Toko Utama",
            }
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn post_devices_rolls_back_when_audit_fails(app: Application) -> laravel::Result<()> {
    let token = device_user("staff", &["create"]).await?;
    db::query!("ALTER TABLE audit_logs ADD CONSTRAINT reject_register_device CHECK (action <> 'register_device')")
        .unprepared()
        .await?;

    app.post(DEVICES)
        .token(&token)
        .json(json!({ "device_name": "Rollback Test" }))
        .await
        .assert_internal_server_error();

    app.assert_database_count("print_devices", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    app.assert_database_count("erp_events", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn rotate_token_validates_id_reactivates_and_rotates(app: Application) -> laravel::Result<()> {
    let rotate_missing = format!("{DEVICES}/{MISSING_DEVICE}/rotate-token");
    app.post(&rotate_missing).await.assert_unauthorized();

    let token = device_user("staff", &["view"]).await?;
    app.post(&rotate_missing)
        .token(&token)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:update",
            "role": "staff",
        }));

    db::query!(
        "INSERT INTO permissions (module, action) VALUES ('printer', 'update');
         INSERT INTO role_permissions (role_id, permission_id)
         SELECT r.id, p.id FROM roles r, permissions p
         WHERE r.code = 'staff' AND p.module = 'printer' AND p.action = 'update'"
    )
    .unprepared()
    .await?;

    for bad_id in ["not-a-uuid", "11111111111141118111111111111999"] {
        app.post(format!("{DEVICES}/{bad_id}/rotate-token"))
            .token(&token)
            .await
            .assert_bad_request()
            .assert_exact_json(json!({ "error": "ID perangkat printer tidak valid." }));
    }

    app.post(&rotate_missing)
        .token(&token)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Perangkat printer tidak ditemukan." }));
    app.assert_database_count("audit_logs", 0).await;

    let device_id = "11111111-1111-4111-8111-111111111201";
    db::query!(
        "INSERT INTO print_devices (id, device_name, agent_token_hash, is_active)
         VALUES ({device_id}::uuid, 'Printer Cadangan', 'old-hash-value', false)"
    )
    .insert()
    .await?;

    let rotated = app
        .post(format!("{DEVICES}/{device_id}/rotate-token"))
        .token(&token)
        .await;
    rotated
        .assert_ok()
        .assert_json(json!({
            "device": {
                "id": device_id,
                "device_name": "Printer Cadangan",
                "is_active": true,
            }
        }))
        .assert_json_missing_path("device.agent_token_hash");

    let raw_token = rotated.json()["agent_token"].as_str().expect("agent_token").to_owned();
    assert!(raw_token.starts_with("ekp_"));
    assert_eq!(raw_token.len(), 68);

    let stored_hash = db::query!("SELECT agent_token_hash FROM print_devices WHERE id = {device_id}::uuid")
        .scalar::<String>()
        .await?
        .expect("exists");
    assert_ne!(stored_hash, "old-hash-value");
    assert_eq!(stored_hash, sha256_hex(&raw_token));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "web",
            "module": "printer",
            "action": "rotate_device_token",
            "entity_id": device_id,
            "after_data": { "device_name": "Printer Cadangan", "rotated": true },
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "device_token_rotated",
            "payload": { "device_id": device_id },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn patch_device_validates_partial_updates_and_audits_before_after(app: Application) -> laravel::Result<()> {
    let missing_path = format!("{DEVICES}/{MISSING_DEVICE}");
    app.patch(&missing_path).json(json!({})).await.assert_unauthorized();

    let token = device_user("staff", &["view"]).await?;
    app.patch(&missing_path)
        .token(&token)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:update",
            "role": "staff",
        }));

    db::query!(
        "INSERT INTO permissions (module, action) VALUES ('printer', 'update');
         INSERT INTO role_permissions (role_id, permission_id)
         SELECT r.id, p.id FROM roles r, permissions p
         WHERE r.code = 'staff' AND p.module = 'printer' AND p.action = 'update'"
    )
    .unprepared()
    .await?;

    app.patch(format!("{DEVICES}/invalid-id"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID perangkat printer tidak valid." }));

    for (field, bad_body) in [
        ("device_name", json!({ "device_name": null })),
        ("device_name", json!({ "device_name": "X" })),
        ("model", json!({ "model": null })),
        ("is_active", json!({ "is_active": "yes" })),
        ("dry_run_mode", json!({ "dry_run_mode": 1 })),
    ] {
        let resp = app.patch(&missing_path).token(&token).json(bad_body).await;
        resp.assert_bad_request();
        assert!(resp.json()["error"]["fieldErrors"][field][0].is_string());
    }

    app.patch(&missing_path)
        .token(&token)
        .json(json!({ "device_name": "Missing" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Perangkat printer tidak ditemukan." }));

    let device_id = "11111111-1111-4111-8111-111111111301";
    db::query!(
        "INSERT INTO print_devices (id, device_name, host, mdns_host, model, agent_token_hash, is_active, dry_run_mode)
         VALUES ({device_id}::uuid, 'Printer Lama', '192.168.0.10', 'hp-580.local', 'HP Smart Tank 583', 'hash', true, false)"
    )
    .insert()
    .await?;

    let patched = app
        .patch(format!("{DEVICES}/{device_id}"))
        .token(&token)
        .json(json!({
            "device_name": "  Printer Baru  ",
            "host": "   ",
            "mdns_host": null,
            "is_active": false,
            "dry_run_mode": true,
        }))
        .await;
    patched
        .assert_ok()
        .assert_json(json!({
            "device": {
                "id": device_id,
                "device_name": "Printer Baru",
                "host": null,
                "mdns_host": null,
                "model": "HP Smart Tank 583",
                "is_active": false,
                "dry_run_mode": true,
            }
        }))
        .assert_json_missing_path("device.agent_token_hash");

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "web",
            "module": "printer",
            "action": "update_device",
            "entity_id": device_id,
            "before_data": {
                "device_name": "Printer Lama",
                "host": "192.168.0.10",
                "mdns_host": "hp-580.local",
                "model": "HP Smart Tank 583",
                "is_active": true,
                "dry_run_mode": false,
            },
            "after_data": {
                "device_name": "Printer Baru",
                "host": null,
                "mdns_host": null,
                "model": "HP Smart Tank 583",
                "is_active": false,
                "dry_run_mode": true,
            },
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "device_updated",
            "payload": {
                "device_id": device_id,
                "device_name": "Printer Baru",
                "dry_run_mode": true,
                "is_active": false,
            },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn delete_device_detaches_jobs_and_outbox_before_deleting(app: Application) -> laravel::Result<()> {
    let missing_path = format!("{DEVICES}/{MISSING_DEVICE}");
    app.delete(&missing_path).await.assert_unauthorized();

    let token = device_user("staff", &["view"]).await?;
    app.delete(&missing_path)
        .token(&token)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:delete",
            "role": "staff",
        }));

    db::query!(
        "INSERT INTO permissions (module, action) VALUES ('printer', 'delete');
         INSERT INTO role_permissions (role_id, permission_id)
         SELECT r.id, p.id FROM roles r, permissions p
         WHERE r.code = 'staff' AND p.module = 'printer' AND p.action = 'delete'"
    )
    .unprepared()
    .await?;

    app.delete(format!("{DEVICES}/bad-uuid"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID perangkat printer tidak valid." }));

    app.delete(&missing_path)
        .token(&token)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Perangkat printer tidak ditemukan." }));

    let device_id = "11111111-1111-4111-8111-111111111401";
    let job_id = "11111111-1111-4111-8111-111111111402";
    let outbox_id = "11111111-1111-4111-8111-111111111403";

    db::query!(
        "INSERT INTO print_devices (id, device_name, host, mdns_host, agent_token_hash)
         VALUES ({device_id}::uuid, 'Printer Hapus', '10.0.0.5', 'hapus.local', 'hash-del')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO print_jobs (id, job_code, device_id, file_name, file_mime, file_size_bytes, file_object_key)
         VALUES ({job_id}::uuid, 'PRT-20261203-DEL1', {device_id}::uuid, 'doc.pdf', 'application/pdf', 1024, 'print-jobs/doc.pdf')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO print_wa_outbox (id, job_id, device_id, wa_chat_id, kind, message_text)
         VALUES ({outbox_id}::uuid, {job_id}::uuid, {device_id}::uuid, '628123@c.us', 'received', 'OK')"
    )
    .insert()
    .await?;

    app.delete(format!("{DEVICES}/{device_id}"))
        .token(&token)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "id": device_id }));

    app.assert_database_missing("print_devices", json!({ "id": device_id }))
        .await;
    app.assert_database_has("print_jobs", json!({ "id": job_id, "device_id": null }))
        .await;
    app.assert_database_has("print_wa_outbox", json!({ "id": outbox_id, "device_id": null }))
        .await;
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "web",
            "module": "printer",
            "action": "delete_device",
            "entity_id": device_id,
            "before_data": {
                "device_name": "Printer Hapus",
                "host": "10.0.0.5",
                "mdns_host": "hapus.local",
            },
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "device_deleted",
            "payload": {
                "device_id": device_id,
                "device_name": "Printer Hapus",
            },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn whatsapp_command_validates_web_only_phone_and_queues_command(app: Application) -> laravel::Result<()> {
    let missing_wa = format!("{DEVICES}/{MISSING_DEVICE}/whatsapp");
    app.post(&missing_wa)
        .json(json!({ "action": "connect_qr" }))
        .await
        .assert_unauthorized();

    let token = device_user("staff", &["view"]).await?;
    app.post(&missing_wa)
        .token(&token)
        .json(json!({ "action": "connect_qr" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:update",
            "role": "staff",
        }));

    db::query!(
        "INSERT INTO permissions (module, action) VALUES ('printer', 'update');
         INSERT INTO role_permissions (role_id, permission_id)
         SELECT r.id, p.id FROM roles r, permissions p
         WHERE r.code = 'staff' AND p.module = 'printer' AND p.action = 'update'"
    )
    .unprepared()
    .await?;

    // Invalid UUID is checked before platform.
    app.post(format!("{DEVICES}/invalid/whatsapp"))
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({ "action": "connect_qr" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID perangkat printer tidak valid." }));

    // Flutter now has full WhatsApp control parity (missing device -> 404 instead of 403).
    app.post(&missing_wa)
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({ "action": "connect_qr" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({
            "error": "Perangkat printer tidak ditemukan.",
        }));

    // Invalid action / phone length.
    let bad_action = app
        .post(&missing_wa)
        .token(&token)
        .json(json!({ "action": "restart" }))
        .await;
    bad_action.assert_bad_request();
    assert!(bad_action.json()["error"]["fieldErrors"]["action"][0].is_string());

    let bad_phone_len = app
        .post(&missing_wa)
        .token(&token)
        .json(json!({ "action": "pair_link_code", "phone": "1".repeat(25) }))
        .await;
    bad_phone_len.assert_bad_request();
    assert!(bad_phone_len.json()["error"]["fieldErrors"]["phone"][0].is_string());

    // pair_link_code requires 10..=16 digits -> formErrors.
    for short_phone in [json!(null), json!(""), json!("08123")] {
        app.post(&missing_wa)
            .token(&token)
            .json(json!({ "action": "pair_link_code", "phone": short_phone }))
            .await
            .assert_bad_request()
            .assert_exact_json(json!({
                "error": {
                    "formErrors": ["Nomor WhatsApp wajib diisi (10-16 digit, format 628xxx)."],
                    "fieldErrors": {},
                }
            }));
    }

    app.post(&missing_wa)
        .token(&token)
        .json(json!({ "action": "connect_qr" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Perangkat printer tidak ditemukan." }));

    let device_id = "11111111-1111-4111-8111-111111111501";
    db::query!(
        "INSERT INTO print_devices (id, device_name, agent_token_hash, last_heartbeat_at, openwa_status, openwa_qr_code, openwa_link_code, openwa_qr_updated_at, last_command_result)
         VALUES ({device_id}::uuid, 'Printer WA', 'hash-wa', now(), 'qr_required', '2@old-qr', 'OLD-CODE', now(), 'prev ok')"
    )
    .insert()
    .await?;

    let paired = app
        .post(format!("{DEVICES}/{device_id}/whatsapp"))
        .token(&token)
        .json(json!({ "action": "pair_link_code", "phone": "+62 819-9990-0306" }))
        .await;
    paired
        .assert_ok()
        .assert_json(json!({
            "device": {
                "id": device_id,
                "pending_command": "pair_link_code",
                "last_command_result": null,
                "openwa_qr_code": null,
                "openwa_link_code": null,
                "openwa_qr_updated_at": null,
            },
            "queued_command": "pair_link_code",
        }))
        .assert_json_missing_path("device.agent_token_hash")
        .assert_json_missing_path("device.pending_command_payload");

    let stored_payload =
        db::query!("SELECT pending_command_payload::text FROM print_devices WHERE id = {device_id}::uuid")
            .scalar::<String>()
            .await?
            .expect("exists");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stored_payload)?,
        json!({ "phone": "6281999900306" })
    );

    // Non-pair action ignores phone and stores empty payload object.
    app.post(format!("{DEVICES}/{device_id}/whatsapp"))
        .token(&token)
        .json(json!({ "action": "connect_qr", "phone": "+62 819-9990-0306" }))
        .await
        .assert_ok()
        .assert_json(json!({
            "device": { "pending_command": "connect_qr" },
            "queued_command": "connect_qr",
        }));

    let qr_payload = db::query!("SELECT pending_command_payload::text FROM print_devices WHERE id = {device_id}::uuid")
        .scalar::<String>()
        .await?
        .expect("exists");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&qr_payload)?, json!({}));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "web",
            "module": "printer",
            "action": "device_whatsapp_command",
            "entity_id": device_id,
            "after_data": {
                "device_name": "Printer WA",
                "command": "connect_qr",
            },
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "device_whatsapp_command",
            "payload": {
                "device_id": device_id,
                "command": "connect_qr",
            },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn wifi_commands_validate_encrypt_credentials_and_mask_audit_and_response(
    app: Application,
) -> laravel::Result<()> {
    let wifi_path = format!("{DEVICES}/{MISSING_DEVICE}/wifi");
    app.post(&wifi_path)
        .json(json!({ "action": "scan_wifi" }))
        .await
        .assert_unauthorized();

    db::query!("INSERT INTO roles (code, name) VALUES ('wifi_viewer', 'WifiViewer')")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO employees (role_id, auth_user_id, employee_code, full_name, email)
         SELECT id, 'wifi-view', 'EK-WVW', 'Wifi Viewer', 'wifiview@example.test' FROM roles WHERE code = 'wifi_viewer'"
    )
    .insert()
    .await?;
    let viewer_tok = support::session_token("wifi-view").await;
    app.post(&wifi_path)
        .token(&viewer_tok)
        .json(json!({ "action": "scan_wifi" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:update",
            "role": "wifi_viewer",
        }));

    let token = device_user("owner", &["update"]).await?;

    app.post(format!("{DEVICES}/not-a-uuid/wifi"))
        .token(&token)
        .json(json!({ "action": "scan_wifi" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID perangkat printer tidak valid." }));

    app.post(&wifi_path)
        .token(&token)
        .json(json!({ "action": "scan_wifi" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Perangkat printer tidak ditemukan." }));

    let device_id = "11111111-1111-4111-8111-111111111601";
    db::query!(
        "INSERT INTO print_devices (id, device_name, agent_token_hash, last_heartbeat_at, last_command_result)
         VALUES ({device_id}::uuid, 'Printer USB', 'hash-usb', now(), 'old result')"
    )
    .insert()
    .await?;

    for (field, body) in [
        ("action", json!({ "action": "reboot" })),
        ("ssid", json!({ "action": "configure_wifi", "ssid": "   " })),
        ("ssid", json!({ "action": "configure_wifi", "ssid": "x".repeat(33) })),
        (
            "password",
            json!({ "action": "configure_wifi", "ssid": "Toko24", "password": "short" }),
        ),
        (
            "printer_pin",
            json!({ "action": "configure_wifi", "ssid": "Toko24", "password": "Password2026", "printer_pin": "123" }),
        ),
    ] {
        let bad = app
            .post(format!("{DEVICES}/{device_id}/wifi"))
            .token(&token)
            .json(body)
            .await;
        bad.assert_bad_request();
        assert!(
            bad.json()["error"]["fieldErrors"][field][0].is_string(),
            "missing fieldErrors.{field}: {}",
            bad.json()
        );
    }

    let scan = app
        .post(format!("{DEVICES}/{device_id}/wifi"))
        .token(&token)
        .json(json!({ "action": "scan_wifi" }))
        .await;
    scan.assert_ok()
        .assert_json(json!({
            "device": {
                "id": device_id,
                "pending_command": "scan_wifi",
                "last_command_result": null,
            },
            "queued_command": "scan_wifi",
        }))
        .assert_json_missing_path("device.pending_command_payload");

    let secret_pw = "RahasiaWifi2026";
    let secret_pin = "87654321";
    let configured = app
        .post(format!("{DEVICES}/{device_id}/wifi"))
        .token(&token)
        .json(json!({
            "action": "configure_wifi",
            "ssid": "  Kalliptus-2.4G  ",
            "password": secret_pw,
            "printer_pin": secret_pin,
            "security_mode": "wpa2"
        }))
        .await;
    configured
        .assert_ok()
        .assert_json(json!({
            "device": {
                "id": device_id,
                "pending_command": "configure_wifi",
                "last_command_result": null,
            },
            "queued_command": "configure_wifi",
        }))
        .assert_json_missing_path("device.pending_command_payload");

    let configured_text = configured.json().to_string();
    assert!(!configured_text.contains(secret_pw));
    assert!(!configured_text.contains(secret_pin));

    let stored_payload =
        db::query!("SELECT pending_command_payload::text FROM print_devices WHERE id = {device_id}::uuid")
            .scalar::<String>()
            .await?
            .expect("payload present");
    assert!(!stored_payload.contains(secret_pw));
    assert!(!stored_payload.contains(secret_pin));
    let stored_json: serde_json::Value = serde_json::from_str(&stored_payload)?;
    assert_eq!(stored_json["ssid"], "Kalliptus-2.4G");
    assert_eq!(stored_json["security_mode"], "wpa2");
    assert!(stored_json.get("password").is_none());
    assert!(stored_json.get("printer_pin").is_none());
    assert!(
        stored_json["password_enc"]
            .as_str()
            .is_some_and(|s| s.starts_with("v1:"))
    );
    assert!(
        stored_json["printer_pin_enc"]
            .as_str()
            .is_some_and(|s| s.starts_with("v1:"))
    );

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "web",
            "module": "printer",
            "action": "device_wifi_command",
            "entity_id": device_id,
            "after_data": {
                "device_name": "Printer USB",
                "command": "configure_wifi",
                "ssid": "Kalliptus-2.4G",
                "has_password": true,
                "has_printer_pin": true,
            },
        }),
    )
    .await;

    let audit_dump = db::query!(
        "SELECT COALESCE(string_agg(COALESCE(before_data::text, '') || COALESCE(after_data::text, ''), E'\n'), '')
         FROM audit_logs WHERE entity_id = {device_id}"
    )
    .scalar::<String>()
    .await?
    .unwrap_or_default();
    assert!(!audit_dump.contains(secret_pw));
    assert!(!audit_dump.contains(secret_pin));

    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "device_wifi_command",
            "payload": {
                "device_id": device_id,
                "command": "configure_wifi",
            },
        }),
    )
    .await;

    Ok(())
}
