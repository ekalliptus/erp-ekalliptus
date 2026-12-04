use laravel::prelude::*;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::touch_print_signal;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::{AuthenticatedEmployee, Platform};
use crate::models::PrintDevice;
use crate::models::print_device::parse_uuid;

const WA_ACTIONS: [&str; 4] = ["connect_qr", "reset_qr", "pair_link_code", "logout_wa"];

/// `POST /api/print/devices/{id}/whatsapp`: queues a web-only WhatsApp pairing/logout command on the device.
pub async fn store(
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

    if user.platform != Platform::Web {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Kontrol koneksi WhatsApp hanya tersedia melalui aplikasi web." })),
        )
            .into_response());
    }

    let input = match WhatsappCommandInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()),
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();
    let payload = if input.action == "pair_link_code" {
        input
            .phone
            .filter(|digits| !digits.is_empty())
            .map_or_else(|| json!({}), |digits| json!({ "phone": digits }))
    } else {
        json!({})
    };

    let updated = db::transaction(async |tx| {
        let Some(device) = db::query!(
            tx,
            "UPDATE print_devices
             SET pending_command = {input.action},
                 pending_command_payload = {payload},
                 pending_command_at = {now},
                 last_command_result = NULL,
                 openwa_qr_code = NULL,
                 openwa_link_code = NULL,
                 openwa_qr_updated_at = NULL,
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
            "command": input.action,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'device_whatsapp_command', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "device_id": id,
            "command": input.action,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "device_whatsapp_command", &event).await?;

        Ok(Some(device))
    })
    .await?;

    match updated {
        Some(device) => {
            touch_print_signal(&format!("whatsapp:{}", input.action), Some(device.id)).await;
            Ok(Json(json!({
                "device": device.to_client_json(true),
                "queued_command": input.action,
            }))
            .into_response())
        }
        None => Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Perangkat printer tidak ditemukan." })),
        )
            .into_response()),
    }
}

struct WhatsappCommandInput {
    action: String,
    phone: Option<String>,
}

impl WhatsappCommandInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let action = match object
            .get("action")
            .and_then(Value::as_str)
            .filter(|value| WA_ACTIONS.contains(value))
        {
            Some(value) => Some(value.to_owned()),
            None => {
                field_errors.insert(
                    "action".into(),
                    json!([format!("Expected one of {}", WA_ACTIONS.join(", "))]),
                );
                None
            }
        };

        let phone = match object.get("phone") {
            None | Some(Value::Null) => None,
            Some(Value::String(raw)) => {
                let trimmed = raw.trim();
                if trimmed.chars().count() > 24 {
                    field_errors.insert("phone".into(), json!(["Expected at most 24 characters"]));
                    None
                } else {
                    Some(trimmed.chars().filter(char::is_ascii_digit).collect::<String>())
                }
            }
            Some(_) => {
                field_errors.insert("phone".into(), json!(["Expected string"]));
                None
            }
        };

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        let action = action.expect("checked");
        if action == "pair_link_code" {
            let valid_len = phone.as_ref().is_some_and(|digits| (10..=16).contains(&digits.len()));
            if !valid_len {
                return Err(json!({
                    "formErrors": ["Nomor WhatsApp wajib diisi (10-16 digit, format 628xxx)."],
                    "fieldErrors": {},
                }));
            }
        }

        Ok(Self { action, phone })
    }
}
