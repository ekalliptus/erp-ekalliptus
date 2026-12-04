use laravel::prelude::*;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::touch_print_signal;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::{AuthenticatedEmployee, Platform};
use crate::models::PrintDevice;
use crate::models::print_device::{DEFAULT_PRINTER_MODEL, generate_agent_token, hash_agent_token, parse_uuid};

/// `GET /api/print/devices`: lists registered print devices newest first, gating pairing codes.
pub async fn index(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Json<Value>> {
    let include_pairing = user.platform == Platform::Web
        && (user.permissions.contains("printer:create") || user.permissions.contains("printer:update"));

    let rows = db::query!("SELECT * FROM print_devices ORDER BY created_at DESC")
        .select_as::<PrintDevice>()
        .await?;

    Ok(Json(json!({
        "devices": rows.iter().map(|row| row.to_client_json(include_pairing)).collect::<Vec<_>>()
    })))
}

/// `POST /api/print/devices`: registers a new print device and returns its one-time raw agent token.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreateDeviceInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()),
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let raw_token = generate_agent_token();
    let token_hash = hash_agent_token(&raw_token);
    let now = laravel::now().timestamp();

    let created = db::transaction(async |tx| {
        let device = db::query!(
            tx,
            "INSERT INTO print_devices (device_name, host, mdns_host, model, agent_token_hash, created_by, created_at, updated_at)
             VALUES ({input.device_name}, {input.host}, {input.mdns_host}, {input.model}, {token_hash}, {actor}, {now}, {now})
             RETURNING *"
        )
        .insert_returning_as::<PrintDevice>()
        .await?
        .expect("insert returning returns the new device");

        let entity_id = device.id.to_string();
        let after_data = json!({
            "device_name": device.device_name,
            "host": device.host,
            "mdns_host": device.mdns_host,
            "model": device.model,
        });
        let before_data: Option<Value> = None;

        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'register_device', {entity_id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "device_id": entity_id,
            "device_name": device.device_name,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "device_registered", &event).await?;

        Ok(device)
    })
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "device": created.to_client_json(false),
            "agent_token": raw_token,
        })),
    )
        .into_response())
}

/// `PATCH /api/print/devices/{id}`: partially updates device config and records before/after snapshots.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(device_id) = parse_uuid(&id) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "ID perangkat printer tidak valid." })),
        )
            .into_response());
    };

    let input = match UpdateDeviceInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()),
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let updated = db::transaction(async |tx| {
        let Some(existing) = db::query!(tx, "SELECT * FROM print_devices WHERE id = {device_id} LIMIT 1")
            .select_one_as::<PrintDevice>()
            .await?
        else {
            return Ok(None);
        };

        let next_name = input.device_name.unwrap_or_else(|| existing.device_name.clone());
        let next_host = match input.host {
            Some(value) => value,
            None => existing.host.clone(),
        };
        let next_mdns = match input.mdns_host {
            Some(value) => value,
            None => existing.mdns_host.clone(),
        };
        let next_model = input.model.unwrap_or_else(|| existing.model.clone());
        let next_active = input.is_active.unwrap_or(existing.is_active);
        let next_dry_run = input.dry_run_mode.unwrap_or(existing.dry_run_mode);

        let device = db::query!(
            tx,
            "UPDATE print_devices
             SET device_name = {next_name},
                 host = {next_host},
                 mdns_host = {next_mdns},
                 model = {next_model},
                 is_active = {next_active},
                 dry_run_mode = {next_dry_run},
                 updated_at = {now}
             WHERE id = {device_id}
             RETURNING *"
        )
        .update_returning_as::<PrintDevice>()
        .await?
        .expect("existing device must still exist in transaction");

        let before_data = json!({
            "device_name": existing.device_name,
            "host": existing.host,
            "mdns_host": existing.mdns_host,
            "model": existing.model,
            "is_active": existing.is_active,
            "dry_run_mode": existing.dry_run_mode,
        });
        let after_data = json!({
            "device_name": device.device_name,
            "host": device.host,
            "mdns_host": device.mdns_host,
            "model": device.model,
            "is_active": device.is_active,
            "dry_run_mode": device.dry_run_mode,
        });

        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'update_device', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "device_id": id,
            "device_name": device.device_name,
            "dry_run_mode": device.dry_run_mode,
            "is_active": device.is_active,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "device_updated", &event).await?;

        Ok(Some(device))
    })
    .await?;

    match updated {
        Some(device) => {
            touch_print_signal("device_updated", Some(device.id)).await;
            Ok(Json(json!({ "device": device.to_client_json(false) })).into_response())
        }
        None => Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Perangkat printer tidak ditemukan." })),
        )
            .into_response()),
    }
}

