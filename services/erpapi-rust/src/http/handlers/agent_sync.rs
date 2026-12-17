use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::{agent_queue, agent_storage, print_maintenance};
use crate::actions::ai_crypto::decrypt_api_key;
use crate::actions::realtime::emit_erp_event;
use crate::http::handlers::print_jobs::{parse_optional_bool, parse_required_string};
use crate::models::PrintJob;
use crate::models::print_device::{HEARTBEAT_ONLINE_WINDOW_MS, PrintDevice};

const WA_STATUSES: [&str; 3] = ["connected", "qr_required", "disconnected"];

/// What a bridge reports about itself and its printer. For a value a bridge may clear with `null`,
/// the outer `None` means the field was absent and the inner one that it was `null`.
struct Heartbeat {
    printer_host: Option<Option<String>>,
    printer_model: Option<Option<String>>,
    printer_state: Option<Option<String>>,
    printer_state_reasons: Value,
    ink_levels: Value,
    openwa_status: String,
    openwa_qr_code: Option<Option<String>>,
    openwa_link_code: Option<Option<String>>,
    capabilities: Option<Value>,
    include_job: bool,
    include_outbox: bool,
    wa_connected: bool,
    /// The bridge just saw this printer awake, idle and able to run maintenance.
    maintenance_ready: bool,
}

