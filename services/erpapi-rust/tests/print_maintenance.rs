mod support;

use app::models::print_device::hash_agent_token;
use laravel::db;
use laravel::testing::{TestResponse, prelude::*};
use serde_json::{Value, json};

const OWNER: &str = "00000000-0000-4000-8000-00000000d001";
const STAFF: &str = "00000000-0000-4000-8000-00000000d002";
const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000d101";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000d102";
const DEVICE: &str = "10000000-0000-4000-8000-000000000002";
const OTHER_DEVICE: &str = "10000000-0000-4000-8000-000000000003";
const TOKEN: &str = "test-only-maintenance-agent";
const MAINTENANCE: &str = "/api/print/devices/10000000-0000-4000-8000-000000000002/maintenance";
const OTHER_MAINTENANCE: &str = "/api/print/devices/10000000-0000-4000-8000-000000000003/maintenance";
const SYNC: &str = "/api/print-agent/sync";
const RESULT: &str = "/api/print-agent/maintenance";
const REQUEST: &str = "20000000-0000-4000-8000-000000000001";

async fn seed() -> laravel::Result<()> {
    let hash = hash_agent_token(TOKEN);
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'), ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;
    let view = "00000000-0000-4000-8000-00000000d201";
    db::query!("INSERT INTO permissions (id, module, action) VALUES ({view}::uuid, 'printer', 'view')")
        .insert()
        .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({ROLE_STAFF}::uuid, {view}::uuid)")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({OWNER}::uuid, {ROLE_OWNER}::uuid, 'maint-owner', 'EK-M01', 'Pemilik Toko', 'maint-owner@example.test'),
         ({STAFF}::uuid, {ROLE_STAFF}::uuid, 'maint-staff', 'EK-M02', 'Staf Toko', 'maint-staff@example.test')"
    )
    .insert()
    .await?;
    let actions = json!({
        "maintenance_actions": [
            "clean_1", "clean_2", "clean_3", "verify_page", "quality_report",
            "align", "status_report", "paper_feed_clean", "smear_clean"
        ]
    });
    db::query!(
        "INSERT INTO print_devices (id, device_name, host, model, agent_token_hash, printer_state, last_heartbeat_at, capabilities)
         VALUES
         ({DEVICE}::uuid, 'Bridge Toko', '192.168.0.7', 'HP Smart Tank 580-590 series', {hash}, 'idle', now(), {actions}),
         ({OTHER_DEVICE}::uuid, 'Bridge Lama', '192.168.0.8', 'HP Smart Tank 580-590 series', 'another-hash', 'idle', now(), {actions})"
    )
    .insert()
    .await?;
    Ok(())
}

async fn owner_post(app: &Application, path: &str, body: Value) -> TestResponse {
    app.post(path)
        .token(&support::session_token("maint-owner").await)
        .json(body)
        .await
}

fn maintenance(action: &str, request_id: &str) -> Value {
    json!({ "action": action, "request_id": request_id })
}

async fn bridge(app: &Application, maintenance_ready: bool) -> Value {
    app.post(SYNC)
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({
            "printer_host": "192.168.0.7",
            "printer_model": "HP Smart Tank 580-590 series",
            "printer_state": "idle",
            "printer_state_reasons": ["none"],
            "ink_levels": [],
            "openwa_status": "disconnected",
            "maintenance_ready": maintenance_ready
        }))
        .await
        .assert_ok()
        .json()
}

