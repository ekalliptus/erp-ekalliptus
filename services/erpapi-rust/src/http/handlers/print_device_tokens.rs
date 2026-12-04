use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::PrintDevice;
use crate::models::print_device::{generate_agent_token, hash_agent_token, parse_uuid};

/// `POST /api/print/devices/{id}/rotate-token`: issues a fresh agent token and reactivates the device.
pub async fn store(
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
    let raw_token = generate_agent_token();
    let token_hash = hash_agent_token(&raw_token);
    let now = laravel::now().timestamp();

    let updated = db::transaction(async |tx| {
        let Some(device) = db::query!(
            tx,
            "UPDATE print_devices
             SET agent_token_hash = {token_hash},
                 is_active = true,
                 updated_at = {now}
             WHERE id = {device_id}
             RETURNING *"
        )
        .update_returning_as::<PrintDevice>()
        .await?
        else {
            return Ok(None);
        };

        let before_data: Option<Value> = None;
        let after_data = json!({
            "device_name": device.device_name,
            "rotated": true,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'rotate_device_token', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({ "device_id": id });
        emit_erp_event_in_tx(tx, "erp:printer", "device_token_rotated", &event).await?;

        Ok(Some(device))
    })
    .await?;

    match updated {
        Some(device) => Ok(Json(json!({
            "device": device.to_client_json(false),
            "agent_token": raw_token,
        }))
        .into_response()),
        None => Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Perangkat printer tidak ditemukan." })),
        )
            .into_response()),
    }
}
