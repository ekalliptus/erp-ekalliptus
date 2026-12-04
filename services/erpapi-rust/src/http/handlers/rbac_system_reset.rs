use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use super::rbac_employees::forbidden;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::system_reset::{execute, preview};
use crate::http::guards::AuthenticatedEmployee;

/// `GET /api/rbac/system/reset-preview`: how many rows a reset would delete, and what it would keep.
pub async fn reset_preview(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya role Owner yang dapat mengakses reset data sistem.",
        ));
    }

    Ok(Json(preview().await?).into_response())
}

/// `POST /api/rbac/system/reset-data`: wipes every operational table, at most three times a minute per employee.
pub async fn reset_data(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden("Forbidden: hanya role Owner yang dapat mereset data sistem."));
    }
    if !reset_allowed(user.employee.id) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Terlalu banyak permintaan reset. Coba lagi dalam 1 menit." })),
        )
            .into_response());
    }

    let body = body_of(&request);
    let phrase = body["confirm_phrase"].as_str().map(str::trim);
    if phrase != Some("RESET SEMUA DATA") {
        return Ok(invalid(
            json!({ "formErrors": [], "fieldErrors": { "confirm_phrase": ["Ketik RESET SEMUA DATA untuk mengonfirmasi."] } }),
        ));
    }

    Ok(Json(execute(user.employee.id, user.platform.as_str()).await?).into_response())
}

/// Up to three resets a minute for each employee, kept in memory like the Node.js service keeps it.
static RESET_COUNTS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (u8, i64)>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

fn reset_allowed(employee: Uuid) -> bool {
    let now = laravel::now().timestamp().as_second();
    let mut counts = RESET_COUNTS.lock().expect("reset limit map");
    let (count, reset_at) = counts.entry(employee.to_string()).or_insert((0, now + 60));
    if now >= *reset_at {
        *count = 0;
        *reset_at = now + 60;
    }
    if *count >= 3 {
        return false;
    }
    *count += 1;
    true
}