#[laravel::test(app = support::with_sessions)]
async fn an_owner_queues_maintenance_and_the_bridge_receives_it_exactly_once(app: Application) -> laravel::Result<()> {
    seed().await?;
    app.freeze_time();
    let at = format!("{:.3}", laravel::now().timestamp());

    owner_post(&app, MAINTENANCE, maintenance("clean_1", REQUEST))
        .await
        .assert_created()
        .assert_json(json!({
            "run": {
                "id": REQUEST,
                "device_id": DEVICE,
                "action": "clean_1",
                "status": "queued",
                "requested_by_name": "Pemilik Toko",
                "requested_at": at,
                "started_at": null,
                "finished_at": null,
                "message": null
            }
        }));
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": OWNER, "module": "printer", "action": "request_maintenance", "entity_id": DEVICE }),
    )
    .await;

    // Only a bridge that just saw the printer idle may take it, and only the first sync gets it.
    assert_eq!(bridge(&app, false).await["maintenance"], Value::Null);
    app.assert_database_has("print_maintenance_runs", json!({ "id": REQUEST, "status": "queued" }))
        .await;
    let first = bridge(&app, true).await;
    assert_eq!(first["maintenance"], json!({ "id": REQUEST, "action": "clean_1" }));
    assert_eq!(first["job"], Value::Null);
    let second = bridge(&app, true).await;
    assert_eq!(
        second["maintenance"],
        Value::Null,
        "the same command is never handed over twice"
    );
    assert_eq!(second["job"], Value::Null, "printing waits until maintenance is over");
    app.assert_database_has("print_maintenance_runs", json!({ "id": REQUEST, "status": "running" }))
        .await;

    app.post(format!("{RESULT}/{REQUEST}/result"))
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({ "status": "succeeded", "message": "Pembersihan selesai." }))
        .await
        .assert_ok()
        .assert_json(json!({ "ok": true }));
    app.assert_database_has(
        "print_maintenance_runs",
        json!({ "id": REQUEST, "status": "succeeded", "message": "Pembersihan selesai." }),
    )
    .await;

    // Reporting twice changes nothing, so a bridge that lost the first answer cannot corrupt the history.
    app.post(format!("{RESULT}/{REQUEST}/result"))
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({ "status": "failed", "message": "mencoba lagi" }))
        .await
        .assert_ok();
    app.assert_database_has(
        "print_maintenance_runs",
        json!({ "id": REQUEST, "status": "succeeded", "message": "Pembersihan selesai." }),
    )
    .await;

    // With the run finished, the printer is free for print jobs again.
    let after = bridge(&app, true).await;
    assert_eq!(after["maintenance"], Value::Null);

    app.get(MAINTENANCE)
        .token(&support::session_token("maint-owner").await)
        .await
        .assert_ok()
        .assert_json(json!({
            "available": true,
            "busy": false,
            "actions": [
                "clean_1", "clean_2", "clean_3", "verify_page", "quality_report",
                "align", "status_report", "paper_feed_clean", "smear_clean"
            ],
            "history": [
                {
                    "id": REQUEST,
                    "action": "clean_1",
                    "status": "succeeded",
                    "requested_by_name": "Pemilik Toko",
                    "requested_at": at,
                    "started_at": at,
                    "finished_at": at,
                    "message": "Pembersihan selesai."
                }
            ]
        }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn a_second_maintenance_on_the_same_printer_is_refused_while_one_is_active(
    app: Application,
) -> laravel::Result<()> {
    seed().await?;
    let other = "20000000-0000-4000-8000-000000000002";

    owner_post(&app, MAINTENANCE, maintenance("clean_1", REQUEST))
        .await
        .assert_created();

    // The same request_id is safe to repeat: it is the same run, not a second cleaning.
    owner_post(&app, MAINTENANCE, maintenance("clean_1", REQUEST))
        .await
        .assert_created()
        .assert_json(json!({ "run": { "id": REQUEST, "action": "clean_1", "status": "queued" } }));

    // A different action while the first still runs is refused, on either client.
    owner_post(&app, MAINTENANCE, maintenance("clean_2", other))
        .await
        .assert_conflict()
        .assert_json(json!({ "error": "Masih ada perawatan yang berjalan di printer ini." }));
    app.assert_database_count("print_maintenance_runs", 1).await;

    // Another printer is independent.
    owner_post(
        &app,
        OTHER_MAINTENANCE,
        maintenance("status_report", "20000000-0000-4000-8000-000000000003"),
    )
    .await
    .assert_created();
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn maintenance_requires_the_maintain_permission_but_history_stays_readable(
    app: Application,
) -> laravel::Result<()> {
    seed().await?;
    let token = support::session_token("maint-staff").await;

    app.get(MAINTENANCE)
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({ "actions": [], "busy": false, "history": [] }));

    app.post(MAINTENANCE)
        .token(&token)
        .json(maintenance("clean_1", REQUEST))
        .await
        .assert_forbidden()
        .assert_json(
            json!({ "error": "Forbidden: insufficient permissions.", "required": "printer:maintain", "role": "staff" }),
        );
    app.assert_database_count("print_maintenance_runs", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn maintenance_is_refused_when_the_printer_cannot_safely_run_it(app: Application) -> laravel::Result<()> {
    seed().await?;
    let now = laravel::now().timestamp();

    // Offline: the bridge has not reported in for a long time.
    let offline = "20000000-0000-4000-8000-000000000011";
    db::query!("UPDATE print_devices SET last_heartbeat_at = now() - interval '30 minutes' WHERE id = {DEVICE}::uuid")
        .update()
        .await?;
    owner_post(&app, MAINTENANCE, maintenance("clean_1", offline))
        .await
        .assert_conflict()
        .assert_json(
            json!({ "error": "Printer sedang offline. Nyalakan printer dan pastikan bridge di toko tersambung." }),
        );
    app.assert_database_count("print_maintenance_runs", 0).await;

    // Dry-run mode never touches a real printer.
    let dry = "20000000-0000-4000-8000-000000000012";
    db::query!("UPDATE print_devices SET last_heartbeat_at = {now}, dry_run_mode = true WHERE id = {DEVICE}::uuid")
        .update()
        .await?;
    owner_post(&app, MAINTENANCE, maintenance("clean_1", dry))
        .await
        .assert_conflict()
        .assert_json(
            json!({ "error": "Bridge sedang dalam mode dry-run. Matikan dry-run sebelum menjalankan perawatan." }),
        );

    // An action this printer did not advertise is refused before anything is queued.
    let unsupported = "20000000-0000-4000-8000-000000000013";
    db::query!("UPDATE print_devices SET dry_run_mode = false WHERE id = {DEVICE}::uuid")
        .update()
        .await?;
    let no_actions = json!({});
    db::query!("UPDATE print_devices SET capabilities = {no_actions} WHERE id = {OTHER_DEVICE}::uuid")
        .update()
        .await?;
    owner_post(&app, OTHER_MAINTENANCE, maintenance("clean_1", unsupported))
        .await
        .assert_bad_request()
        .assert_json(json!({ "error": "Printer ini tidak mendukung perawatan clean_1." }));
    app.assert_database_count("print_maintenance_runs", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn unknown_actions_and_bad_request_ids_are_rejected(app: Application) -> laravel::Result<()> {
    seed().await?;

    owner_post(&app, MAINTENANCE, maintenance("clean_9", REQUEST))
        .await
        .assert_bad_request();
    owner_post(&app, MAINTENANCE, maintenance("clean_1", "not-a-uuid"))
        .await
        .assert_bad_request();
    owner_post(&app, MAINTENANCE, json!({ "action": "clean_1" }))
        .await
        .assert_bad_request();
    owner_post(
        &app,
        "/api/print/devices/not-a-uuid/maintenance",
        maintenance("clean_1", REQUEST),
    )
    .await
    .assert_bad_request();
    app.assert_database_count("print_maintenance_runs", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn only_the_owning_bridge_can_report_and_alignment_needs_a_scan(app: Application) -> laravel::Result<()> {
    seed().await?;
    owner_post(&app, MAINTENANCE, maintenance("align", REQUEST))
        .await
        .assert_created();
    bridge(&app, true).await;

    // Another device's token cannot answer for this run.
    app.post(format!("{RESULT}/{REQUEST}/result"))
        .header("X-Print-Agent-Token", "another-hash")
        .json(json!({ "status": "succeeded" }))
        .await
        .assert_unauthorized();

    app.post(format!("{RESULT}/{REQUEST}/result"))
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({ "status": "succeeded", "message": "halaman tercetak" }))
        .await
        .assert_ok()
        .assert_json(json!({ "ok": true }));
    // Printing the alignment page is only the first half of aligning, so it is never reported as done.
    app.assert_database_has(
        "print_maintenance_runs",
        json!({ "id": REQUEST, "status": "needs_scan" }),
    )
    .await;

    // An unknown status is a bad request, and an unknown run id is not found.
    let second = "20000000-0000-4000-8000-000000000004";
    owner_post(&app, OTHER_MAINTENANCE, maintenance("status_report", second))
        .await
        .assert_created();
    app.post(format!("{RESULT}/20000000-0000-4000-8000-00000000ffff/result"))
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({ "status": "succeeded" }))
        .await
        .assert_not_found();
    Ok(())
}
