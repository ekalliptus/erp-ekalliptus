//! Maintenance commands for a printer: cleaning the printheads, printing a quality report, aligning.
//!
//! A request becomes one row in `print_maintenance_runs`. The bridge at the shop takes it on its next sync,
//! runs it against the printer, and reports the outcome, so the physical action happens at most once.

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Map, Value, json};

use super::agent_storage::touch_print_signal;
use super::rbac_employees_input::invalid;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::{HEARTBEAT_ONLINE_WINDOW_MS, parse_uuid};

/// Every action a bridge may run, in the order the apps list them.
pub const ACTIONS: [&str; 9] = [
    "clean_1",
    "clean_2",
    "clean_3",
    "verify_page",
    "quality_report",
    "align",
    "status_report",
    "paper_feed_clean",
    "smear_clean",
];

/// How long a queued command waits for a bridge before it is given up on, in minutes. The bridge syncs
/// within a few minutes while idle, so this only fires when no bridge ever came.
const QUEUE_TIMEOUT_MINUTES: i64 = 5;
/// How long a running command may take, in minutes, before its outcome is marked unknown. The bridge
/// reports when the printer finishes; if it stops answering there is no way to know whether it ran.
const RUN_TIMEOUT_MINUTES: i64 = 20;

/// `GET /api/print/devices/{id}/maintenance`: what this printer can do and what has been done to it.
pub async fn show(
    _user: Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(device_id) = parse_uuid(&id) else {
        return Ok(bad_request("ID perangkat printer tidak valid."));
    };

    let Some(device) = find_device(device_id).await? else {
        return Ok(not_found("Perangkat printer tidak ditemukan."));
    };
    expire_stale_run(device_id).await?;

    let history = db::query!(
        "SELECT id, action, status, requested_by_name, requested_at, started_at, finished_at, message
         FROM print_maintenance_runs
         WHERE device_id = {device_id}
         ORDER BY requested_at DESC, id
         LIMIT 30"
    )
    .select_as::<HistoryRow>()
    .await?;

    let active = active_run(device_id).await?;
    let actions = supported_actions(&device);
    Ok(Json(json!({
        "actions": actions,
        // The printer can take a command right now: it is awake, the bridge is ready, and nothing is running.
        "available": device_ready(&device) && active.is_none(),
        "busy": active.is_some(),
        "history": history.iter().map(HistoryRow::to_json).collect::<Vec<_>>(),
    }))
    .into_response())
}

