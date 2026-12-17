mod support;

use app::models::print_device::hash_agent_token;
use laravel::db;
use laravel::testing::{TestResponse, prelude::*};
use laravel::time::ToSpan;
use serde_json::{Value, json};

const DEVICE: &str = "10000000-0000-4000-8000-000000000001";
const TOKEN: &str = "test-only-heartbeat-agent";
const HEARTBEAT: &str = "/api/print-agent/heartbeat";
const SYNC: &str = "/api/print-agent/sync";
const ACK: &str = "/api/print-agent/command/ack";

async fn device() -> laravel::Result<()> {
    let hash = hash_agent_token(TOKEN);
    db::query!(
        "INSERT INTO print_devices (id, device_name, host, model, agent_token_hash, dry_run_mode)
                VALUES ({DEVICE}::uuid, 'Bridge', 'printer.local', 'HP', {hash}, true)"
    )
    .insert()
    .await?;
    Ok(())
}

async fn post(app: &Application, path: &str, body: Value) -> TestResponse {
    app.post(path).header("X-Print-Agent-Token", TOKEN).json(body).await
}

#[laravel::test(app = support::with_database)]
async fn heartbeat_keeps_pairing_private_but_delivers_the_pending_command(app: Application) -> laravel::Result<()> {
    device().await?;
    app.freeze_time();
    let now = laravel::now().timestamp();
    let at = format!("{now:.3}");
    let payload = json!({"phone":"628100000000"});
    db::query!("UPDATE print_devices SET pending_command='pair_link_code', pending_command_payload={payload}, pending_command_at={now}").update().await?;

    let body = json!({"printer_host":" host ", "printer_model":" New HP ", "printer_state":" idle ",
        "printer_state_reasons":[" ready "], "ink_levels":[{"name":" Black ","color":" K ","level":80,"extra":true}],
        "capabilities":{"duplex":true}, "openwa_status":"qr_required", "openwa_qr_code":" qr-secret ", "openwa_link_code":" link-secret "});
    let response = post(&app, HEARTBEAT, body).await;
    response
        .assert_ok()
        .assert_json(json!({
            "ok":true,"server_time":at,"config":{"host":"host","dry_run_mode":true},
            "pending_command":{"command":"pair_link_code","payload":payload,"requested_at":at},
            "device":{"id":DEVICE,"model":"New HP","printer_state":"idle","is_online":true,"last_heartbeat_at":at,
            "printer_state_reasons":["ready"],"capabilities":{"duplex":true},"openwa_status":"qr_required",
            "openwa_qr_code":null,"openwa_link_code":null,"openwa_qr_updated_at":null}
        }))
        .assert_json_missing_path("device.agent_token_hash")
        .assert_json_missing_path("device.pending_command_payload");
    assert_eq!(
        response.json()["device"]["ink_levels"],
        json!([{"name":"Black","color":"K","level":80}])
    );
    app.assert_database_has(
        "print_devices",
        json!({"id":DEVICE,"openwa_qr_code":"qr-secret","openwa_link_code":"link-secret"}),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({"channel":"erp:printer","event_type":"device_status_changed","payload":{
        "device_id":DEVICE,"printer_state":"idle","openwa_status":"qr_required","has_qr":true}}),
    )
    .await;

    app.travel(1.minute());
    post(
        &app,
        SYNC,
        json!({"printer_state":"idle","printer_model":" ","openwa_status":"qr_required"}),
    )
    .await
    .assert_ok()
    .assert_json(
        json!({"has_active_work":true,"pending_command":{"payload":payload},"config":{"host":"host"},
            "device":{"model":"New HP","ink_levels":[],"printer_state_reasons":[],"capabilities":{"duplex":true},
                "openwa_qr_code":null,"openwa_link_code":null,"openwa_qr_updated_at":null}}),
    )
    .assert_json_missing_path("device.agent_token_hash")
    .assert_json_missing_path("device.pending_command_payload");
    let refreshed = db::query!("SELECT openwa_qr_updated_at FROM print_devices WHERE openwa_qr_code='qr-secret' AND openwa_link_code='link-secret'")
        .scalar::<laravel::time::Timestamp>().await?.expect("omission retains both codes");
    assert_eq!(refreshed.as_millisecond(), laravel::now().timestamp().as_millisecond());
    app.assert_database_count("erp_events", 1).await;

    post(
        &app,
        HEARTBEAT,
        json!({"printer_state":"idle","openwa_status":"qr_required","openwa_link_code":null}),
    )
    .await
    .assert_ok();
    app.assert_database_has(
        "print_devices",
        json!({"openwa_link_code":null,"openwa_qr_code":"qr-secret"}),
    )
    .await;
    app.assert_database_count("erp_events", 2).await;
    post(
        &app,
        HEARTBEAT,
        json!({"printer_state":"idle","openwa_status":"qr_required","openwa_qr_code":" "}),
    )
    .await
    .assert_ok();
    app.assert_database_has(
        "print_devices",
        json!({"openwa_qr_updated_at":null,"openwa_qr_code":null}),
    )
    .await;
    app.assert_database_count("erp_events", 3).await;
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn heartbeat_announces_recovery_and_status_changes_not_routine_telemetry(
    app: Application,
) -> laravel::Result<()> {
    device().await?;
    app.freeze_time();
    post(&app, HEARTBEAT, json!({})).await.assert_ok().assert_json(json!({"pending_command":null,"device":{"host":"printer.local","model":"HP","printer_state":"unknown","openwa_status":"disconnected"}}));
    app.assert_database_count("erp_events", 1).await;
    app.travel(15.minutes());
    post(
        &app,
        HEARTBEAT,
        json!({"capabilities":{"color":true},"ink_levels":[{"name":"K","level":null}]}),
    )
    .await
    .assert_ok();
    app.assert_database_count("erp_events", 1).await;
    app.travel(15.minutes().seconds(1));
    post(&app, HEARTBEAT, json!({})).await.assert_ok();
    app.assert_database_count("erp_events", 2).await;
    for (body, count) in [
        (json!({"printer_host":null}), 3),
        (json!({"printer_host":" "}), 4),
        (json!({"printer_model":"Changed"}), 5),
        (json!({"printer_state":"busy"}), 6),
        (
            json!({"printer_state":"busy","openwa_status":"qr_required","openwa_qr_code":"secret"}),
            7,
        ),
        (
            json!({"printer_state":"busy","openwa_status":"connected","openwa_qr_code":"ignored"}),
            8,
        ),
    ] {
        post(&app, HEARTBEAT, body).await.assert_ok();
        app.assert_database_count("erp_events", count).await;
    }
    app.assert_database_has(
        "print_devices",
        json!({"host":"","model":"Changed","openwa_qr_code":null,"openwa_qr_updated_at":null}),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn sync_gates_outbox_and_counts_only_work_available_to_this_device(app: Application) -> laravel::Result<()> {
    device().await?;
    db::query!("INSERT INTO print_wa_outbox (device_id,wa_chat_id,kind,message_text) VALUES ({DEVICE}::uuid,'chat','received','Ready')").insert().await?;
    let idle = post(&app, SYNC, json!({})).await;
    idle.assert_ok().assert_json(json!({"ok":true,"pending_command":null,"job":null,"download_url":null,"outbox_messages":[],"has_active_work":false}));
    assert!(idle.json().get("signal").is_some());
    for body in [json!({"wa_connected":true}), json!({"openwa_status":"connected"})] {
        post(&app, SYNC, body)
            .await
            .assert_ok()
            .assert_json_count_at("outbox_messages", 1)
            .assert_json(json!({"outbox_messages":[{"message_text":"Ready"}],"has_active_work":true}));
    }
    post(&app, SYNC, json!({"wa_connected":true,"include_outbox":false}))
        .await
        .assert_ok()
        .assert_json_count_at("outbox_messages", 0)
        .assert_json(json!({"has_active_work":false}));
    post(&app, SYNC, json!({"openwa_status":"qr_required"}))
        .await
        .assert_ok()
        .assert_json(json!({"has_active_work":true}));

    db::query!("INSERT INTO print_devices (device_name,agent_token_hash) VALUES ('Other','other-hash')")
        .insert()
        .await?;
    db::query!("INSERT INTO print_jobs (job_code,status,device_id,file_name,file_mime,file_size_bytes,file_object_key)
                SELECT 'sync-job','queued',id,'test.pdf','application/pdf',100,'print-jobs/test.pdf' FROM print_devices WHERE device_name='Other'").insert().await?;
    post(&app, SYNC, json!({}))
        .await
        .assert_ok()
        .assert_json(json!({"job":null,"has_active_work":false}));
    for status in ["pending_approval", "queued", "printing"] {
        db::query!("UPDATE print_jobs SET status={status},device_id=null")
            .update()
            .await?;
        post(&app, SYNC, json!({"include_job":false}))
            .await
            .assert_ok()
            .assert_json(json!({"job":null,"download_url":null,"has_active_work":true}));
        app.assert_database_has(
            "print_jobs",
            json!({"job_code":"sync-job","status":status,"device_id":null}),
        )
        .await;
    }
    db::query!("UPDATE print_jobs SET status='printed'").update().await?;
    post(&app, SYNC, json!({}))
        .await
        .assert_ok()
        .assert_json(json!({"has_active_work":false}));
    db::query!("UPDATE print_devices SET pending_command='connect_qr' WHERE id={DEVICE}::uuid")
        .update()
        .await?;
    post(&app, SYNC, json!({})).await.assert_ok().assert_json(
        json!({"has_active_work":true,"pending_command":{"command":"connect_qr","requested_at":null,"payload":{}}}),
    );
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn invalid_inputs_return_flattened_errors_without_writes(app: Application) -> laravel::Result<()> {
    device().await?;
    for path in [HEARTBEAT, SYNC, ACK] {
        let response = post(&app, path, json!([])).await;
        response.assert_bad_request();
        assert!(response.json()["error"]["formErrors"][0].is_string());
    }
    for (path, body, fields) in [
        (
            HEARTBEAT,
            json!({"printer_host":"x".repeat(121),"printer_model":false,"printer_state":"x".repeat(65),"capabilities":null}),
            vec!["printer_host", "printer_model", "printer_state", "capabilities"],
        ),
        (
            HEARTBEAT,
            json!({"openwa_status":" connected ","openwa_link_code":"x".repeat(33),"openwa_qr_code":"x".repeat(2049)}),
            vec!["openwa_status", "openwa_link_code", "openwa_qr_code"],
        ),
        (
            HEARTBEAT,
            json!({"printer_state_reasons":vec!["ready";21],"ink_levels":vec![json!({"name":"K","level":100});13]}),
            vec!["printer_state_reasons", "ink_levels"],
        ),
        (
            SYNC,
            json!({"printer_state_reasons":[null],"ink_levels":[{"name":"K","level":1.5}]}),
            vec!["printer_state_reasons", "ink_levels"],
        ),
        (
            SYNC,
            json!({"include_job":null,"include_outbox":1,"wa_connected":"true"}),
            vec!["include_job", "include_outbox", "wa_connected"],
        ),
        (
            ACK,
            json!({"command":" ","message":"x".repeat(301)}),
            vec!["command", "message", "ok"],
        ),
        (ACK, json!({"command":"x".repeat(65),"ok":0}), vec!["command", "ok"]),
    ] {
        let response = post(&app, path, body).await;
        response.assert_bad_request();
        for key in fields {
            assert!(
                response.json()["error"]["fieldErrors"][key][0].is_string(),
                "{key}: {}",
                response.json()
            );
        }
    }
    for ink in [
        json!(null),
        json!([{}]),
        json!([{"name":"K"}]),
        json!([{"level":0}]),
        json!([{"name":"K","level":-2}]),
        json!([{"name":"K","level":101}]),
        json!([{"name":"K","level":"1"}]),
        json!([{"name":"K","level":50,"color":false}]),
    ] {
        let response = post(&app, HEARTBEAT, json!({"ink_levels":ink})).await;
        response.assert_bad_request();
        assert!(response.json()["error"]["fieldErrors"]["ink_levels"][0].is_string());
    }
    app.assert_database_count("erp_events", 0).await;
    app.assert_database_has("print_devices", json!({"id":DEVICE,"last_heartbeat_at":null}))
        .await;
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn ack_records_each_receipt_but_only_clears_the_matching_command(app: Application) -> laravel::Result<()> {
    device().await?;
    let payload = json!({"phone":"628100000000"});
    db::query!("UPDATE print_devices SET pending_command='pair_link_code',pending_command_payload={payload},pending_command_at=now()").update().await?;
    post(&app, ACK, json!({"command":"disconnect","ok":true}))
        .await
        .assert_ok()
        .assert_exact_json(json!({"ok":true}));
    app.assert_database_has("print_devices",json!({"id":DEVICE,"pending_command":"pair_link_code","pending_command_payload":payload,"last_command_result":null})).await;
    app.assert_database_has(
        "erp_events",
        json!({"event_type":"device_command_acked","payload":{"device_id":DEVICE,"command":"disconnect","ok":true}}),
    )
    .await;
    for (ok, message, result) in [
        (false, json!(" failed to pair "), "failed to pair"),
        (true, json!(" "), "Perintah selesai."),
        (false, Value::Null, "Perintah gagal."),
    ] {
        db::query!("UPDATE print_devices SET pending_command='pair_link_code'")
            .update()
            .await?;
        post(
            &app,
            ACK,
            json!({"command":" pair_link_code ","ok":ok,"message":message}),
        )
        .await
        .assert_ok()
        .assert_exact_json(json!({"ok":true}));
        app.assert_database_has("print_devices",json!({"id":DEVICE,"pending_command":null,"pending_command_payload":{},"pending_command_at":null,"last_command_result":result})).await;
        app.assert_database_has("erp_events",json!({"channel":"erp:printer","event_type":"device_command_acked","payload":{"device_id":DEVICE,"command":"pair_link_code","ok":ok}})).await;
    }
    app.assert_database_count("erp_events", 4).await;
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn sync_and_heartbeat_decrypt_wifi_credentials_and_emit_on_capabilities_change(
    app: Application,
) -> laravel::Result<()> {
    device().await?;
    let password_enc = app::actions::ai_crypto::encrypt_api_key("RahasiaWifi2026", None)?;
    let pin_enc = app::actions::ai_crypto::encrypt_api_key("87654321", None)?;
    let encrypted_payload = json!({
        "ssid": "Kalliptus-2.4G",
        "security_mode": "wpa2",
        "password_enc": password_enc,
        "printer_pin_enc": pin_enc,
    });

    db::query!(
        "UPDATE print_devices
         SET printer_state = 'idle',
             openwa_status = 'connected',
             pending_command = 'configure_wifi',
             pending_command_payload = {encrypted_payload},
             pending_command_at = now()
         WHERE id = {DEVICE}::uuid"
    )
    .update()
    .await?;

    let sync_resp = post(
        &app,
        SYNC,
        json!({
            "printer_state": "idle",
            "openwa_status": "connected",
            "capabilities": {
                "connection_transport": "usb_only",
                "usb": { "connected": true },
                "wifi": { "connected": false }
            }
        }),
    )
    .await;
    sync_resp
        .assert_ok()
        .assert_json(json!({
            "pending_command": {
                "command": "configure_wifi",
                "payload": {
                    "ssid": "Kalliptus-2.4G",
                    "security_mode": "wpa2",
                    "password": "RahasiaWifi2026",
                    "printer_pin": "87654321"
                }
            }
        }))
        .assert_json_missing_path("pending_command.payload.password_enc")
        .assert_json_missing_path("pending_command.payload.printer_pin_enc")
        .assert_json_missing_path("device.pending_command_payload");

    // Initial capabilities diff emitted one device_status_changed event.
    app.assert_database_count("erp_events", 1).await;

    // Identical capabilities on the next heartbeat should NOT emit another event.
    post(
        &app,
        HEARTBEAT,
        json!({
            "printer_state": "idle",
            "openwa_status": "connected",
            "capabilities": {
                "connection_transport": "usb_only",
                "usb": { "connected": true },
                "wifi": { "connected": false }
            }
        }),
    )
    .await
    .assert_ok();
    app.assert_database_count("erp_events", 1).await;

    // Changing only capabilities (e.g. Wi-Fi networks scan or USB->Wi-Fi state) MUST emit device_status_changed.
    post(
        &app,
        HEARTBEAT,
        json!({
            "printer_state": "idle",
            "openwa_status": "connected",
            "capabilities": {
                "connection_transport": "usb_and_wifi",
                "usb": { "connected": true },
                "wifi": { "connected": true, "ssid": "Kalliptus-2.4G" }
            }
        }),
    )
    .await
    .assert_ok();
    app.assert_database_count("erp_events", 2).await;

    // Acking configure_wifi wipes pending_command_payload credentials completely.
    post(
        &app,
        ACK,
        json!({
            "command": "configure_wifi",
            "ok": true,
            "message": "Terhubung ke Wi-Fi Kalliptus-2.4G."
        }),
    )
    .await
    .assert_ok();
    app.assert_database_has(
        "print_devices",
        json!({
            "id": DEVICE,
            "pending_command": null,
            "pending_command_payload": {},
            "pending_command_at": null,
            "last_command_result": "Terhubung ke Wi-Fi Kalliptus-2.4G."
        }),
    )
    .await;

    Ok(())
}