impl Heartbeat {
    fn read(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Self {
        let openwa_status = match object.get("openwa_status") {
            None => "disconnected",
            Some(Value::String(status)) if WA_STATUSES.contains(&status.as_str()) => status.as_str(),
            Some(_) => {
                field_errors.insert(
                    "openwa_status".into(),
                    json!([format!("Expected one of {}", WA_STATUSES.join(", "))]),
                );
                "disconnected"
            }
        };
        let capabilities = match object.get("capabilities") {
            None => None,
            Some(value @ Value::Object(_)) => Some(value.clone()),
            Some(_) => {
                field_errors.insert("capabilities".into(), json!(["Expected an object"]));
                None
            }
        };

        Self {
            printer_host: present_nullable_string(object, "printer_host", 120, field_errors),
            printer_model: present_nullable_string(object, "printer_model", 120, field_errors),
            printer_state: present_nullable_string(object, "printer_state", 64, field_errors),
            printer_state_reasons: string_list(object, "printer_state_reasons", 120, 20, field_errors),
            ink_levels: ink_levels(object, field_errors),
            openwa_status: openwa_status.to_owned(),
            openwa_qr_code: present_nullable_string(object, "openwa_qr_code", 2048, field_errors),
            openwa_link_code: present_nullable_string(object, "openwa_link_code", 32, field_errors),
            capabilities,
            include_job: parse_optional_bool(object, "include_job", field_errors).unwrap_or(true),
            include_outbox: parse_optional_bool(object, "include_outbox", field_errors).unwrap_or(true),
            wa_connected: parse_optional_bool(object, "wa_connected", field_errors).unwrap_or(false),
            maintenance_ready: parse_optional_bool(object, "maintenance_ready", field_errors).unwrap_or(false),
        }
    }
}

/// A list of short text values, each trimmed, as the bridge's status reasons.
fn string_list(
    object: &Map<String, Value>,
    key: &str,
    max: usize,
    limit: usize,
    field_errors: &mut Map<String, Value>,
) -> Value {
    let Some(items) = object.get(key) else { return json!([]) };
    let Value::Array(items) = items else {
        field_errors.insert(key.into(), json!(["Expected a list"]));
        return json!([]);
    };
    let mut cleaned = Vec::with_capacity(items.len());
    for item in items {
        match item.as_str().map(str::trim).filter(|item| item.chars().count() <= max) {
            Some(item) => cleaned.push(item.to_owned()),
            None => {
                field_errors.insert(
                    key.into(),
                    json!([format!(
                        "Expected up to {limit} text values of at most {max} characters"
                    )]),
                );
                return json!([]);
            }
        }
    }
    if cleaned.len() > limit {
        field_errors.insert(
            key.into(),
            json!([format!(
                "Expected up to {limit} text values of at most {max} characters"
            )]),
        );
        return json!([]);
    }
    Value::Array(cleaned.into_iter().map(Value::String).collect())
}

/// The printer's ink levels, keeping only the fields the ERP stores.
fn ink_levels(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Value {
    let Some(levels) = object.get("ink_levels") else {
        return json!([]);
    };
    let Value::Array(levels) = levels else {
        field_errors.insert("ink_levels".into(), json!(["Expected a list of at most 12 ink levels"]));
        return json!([]);
    };
    let mut cleaned = Vec::with_capacity(levels.len());
    if levels.len() > 12 {
        return ink_levels_error(field_errors);
    }

    for level in levels {
        let name = level
            .as_object()
            .and_then(|level| level.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty() && name.chars().count() <= 80);
        let reads = matches!(level.get("level"), Some(Value::Number(number)) if number.as_i64().is_some_and(|level| (-1..=100).contains(&level)))
            || matches!(level.get("level"), Some(Value::Null));
        let color = match level.get("color") {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(Value::Null)),
            Some(Value::String(color)) if color.trim().chars().count() <= 32 => {
                Ok(Some(Value::String(color.trim().to_owned())))
            }
            Some(_) => Err(()),
        };
        match (name, reads, color) {
            (Some(name), true, Ok(color)) => {
                let mut entry = Map::new();
                entry.insert("name".into(), Value::String(name.to_owned()));
                entry.insert("level".into(), level.get("level").cloned().unwrap_or(Value::Null));
                if let Some(color) = color {
                    entry.insert("color".into(), color);
                }
                cleaned.push(Value::Object(entry));
            }
            _ => return ink_levels_error(field_errors),
        }
    }
    Value::Array(cleaned)
}

fn ink_levels_error(field_errors: &mut Map<String, Value>) -> Value {
    field_errors.insert(
        "ink_levels".into(),
        json!(["Expected up to 12 entries with a name and a level from -1 to 100"]),
    );
    json!([])
}

/// `POST /api/print-agent/heartbeat`: records the bridge's status and hands back any command waiting for it.
pub async fn heartbeat(
    Authenticated(device): Authenticated<PrintDevice>,
    request: Request,
) -> laravel::Result<Response> {
    let heartbeat = match read_heartbeat(&body_object(&request)) {
        Ok(heartbeat) => heartbeat,
        Err(error) => return Ok(invalid(error)),
    };

    let now = laravel::now().timestamp();
    let updated = apply_heartbeat(&device, &heartbeat, now).await?;

    Ok(Json(json!({
        "ok": true,
        "device": updated.to_client_json(false),
        "config": { "dry_run_mode": updated.dry_run_mode, "host": updated.host, "mdns_host": updated.mdns_host },
        "pending_command": pending_command_json(&updated),
        "server_time": format!("{now:.3}"),
    }))
    .into_response())
}

/// `POST /api/print-agent/sync`: a heartbeat that also delivers the bridge's work in one round trip.
pub async fn sync(Authenticated(device): Authenticated<PrintDevice>, request: Request) -> laravel::Result<Response> {
    let heartbeat = match read_heartbeat(&body_object(&request)) {
        Ok(heartbeat) => heartbeat,
        Err(error) => return Ok(invalid(error)),
    };

    let now = laravel::now().timestamp();
    let updated = apply_heartbeat(&device, &heartbeat, now).await?;

    // Maintenance and printing share the printer: a run in progress keeps the next print job waiting.
    let maintenance_busy = print_maintenance::has_active_run(updated.id).await?;
    let maintenance = print_maintenance::claim_for_bridge(updated.id, heartbeat.maintenance_ready).await?;
    let (job, download_url) = if heartbeat.include_job
        && !maintenance_busy
        && updated.printer_state != "offline"
        && updated.printer_state != "unreachable"
    {
        agent_queue::claim(updated.id).await?
    } else {
        (None, None)
    };
    let whatsapp_up = heartbeat.wa_connected || updated.openwa_status == "connected";
    let outbox = if heartbeat.include_outbox && whatsapp_up {
        agent_queue::pending(updated.id).await?
    } else {
        Vec::new()
    };
    let other_work: bool = db::query!(
        "SELECT EXISTS (
            SELECT 1 FROM print_jobs
            WHERE status IN ('pending_approval', 'queued', 'printing')
              AND (device_id = {device.id} OR device_id IS NULL)
         )"
    )
    .scalar()
    .await?
    .unwrap_or(false);