/// `POST /api/print/devices/{id}/maintenance`: asks the shop's bridge to run one maintenance action.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(device_id) = parse_uuid(&id) else {
        return Ok(bad_request("ID perangkat printer tidak valid."));
    };
    let input = match MaintenanceInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let now = laravel::now().timestamp();
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let requested_by_name = user.employee.full_name.clone();

    let outcome = db::transaction(async |tx| {
        // Locking the device row first keeps two requests for the same printer from both passing the checks.
        let Some(device) = db::query!(
            "SELECT is_active, last_heartbeat_at, printer_state, dry_run_mode, capabilities
             FROM print_devices WHERE id = {device_id} LIMIT 1 FOR UPDATE"
        )
        .select_one_as::<DeviceRow>()
        .await?
        else {
            return Ok(Err(not_found("Perangkat printer tidak ditemukan.")));
        };

        expire_stale_run_in(tx, device_id, now).await?;

        if let Some(existing) = db::query!(
            "SELECT id, action, status FROM print_maintenance_runs WHERE id = {input.request_id} LIMIT 1"
        )
        .select_one_as::<ExistingRun>()
        .await?
        {
            // A retried request must not start a second action.
            return match existing {
                // The same request repeated is the same run: answer with it and queue nothing.
                ExistingRun { action, status, .. } if action == input.action && status != "failed" => {
                    Ok(Ok(existing_status(&status)))
                }
                _ => Ok(Err(conflict(
                    "Permintaan ini sudah dipakai untuk perawatan lain. Muat ulang halaman lalu coba lagi.",
                ))),
            };
        }

        if !device.is_active {
            return Ok(Err(conflict("Perangkat bridge ini sudah dinonaktifkan.")));
        }
        if device.dry_run_mode {
            return Ok(Err(conflict(
                "Bridge sedang dalam mode dry-run. Matikan dry-run sebelum menjalankan perawatan.",
            )));
        }
        if !is_online(&device, now) {
            return Ok(Err(conflict(
                "Printer sedang offline. Nyalakan printer dan pastikan bridge di toko tersambung.",
            )));
        }
        if device.printer_state != "idle" {
            return Ok(Err(conflict(
                "Printer sedang sibuk mencetak. Tunggu sampai selesai lalu coba lagi.",
            )));
        }
        if !supported_actions(&device).contains(&input.action.as_str()) {
            return Ok(Err(bad_request(&format!(
                "Printer ini tidak mendukung perawatan {}.",
                input.action
            ))));
        }
        if db::query!(
            "SELECT id FROM print_maintenance_runs
             WHERE device_id = {device_id} AND status IN ('queued', 'running') LIMIT 1"
        )
        .select_one_as::<Uuid>()
        .await?
        .is_some()
        {
            return Ok(Err(conflict(
                "Masih ada perawatan yang berjalan di printer ini.",
            )));
        }

        let run = db::query!(
            "INSERT INTO print_maintenance_runs (id, device_id, action, status, requested_by, requested_by_name, requested_at)
             VALUES ({input.request_id}, {device_id}, {input.action}, 'queued', {actor}, {requested_by_name}, {now})
             RETURNING id, device_id, action, status, requested_by_name, requested_at, started_at, finished_at, message"
        )
        .insert_returning_as::<RunRow>()
        .await?
        .expect("an inserted maintenance run is returned");

        let after_data = run.to_json();
        let entity = device_id.to_string();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'printer', 'request_maintenance', {entity}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({ "device_id": device_id, "run_id": run.id, "action": run.action, "status": "queued" });
        emit_erp_event_in_tx(tx, "erp:printer", "maintenance_requested", &event).await?;

        Ok(Ok("queued"))
    })
    .await;

    let status = match outcome {
        Ok(Ok(status)) => status,
        Ok(Err(reason)) => return Ok(reason),
        Err(error) => return Err(error),
    };

    // The bridge may be sleeping between polls; the doorbell wakes it so the command starts now.
    touch_print_signal("maintenance:requested", Some(device_id)).await;
    let run = run_json(input.request_id).await?;
    Ok((StatusCode::CREATED, Json(json!({ "run": run, "status": status }))).into_response())
}

/// `POST /api/print-agent/maintenance/{id}/result`: the bridge's answer for one maintenance run.
pub async fn result(
    Authenticated(device): Authenticated<crate::models::PrintDevice>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(run_id) = parse_uuid(&id) else {
        return Ok(bad_request("ID perawatan tidak valid."));
    };
    let input = match ResultInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let now = laravel::now().timestamp();
    let updated = db::transaction(async |tx| {
        // Only the bridge that owns the printer may answer, and only while the run is still in progress.
        let Some(current) = db::query!(
            "SELECT id, device_id, action, status FROM print_maintenance_runs
             WHERE id = {run_id} AND device_id = {device.id} LIMIT 1 FOR UPDATE"
        )
        .select_one_as::<ExistingRun>()
        .await?
        else {
            return Ok(None);
        };
        if current.status != "queued" && current.status != "running" {
            return Ok(Some(current.status));
        }

        // Printing the alignment page is the first half of aligning; the page still has to be scanned.
        let status = if current.action == "align" && input.status == "succeeded" {
            "needs_scan".to_owned()
        } else {
            input.status.to_owned()
        };
        db::query!(
            "UPDATE print_maintenance_runs
             SET status = {status}, message = {input.message}, finished_at = {now}
             WHERE id = {run_id}"
        )
        .update()
        .await?;

        let event = json!({ "device_id": device.id, "run_id": run_id, "action": current.action, "status": status });
        emit_erp_event_in_tx(tx, "erp:printer", "maintenance_finished", &event).await?;
        Ok(Some(status))
    })
    .await?;

    match updated {
        Some(_) => Ok(Json(json!({ "ok": true })).into_response()),
        None => Ok(not_found("Perawatan tidak ditemukan.")),
    }
}

