use laravel::prelude::*;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::touch_print_signal;
use crate::actions::ai_crypto::encrypt_api_key;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::PrintDevice;
use crate::models::print_device::parse_uuid;

const WIFI_ACTIONS: [&str; 2] = ["scan_wifi", "configure_wifi"];
const WIFI_SECURITY_MODES: [&str; 3] = ["wpa2", "wpa", "open"];

/// `POST /api/print/devices/{id}/wifi`: queues a bridge Wi-Fi scan or Wi-Fi provisioning command.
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

    let input = match WifiCommandInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()),
    };

    let (payload, audit_after_extra) = if input.action == "configure_wifi" {
        let ssid = input.ssid.clone().unwrap_or_default();
        let security_mode = input.security_mode.clone().unwrap_or_else(|| "wpa2".to_owned());
        let mut obj = Map::new();
        obj.insert("ssid".to_owned(), Value::String(ssid.clone()));
        obj.insert("security_mode".to_owned(), Value::String(security_mode));

        let has_password = if let Some(pw) = input.password.as_deref().filter(|s| !s.is_empty()) {
            obj.insert("password_enc".to_owned(), Value::String(encrypt_api_key(pw, None)?));
            true
        } else {
            false
        };
        let has_printer_pin = if let Some(pin) = input.printer_pin.as_deref().filter(|s| !s.is_empty()) {
            obj.insert("printer_pin_enc".to_owned(), Value::String(encrypt_api_key(pin, None)?));
            true
        } else {
            false
        };

        (Value::Object(obj), Some((ssid, has_password, has_printer_pin)))
    } else {
        (json!({}), None)
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let updated = db::transaction(async |tx| {
        let Some(device) = db::query!(
            tx,
            "UPDATE print_devices
             SET pending_command = {input.action},
                 pending_command_payload = {payload},
                 pending_command_at = {now},
                 last_command_result = NULL,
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
        let after_data = match &audit_after_extra {
            Some((ssid, has_password, has_printer_pin)) => json!({
                "device_name": device.device_name,
                "command": input.action,
                "ssid": ssid,
                "has_password": has_password,
                "has_printer_pin": has_printer_pin,
            }),
            None => json!({
                "device_name": device.device_name,
                "command": input.action,
            }),
        };
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'device_wifi_command', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "device_id": id,
            "command": input.action,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "device_wifi_command", &event).await?;

        Ok(Some(device))
    })
    .await?;

    match updated {
        Some(device) => {
            touch_print_signal(&format!("wifi:{}", input.action), Some(device.id)).await;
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

struct WifiCommandInput {
    action: String,
    ssid: Option<String>,
    password: Option<String>,
    printer_pin: Option<String>,
    security_mode: Option<String>,
}

impl WifiCommandInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let action = match object.get("action") {
            Some(Value::String(raw)) if WIFI_ACTIONS.contains(&raw.trim()) => Some(raw.trim().to_owned()),
            Some(_) => {
                field_errors.insert("action".into(), json!(["Aksi Wi-Fi tidak valid."]));
                None
            }
            None => {
                field_errors.insert("action".into(), json!(["Aksi Wi-Fi wajib dipilih."]));
                None
            }
        };

        if action.as_deref() == Some("scan_wifi") {
            if !field_errors.is_empty() {
                return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
            }
            return Ok(Self {
                action: "scan_wifi".to_owned(),
                ssid: None,
                password: None,
                printer_pin: None,
                security_mode: None,
            });
        }

        let ssid = match object.get("ssid") {
            Some(Value::String(raw)) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() || trimmed.len() > 32 {
                    field_errors.insert("ssid".into(), json!(["Nama Wi-Fi (SSID) harus 1 sampai 32 karakter."]));
                    None
                } else {
                    Some(trimmed.to_owned())
                }
            }
            Some(_) => {
                field_errors.insert("ssid".into(), json!(["Expected string"]));
                None
            }
            None => {
                if action.as_deref() == Some("configure_wifi") {
                    field_errors.insert("ssid".into(), json!(["Nama Wi-Fi (SSID) wajib diisi."]));
                }
                None
            }
        };

        let explicit_security = match object.get("security_mode") {
            None | Some(Value::Null) => None,
            Some(Value::String(raw)) => {
                let normalized = raw.trim().to_ascii_lowercase();
                if WIFI_SECURITY_MODES.contains(&normalized.as_str()) {
                    Some(normalized)
                } else {
                    field_errors.insert(
                        "security_mode".into(),
                        json!(["Mode keamanan harus wpa2, wpa, atau open."]),
                    );
                    None
                }
            }
            Some(_) => {
                field_errors.insert("security_mode".into(), json!(["Expected string"]));
                None
            }
        };

        let password = match object.get("password") {
            None | Some(Value::Null) => None,
            Some(Value::String(raw)) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.chars().count() < 8 || trimmed.chars().count() > 63 {
                    field_errors.insert(
                        "password".into(),
                        json!(["Kata sandi Wi-Fi harus 8 sampai 63 karakter."]),
                    );
                    None
                } else {
                    Some(trimmed.to_owned())
                }
            }
            Some(_) => {
                field_errors.insert("password".into(), json!(["Expected string"]));
                None
            }
        };

        if matches!(explicit_security.as_deref(), Some("wpa2" | "wpa"))
            && password.is_none()
            && !field_errors.contains_key("password")
        {
            field_errors.insert(
                "password".into(),
                json!(["Kata sandi wajib diisi untuk Wi-Fi WPA/WPA2."]),
            );
        }
        if explicit_security.as_deref() == Some("open") && password.is_some() {
            field_errors.insert(
                "password".into(),
                json!(["Wi-Fi terbuka (open) tidak memakai kata sandi."]),
            );
        }

        let security_mode = explicit_security.unwrap_or_else(|| {
            if password.is_some() {
                "wpa2".to_owned()
            } else {
                "open".to_owned()
            }
        });

        let printer_pin = match object.get("printer_pin") {
            None | Some(Value::Null) => None,
            Some(Value::String(raw)) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.chars().count() < 4 || trimmed.chars().count() > 32 {
                    field_errors.insert(
                        "printer_pin".into(),
                        json!(["PIN admin printer harus 4 sampai 32 karakter."]),
                    );
                    None
                } else {
                    Some(trimmed.to_owned())
                }
            }
            Some(_) => {
                field_errors.insert("printer_pin".into(), json!(["Expected string"]));
                None
            }
        };

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            action: action.expect("validated"),
            ssid,
            password,
            printer_pin,
            security_mode: Some(security_mode),
        })
    }
}