/// `DELETE /api/print/devices/{id}`: detaches linked jobs/outbox rows and deletes the device.
pub async fn destroy(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(device_id) = parse_uuid(&id) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "ID perangkat printer tidak valid." })),
        )
            .into_response());
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let deleted = db::transaction(async |tx| {
        let Some(existing) = db::query!(tx, "SELECT * FROM print_devices WHERE id = {device_id} LIMIT 1")
            .select_one_as::<PrintDevice>()
            .await?
        else {
            return Ok(false);
        };

        db::query!(
            tx,
            "UPDATE print_jobs SET device_id = NULL, updated_at = {now} WHERE device_id = {device_id}"
        )
        .update()
        .await?;
        db::query!(
            tx,
            "UPDATE print_wa_outbox SET device_id = NULL WHERE device_id = {device_id}"
        )
        .update()
        .await?;
        db::query!(tx, "DELETE FROM print_devices WHERE id = {device_id}")
            .delete()
            .await?;

        let before_data = json!({
            "device_name": existing.device_name,
            "host": existing.host,
            "mdns_host": existing.mdns_host,
        });
        let after_data: Option<Value> = None;

        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'delete_device', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "device_id": id,
            "device_name": existing.device_name,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "device_deleted", &event).await?;

        Ok(true)
    })
    .await?;

    if !deleted {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Perangkat printer tidak ditemukan." })),
        )
            .into_response());
    }

    Ok(Json(json!({ "ok": true, "id": id })).into_response())
}

struct CreateDeviceInput {
    device_name: String,
    host: Option<String>,
    mdns_host: Option<String>,
    model: String,
}

impl CreateDeviceInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let device_name = required_trimmed_string(object, "device_name", 2, 120, &mut field_errors);
        let host = optional_nullable_string(object, "host", 120, &mut field_errors);
        let mdns_host = optional_nullable_string(object, "mdns_host", 160, &mut field_errors);
        let model = optional_nullable_string(object, "model", 120, &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            device_name: device_name.expect("checked"),
            host,
            mdns_host,
            model: model.unwrap_or_else(|| DEFAULT_PRINTER_MODEL.to_owned()),
        })
    }
}

struct UpdateDeviceInput {
    device_name: Option<String>,
    host: Option<Option<String>>,
    mdns_host: Option<Option<String>>,
    model: Option<String>,
    is_active: Option<bool>,
    dry_run_mode: Option<bool>,
}

impl UpdateDeviceInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let device_name = optional_non_null_string(object, "device_name", 2, 120, &mut field_errors);
        let host = patch_nullable_string(object, "host", 120, &mut field_errors);
        let mdns_host = patch_nullable_string(object, "mdns_host", 160, &mut field_errors);
        let model = optional_non_null_string(object, "model", 0, 120, &mut field_errors);
        let is_active = optional_bool(object, "is_active", &mut field_errors);
        let dry_run_mode = optional_bool(object, "dry_run_mode", &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            device_name,
            host,
            mdns_host,
            model,
            is_active,
            dry_run_mode,
        })
    }
}

fn required_trimmed_string(
    object: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key).and_then(Value::as_str) {
        Some(raw) => {
            let trimmed = raw.trim();
            let count = trimmed.chars().count();
            if count < min || count > max {
                field_errors.insert(key.into(), json!([format!("Expected {min}..={max} characters")]));
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

fn optional_nullable_string(
    object: &Map<String, Value>,
    key: &str,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.chars().count() > max {
                field_errors.insert(key.into(), json!([format!("Expected at most {max} characters")]));
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn optional_non_null_string(
    object: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            let count = trimmed.chars().count();
            if count < min || count > max {
                field_errors.insert(key.into(), json!([format!("Expected {min}..={max} characters")]));
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn patch_nullable_string(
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
            } else if trimmed.is_empty() {
                Some(None)
            } else {
                Some(Some(trimmed.to_owned()))
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn optional_bool(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<bool> {
    match object.get(key) {
        None => None,
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected boolean"]));
            None
        }
    }
}