/// The next queued run for this bridge, handed over exactly once. Returns `None` when the bridge is
/// not ready, has a dry-run device, or already has a run in progress.
pub async fn claim_for_bridge(device_id: Uuid, ready: bool) -> laravel::Result<Option<(Uuid, String)>> {
    if !ready {
        return Ok(None);
    }
    let now = laravel::now().timestamp();
    db::transaction(async |tx| {
        expire_stale_run_in(tx, device_id, now).await?;

        let Some(run) = db::query!(
            "SELECT id, action FROM print_maintenance_runs
             WHERE device_id = {device_id} AND status = 'queued'
             ORDER BY requested_at, id LIMIT 1 FOR UPDATE SKIP LOCKED"
        )
        .select_one_as::<QueuedRun>()
        .await?
        else {
            return Ok(None);
        };

        let claimed = db::query!(
            "UPDATE print_maintenance_runs
             SET status = 'running', started_at = {now}
             WHERE id = {run.id} AND status = 'queued'
             RETURNING id, action"
        )
        .update_returning_as::<QueuedRun>()
        .await?;
        Ok(claimed.map(|run| (run.id, run.action)))
    })
    .await
}

/// Whether this device currently has a run the printer may be working on.
pub async fn has_active_run(device_id: Uuid) -> laravel::Result<bool> {
    expire_stale_run(device_id).await?;
    Ok(db::query!(
        "SELECT id FROM print_maintenance_runs
         WHERE device_id = {device_id} AND status IN ('queued', 'running') LIMIT 1"
    )
    .select_one_as::<Uuid>()
    .await?
    .is_some())
}

async fn active_run(device_id: Uuid) -> laravel::Result<Option<Value>> {
    Ok(db::query!(
        "SELECT id, action, status FROM print_maintenance_runs
         WHERE device_id = {device_id} AND status IN ('queued', 'running') LIMIT 1"
    )
    .select_one_as::<ExistingRun>()
    .await?
    .map(|run| json!({ "id": run.id, "action": run.action, "status": run.status })))
}

/// Marks runs that can no longer finish, so a printer is never left busy forever:
/// a queued run no bridge took, and a running run the bridge stopped reporting about.
async fn expire_stale_run(device_id: Uuid) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    db::transaction(async |tx| {
        expire_stale_run_in(tx, device_id, now).await?;
        Ok(())
    })
    .await
}

async fn expire_stale_run_in(tx: &mut db::AnyTransaction<'_>, device_id: Uuid, now: Timestamp) -> laravel::Result<()> {
    let queue_cutoff = now.minus(QUEUE_TIMEOUT_MINUTES.minutes());
    let run_cutoff = now.minus(RUN_TIMEOUT_MINUTES.minutes());
    let queue_message =
        "Tidak ada bridge yang menjalankan perawatan ini. Pastikan bridge di toko tersambung lalu coba lagi.";
    let run_message = "Bridge berhenti menjawab saat perawatan berjalan, sehingga hasilnya tidak diketahui. Periksa printer sebelum mengulang.";

    db::query!(
        tx,
        "UPDATE print_maintenance_runs
         SET status = 'failed', message = {queue_message}, finished_at = {now}
         WHERE device_id = {device_id} AND status = 'queued' AND requested_at < {queue_cutoff}"
    )
    .update()
    .await?;
    db::query!(
        tx,
        "UPDATE print_maintenance_runs
         SET status = 'unknown', message = {run_message}, finished_at = {now}
         WHERE device_id = {device_id} AND status = 'running' AND started_at < {run_cutoff}"
    )
    .update()
    .await?;
    Ok(())
}

async fn find_device(id: Uuid) -> laravel::Result<Option<DeviceRow>> {
    db::query!(
        "SELECT is_active, last_heartbeat_at, printer_state, dry_run_mode, capabilities
         FROM print_devices WHERE id = {id} LIMIT 1"
    )
    .select_one_as::<DeviceRow>()
    .await
}

async fn run_json(id: Uuid) -> laravel::Result<Value> {
    let run = db::query!(
        "SELECT id, device_id, action, status, requested_by_name, requested_at, started_at, finished_at, message
         FROM print_maintenance_runs WHERE id = {id} LIMIT 1"
    )
    .select_one_as::<RunRow>()
    .await?
    .ok_or_else(|| laravel::Error::msg("the maintenance run just inserted must be readable"))?;
    Ok(run.to_json())
}

fn is_online(device: &DeviceRow, now: Timestamp) -> bool {
    device
        .last_heartbeat_at
        .is_some_and(|beat| now.as_millisecond() - beat.as_millisecond() <= HEARTBEAT_ONLINE_WINDOW_MS)
}

fn device_ready(device: &DeviceRow) -> bool {
    device.is_active
        && !device.dry_run_mode
        && is_online(device, laravel::now().timestamp())
        && device.printer_state == "idle"
}

