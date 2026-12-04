use laravel::http::client;
use laravel::time::ToSpan;
use serde_json::{Value, json};

use crate::config::services::Storage;

const ADMIN_TIMEOUT_SECS: i64 = 10;
const LIST_PER_PAGE: usize = 200;
const MAX_LIST_PAGES: usize = 10;

/// Minimal user record returned by the Supabase Auth Admin API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupabaseAdminUser {
    pub id: String,
    pub email: Option<String>,
}

/// Parameters required to create or confirm-update a Supabase Auth user.
#[derive(Debug, Clone, Copy)]
pub struct EnsureSupabaseUserInput<'a> {
    pub email: &'a str,
    pub password: &'a str,
    pub full_name: &'a str,
    pub employee_code: &'a str,
}

fn supabase_admin_credentials() -> laravel::Result<(String, String)> {
    let config = laravel::config();
    let storage = config.section::<Storage>();
    let base_url = storage
        .internal_url
        .as_deref()
        .or(storage.public_url.as_deref())
        .map(str::trim)
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let service_role_key = storage
        .service_role_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    match (base_url, service_role_key) {
        (Some(base), Some(key)) => Ok((base, key)),
        _ => Err(laravel::Error::msg("Supabase admin credentials not configured.")),
    }
}

/// Extracts a Supabase Auth user record from either `{ "user": { ... } }` or a flat user object.
pub fn extract_user_record(value: &Value) -> Option<SupabaseAdminUser> {
    let candidate = match value.get("user") {
        Some(user) if user.is_object() => user,
        _ if value.is_object() => value,
        _ => return None,
    };

    let id = candidate.get("id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }

    let email = candidate
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    Some(SupabaseAdminUser {
        id: id.to_owned(),
        email,
    })
}

fn admin_error_message(raw: &str, status: u16) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
        for key in ["msg", "error_description", "error", "message"] {
            if let Some(text) = parsed.get(key).and_then(Value::as_str).map(str::trim)
                && !text.is_empty()
            {
                return text.to_owned();
            }
        }
    }

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        format!("HTTP {status}")
    } else {
        trimmed.to_owned()
    }
}

async fn find_supabase_user_by_email(
    base_url: &str,
    service_role_key: &str,
    target_email: &str,
) -> laravel::Result<Option<SupabaseAdminUser>> {
    let target = target_email.trim().to_lowercase();
    let bearer = format!("Bearer {service_role_key}");

    for page in 1..=MAX_LIST_PAGES {
        let url = format!("{base_url}/auth/v1/admin/users?page={page}&per_page={LIST_PER_PAGE}");
        let response = client::get(&url)
            .timeout(ADMIN_TIMEOUT_SECS.seconds())
            .header("apikey", service_role_key)
            .header("authorization", &bearer)
            .await?;

        if !response.successful() {
            return Ok(None);
        }

        let Ok(payload) = response.json::<Value>() else {
            return Ok(None);
        };
        let Some(users) = payload.get("users").and_then(Value::as_array) else {
            return Ok(None);
        };

        for item in users {
            if let Some(user) = extract_user_record(item)
                && user.email.as_deref().map(str::to_lowercase).as_deref() == Some(target.as_str())
            {
                return Ok(Some(user));
            }
        }

        if users.len() < LIST_PER_PAGE {
            break;
        }
    }

    Ok(None)
}

/// Ensures a confirmed Supabase Auth user exists for an activated employee, creating or updating on 422.
pub async fn ensure_confirmed_supabase_user(input: EnsureSupabaseUserInput<'_>) -> laravel::Result<SupabaseAdminUser> {
    let (base_url, service_role_key) = supabase_admin_credentials()?;
    let bearer = format!("Bearer {service_role_key}");
    let create_url = format!("{base_url}/auth/v1/admin/users");
    let user_metadata = json!({
        "full_name": input.full_name,
        "employee_code": input.employee_code,
    });

    let create_response = client::post(&create_url)
        .timeout(ADMIN_TIMEOUT_SECS.seconds())
        .header("apikey", &service_role_key)
        .header("authorization", &bearer)
        .json(json!({
            "email": input.email,
            "password": input.password,
            "email_confirm": true,
            "user_metadata": user_metadata,
        }))
        .await?;

    if create_response.successful() {
        let payload: Value = create_response.json()?;
        return extract_user_record(&payload)
            .ok_or_else(|| laravel::Error::msg("Supabase admin createUser did not return user id."));
    }

    let status = create_response.status().as_u16();
    let raw = create_response.text();
    let message = admin_error_message(&raw, status);
    let lower = message.to_lowercase();
    let already_exists =
        status == 422 || lower.contains("already") || lower.contains("registered") || lower.contains("exists");

    if !already_exists {
        return Err(laravel::Error::msg(format!("Gagal membuat akun auth: {message}")));
    }

    let Some(existing) = find_supabase_user_by_email(&base_url, &service_role_key, input.email).await? else {
        return Err(laravel::Error::msg(
            "Akun email sudah terdaftar di Auth, tetapi gagal ditemukan saat sinkronisasi.",
        ));
    };

    let update_url = format!("{base_url}/auth/v1/admin/users/{}", existing.id);
    let update_response = client::put(&update_url)
        .timeout(ADMIN_TIMEOUT_SECS.seconds())
        .header("apikey", &service_role_key)
        .header("authorization", &bearer)
        .json(json!({
            "password": input.password,
            "email_confirm": true,
            "user_metadata": user_metadata,
        }))
        .await?;

    if !update_response.successful() {
        let upd_status = update_response.status().as_u16();
        let upd_raw = update_response.text();
        let upd_message = admin_error_message(&upd_raw, upd_status);
        return Err(laravel::Error::msg(format!(
            "Gagal memperbarui password akun auth: {upd_message}"
        )));
    }

    let updated = update_response
        .json::<Value>()
        .ok()
        .and_then(|payload| extract_user_record(&payload))
        .unwrap_or(existing);

    Ok(updated)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{admin_error_message, extract_user_record};

    #[test]
    fn extracts_user_from_wrapped_or_flat_payload() {
        let wrapped = json!({ "user": { "id": "u-1", "email": " a@b.com " } });
        let flat = json!({ "id": "u-2" });
        let missing = json!({ "id": "   " });

        assert_eq!(
            extract_user_record(&wrapped).map(|u| (u.id, u.email)),
            Some(("u-1".into(), Some("a@b.com".into())))
        );
        assert_eq!(
            extract_user_record(&flat).map(|u| (u.id, u.email)),
            Some(("u-2".into(), None))
        );
        assert!(extract_user_record(&missing).is_none());
    }

    #[test]
    fn picks_supabase_error_fields_before_http_fallback() {
        assert_eq!(
            admin_error_message(r#"{"msg":"User already registered"}"#, 422),
            "User already registered"
        );
        assert_eq!(
            admin_error_message(r#"{"error_description":"Bad token"}"#, 401),
            "Bad token"
        );
        assert_eq!(admin_error_message("", 502), "HTTP 502");
    }
}
