use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Map, Value, json};

/// Reads the request body the way the Node.js service does: anything that is not JSON becomes `null`.
pub(super) fn body_of(request: &Request) -> Value {
    serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null)
}

pub(super) fn invalid(error: Value) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
}

/// A working email, stored in lower case.
pub(super) fn parse_email(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<String> {
    let valid = match object.get("email").and_then(Value::as_str) {
        Some(raw) => {
            let email = raw.trim().to_ascii_lowercase();
            !email.is_empty()
                && !email.contains(char::is_whitespace)
                && match email.split_once('@') {
                    Some((local, domain)) => {
                        !local.is_empty()
                            && !domain.is_empty()
                            && !domain.starts_with('.')
                            && !domain.ends_with('.')
                            && !domain.contains("..")
                            && domain
                                .rsplit_once('.')
                                .is_some_and(|(host, _)| !host.is_empty() && !host.contains('@'))
                    }
                    None => false,
                }
        }
        None => false,
    };
    if valid {
        Some(object["email"].as_str().expect("string").trim().to_ascii_lowercase())
    } else {
        field_errors.insert("email".into(), json!(["Expected an email address"]));
        None
    }
}

/// A login name: 3 to 24 characters of lower-case letters, digits, dots, and underscores.
pub(super) fn parse_username(
    object: &Map<String, Value>,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match object.get("username") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let username = raw.trim().to_ascii_lowercase();
            let count = username.chars().count();
            if (3..=24).contains(&count)
                && username
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_')
            {
                Some(Some(username))
            } else {
                field_errors.insert(
                    "username".into(),
                    json!(["3 to 24 characters: lower-case letters, digits, dots, and underscores"]),
                );
                None
            }
        }
        Some(_) => {
            field_errors.insert(
                "username".into(),
                json!(["3 to 24 characters: lower-case letters, digits, dots, and underscores"]),
            );
            None
        }
    }
}

/// A field that must be a UUID, when it is present.
pub(super) fn parse_uuid_field(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<Uuid> {
    match object
        .get(key)
        .and_then(Value::as_str)
        .and_then(crate::models::print_device::parse_uuid)
    {
        Some(uuid) => Some(uuid),
        None => {
            field_errors.insert(key.into(), json!(["Expected a UUID"]));
            None
        }
    }
}

/// Maps a uniqueness violation on employees to the message the Node.js service answers with.
pub(super) fn employee_conflict(error: &laravel::Error) -> Option<&'static str> {
    let text = error.to_string();
    if !text.contains("duplicate key value violates unique constraint") {
        return None;
    }

    // Only the constraint name decides: the SQL text also lists column names, which would match every case.
    let constraint = text.split("unique constraint \"").nth(1)?.split('"').next()?;
    match constraint {
        c if c.ends_with("employee_code_unique") => Some("Kode karyawan sudah digunakan karyawan lain."),
        c if c.ends_with("email_unique") => Some("Email kerja sudah terdaftar pada karyawan lain."),
        c if c.ends_with("username_unique") => Some("Username sudah dipakai karyawan lain."),
        _ => Some("Data karyawan duplikat dengan karyawan yang sudah ada."),
    }
}