/// The actions the bridge said this printer supports, in the order the apps list them.
fn supported_actions(device: &DeviceRow) -> Vec<&'static str> {
    let advertised = device
        .capabilities
        .get("maintenance_actions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    ACTIONS
        .iter()
        .copied()
        .filter(|action| advertised.iter().any(|advertised| advertised == action))
        .collect()
}

fn existing_status(status: &str) -> &'static str {
    match status {
        "succeeded" => "succeeded",
        "needs_scan" => "needs_scan",
        "failed" => "failed",
        "unknown" => "unknown",
        _ => "queued",
    }
}

fn conflict(message: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": message }))).into_response()
}

fn not_found(message: &str) -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": message }))).into_response()
}

fn bad_request(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": message }))).into_response()
}

struct MaintenanceInput {
    action: String,
    request_id: Uuid,
}

impl MaintenanceInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let action = match object.get("action").and_then(Value::as_str) {
            Some(action) if ACTIONS.contains(&action) => action.to_owned(),
            _ => {
                field_errors.insert(
                    "action".into(),
                    json!([format!("Expected one of {}", ACTIONS.join(", "))]),
                );
                String::new()
            }
        };
        let request_id = match object.get("request_id").and_then(Value::as_str).and_then(parse_uuid) {
            Some(id) => Some(id),
            None => {
                field_errors.insert("request_id".into(), json!(["Expected a UUID"]));
                None
            }
        };
        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            action,
            request_id: request_id.expect("validated"),
        })
    }
}

struct ResultInput {
    status: &'static str,
    message: Option<String>,
}

impl ResultInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        const STATUSES: [&str; 4] = ["succeeded", "failed", "needs_scan", "unknown"];
        let mut field_errors = Map::new();
        let status = match object.get("status").and_then(Value::as_str) {
            Some(status) if STATUSES.contains(&status) => Some(status),
            _ => {
                field_errors.insert(
                    "status".into(),
                    json!([format!("Expected one of {}", STATUSES.join(", "))]),
                );
                None
            }
        };
        let message = match object.get("message") {
            None | Some(Value::Null) => None,
            Some(Value::String(raw)) => {
                let text = raw.trim();
                if text.chars().count() > 300 {
                    field_errors.insert("message".into(), json!(["Expected at most 300 characters"]));
                    None
                } else {
                    Some(text.to_owned())
                }
            }
            Some(_) => {
                field_errors.insert("message".into(), json!(["Expected string"]));
                None
            }
        };
        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            status: match status.expect("validated") {
                "succeeded" => "succeeded",
                "failed" => "failed",
                "needs_scan" => "needs_scan",
                _ => "unknown",
            },
            message,
        })
    }
}

#[derive(db::FromRow)]
struct DeviceRow {
    is_active: bool,
    last_heartbeat_at: Option<Timestamp>,
    printer_state: String,
    dry_run_mode: bool,
    #[db(json)]
    capabilities: Value,
}

#[derive(db::FromRow)]
struct RunRow {
    id: Uuid,
    device_id: Uuid,
    action: String,
    status: String,
    requested_by_name: Option<String>,
    requested_at: Timestamp,
    started_at: Option<Timestamp>,
    finished_at: Option<Timestamp>,
    message: Option<String>,
}

impl RunRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "device_id": self.device_id,
            "action": self.action,
            "status": self.status,
            "requested_by_name": self.requested_by_name,
            "requested_at": format!("{:.3}", self.requested_at),
            "started_at": self.started_at.map(|at| format!("{at:.3}")),
            "finished_at": self.finished_at.map(|at| format!("{at:.3}")),
            "message": self.message,
        })
    }
}

#[derive(db::FromRow)]
struct HistoryRow {
    id: Uuid,
    action: String,
    status: String,
    requested_by_name: Option<String>,
    requested_at: Timestamp,
    started_at: Option<Timestamp>,
    finished_at: Option<Timestamp>,
    message: Option<String>,
}

impl HistoryRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "action": self.action,
            "status": self.status,
            "requested_by_name": self.requested_by_name,
            "requested_at": format!("{:.3}", self.requested_at),
            "started_at": self.started_at.map(|at| format!("{at:.3}")),
            "finished_at": self.finished_at.map(|at| format!("{at:.3}")),
            "message": self.message,
        })
    }
}

#[derive(db::FromRow)]
struct ExistingRun {
    id: Uuid,
    action: String,
    status: String,
}

#[derive(db::FromRow)]
struct QueuedRun {
    id: Uuid,
    action: String,
}