    let has_active_work = job.is_some()
        || !outbox.is_empty()
        || maintenance.is_some()
        || maintenance_busy
        || updated.pending_command.is_some()
        || updated.openwa_status == "qr_required"
        || other_work;
    let signal = agent_storage::signal().await;

    Ok(Json(json!({
        "ok": true,
        "device": updated.to_client_json(false),
        "config": { "dry_run_mode": updated.dry_run_mode, "host": updated.host, "mdns_host": updated.mdns_host },
        "pending_command": pending_command_json(&updated),
        "maintenance": maintenance
            .as_ref()
            .map(|(id, action)| json!({ "id": id, "action": action })),
        "job": job.as_ref().map(PrintJob::to_json),
        "download_url": download_url,
        "outbox_messages": outbox,
        "has_active_work": has_active_work,
        "signal": signal,
        "server_time": format!("{now:.3}"),
    }))
    .into_response())
}

/// `POST /api/print-agent/command/ack`: the bridge's answer to the command it was given.
pub async fn command_ack(
    Authenticated(device): Authenticated<PrintDevice>,
    request: Request,
) -> laravel::Result<Response> {
    let object = body_object(&request);
    let Some(object) = object.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let command = parse_required_string(object, "command", 1, 64, &mut field_errors);
    let ok = match object.get("ok") {
        Some(Value::Bool(ok)) => Some(*ok),
        _ => {
            field_errors.insert("ok".into(), json!(["Expected true or false"]));
            None
        }
    };
    let message = present_nullable_string(object, "message", 300, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (command, ok) = (command.expect("validated"), ok.expect("validated"));

    let now = laravel::now().timestamp();
    let fallback = if ok { "Perintah selesai." } else { "Perintah gagal." };
    let result = message
        .flatten()
        .filter(|message| !message.is_empty())
        .unwrap_or_else(|| fallback.to_owned());
    let cleared = json!({});
    db::query!(
        "UPDATE print_devices
         SET pending_command = NULL, pending_command_payload = {cleared}, pending_command_at = NULL,
             last_command_result = {result}, updated_at = {now}
         WHERE id = {device.id} AND pending_command = {command}"
    )
    .update()
    .await?;

    let event = json!({ "device_id": device.id, "command": command, "ok": ok });
    emit_erp_event("erp:printer", "device_command_acked", &event).await?;

    Ok(Json(json!({ "ok": true })).into_response())
}

/// Stores what the bridge reported. Pairing codes are kept only while WhatsApp still asks for a QR.
async fn apply_heartbeat(device: &PrintDevice, heartbeat: &Heartbeat, now: Timestamp) -> laravel::Result<PrintDevice> {
    let qr_required = heartbeat.openwa_status == "qr_required";
    let pairing_code = |reported: &Option<Option<String>>, current: &Option<String>| {
        if !qr_required {
            None
        } else {
            match reported {
                None => current.clone(),
                Some(reported) => reported.clone().filter(|code| !code.is_empty()),
            }
        }
    };
    let qr_code = pairing_code(&heartbeat.openwa_qr_code, &device.openwa_qr_code);
    let link_code = pairing_code(&heartbeat.openwa_link_code, &device.openwa_link_code);
    let qr_updated_at = (qr_required && (qr_code.is_some() || link_code.is_some())).then_some(now);

    let reported = |value: &Option<Option<String>>| value.clone().flatten().filter(|value| !value.is_empty());
    let model = reported(&heartbeat.printer_model).unwrap_or_else(|| device.model.clone());
    let printer_state = reported(&heartbeat.printer_state).unwrap_or_else(|| "unknown".to_owned());
    let state_offline = matches!(printer_state.as_str(), "offline" | "unreachable");
    let host = if state_offline {
        device.host.clone()
    } else {
        heartbeat.printer_host.clone().unwrap_or_else(|| device.host.clone())
    };
    let capabilities = heartbeat
        .capabilities
        .clone()
        .unwrap_or_else(|| device.capabilities.clone());

    let updated = db::query!(
        "UPDATE print_devices
         SET host = {host}, model = {model}, printer_state = {printer_state},
             printer_state_reasons = {heartbeat.printer_state_reasons}, ink_levels = {heartbeat.ink_levels},
             openwa_status = {heartbeat.openwa_status}, openwa_qr_code = {qr_code}, openwa_link_code = {link_code},
             openwa_qr_updated_at = {qr_updated_at}, capabilities = {capabilities},
             last_heartbeat_at = {now}, updated_at = {now}
         WHERE id = {device.id}
         RETURNING *"
    )
    .update_returning_as::<PrintDevice>()
    .await?
    .expect("the authenticated device exists");

    let now_ms = now.as_millisecond();
    let was_offline = device
        .last_heartbeat_at
        .is_none_or(|beat| now_ms - beat.as_millisecond() > HEARTBEAT_ONLINE_WINDOW_MS);
    let changed = was_offline
        || device.printer_state != updated.printer_state
        || device.openwa_status != updated.openwa_status
        || device.openwa_qr_code != updated.openwa_qr_code
        || device.openwa_link_code != updated.openwa_link_code
        || device.host != updated.host
        || device.model != updated.model
        || connectivity_snapshot(&device.capabilities) != connectivity_snapshot(&updated.capabilities);
    if changed {
        let event = json!({
            "device_id": updated.id,
            "printer_state": updated.printer_state,
            "openwa_status": updated.openwa_status,
            "has_qr": updated.openwa_qr_code.is_some(),
        });
        emit_erp_event("erp:printer", "device_status_changed", &event).await?;
    }

    Ok(updated)
}

/// Reads a heartbeat the way the Node.js service's schema did. The error is the `error` object of a `400`.
fn read_heartbeat(body: &Value) -> Result<Heartbeat, Value> {
    let Some(object) = body.as_object() else {
        return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
    };

    let mut field_errors = Map::new();
    let heartbeat = Heartbeat::read(object, &mut field_errors);
    if field_errors.is_empty() {
        Ok(heartbeat)
    } else {
        Err(json!({ "formErrors": [], "fieldErrors": field_errors }))
    }
}

fn connectivity_snapshot(capabilities: &Value) -> (Option<&Value>, Option<&Value>, Option<&Value>) {
    (
        capabilities.get("connection_transport"),
        capabilities.get("usb"),
        capabilities.get("wifi"),
    )
}

/// The command waiting for the bridge, if any.
fn pending_command_json(device: &PrintDevice) -> Value {
    match &device.pending_command {
        Some(command) => json!({
            "command": command,
            "payload": decrypted_command_payload(command, &device.pending_command_payload),
            "requested_at": device.pending_command_at.map(|at| format!("{at:.3}")),
        }),
        None => Value::Null,
    }
}

fn decrypted_command_payload(command: &str, payload: &Value) -> Value {
    if command != "configure_wifi" {
        return payload.clone();
    }

    let mut map = payload.as_object().cloned().unwrap_or_default();
    let password_enc = map.remove("password_enc");
    let pin_enc = map.remove("printer_pin_enc");

    if let Some(password) = password_enc
        .as_ref()
        .and_then(Value::as_str)
        .and_then(|enc| decrypt_api_key(Some(enc), None))
    {
        map.insert("password".to_owned(), Value::String(password));
    }
    if let Some(pin) = pin_enc
        .as_ref()
        .and_then(Value::as_str)
        .and_then(|enc| decrypt_api_key(Some(enc), None))
    {
        map.insert("printer_pin".to_owned(), Value::String(pin));
    }

    Value::Object(map)
}

/// A string a bridge may send as `null` to clear: the outer `None` means the field was absent.
fn present_nullable_string(
    object: &Map<String, Value>,
    key: &str,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match object.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.chars().count() > max {
                field_errors.insert(key.into(), json!([format!("Expected at most {max} characters")]));
                None
            } else {
                Some(Some(trimmed.to_owned()))
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected a string"]));
            None
        }
    }
}

fn body_object(request: &Request) -> Value {
    serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null)
}

fn invalid(error: Value) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
}
