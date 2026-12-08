use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Map, Value, json};

use crate::actions::finance::unique_constraint_name;
use crate::actions::rate_limit::{check_rate_limit, client_ip};
use crate::actions::supabase_admin::{EnsureSupabaseUserInput, ensure_confirmed_supabase_user};
use crate::config::services::Supabase;
use crate::http::guards::{AuthenticatedEmployee, verify_supabase_token};
use crate::http::handlers::print_jobs::parse_required_string;
use crate::http::handlers::rbac_employees_input::{body_of, invalid, parse_username};
use crate::models::print_device::hash_agent_token;

const RATE_WINDOW_MS: i64 = 60_000;
const ERR_TOO_MANY_ATTEMPTS: &str = "Terlalu banyak percobaan. Coba lagi sebentar.";
const ERR_TOO_MANY_ACTIVATIONS: &str = "Terlalu banyak percobaan aktivasi. Coba lagi sebentar.";
const ERR_CODE_NOT_FOUND: &str = "Kode aktivasi tidak ditemukan atau sudah digunakan.";
const ERR_ALREADY_LINKED: &str = "Akun karyawan ini sudah aktif dan tertaut.";
const ERR_EMPLOYEE_INACTIVE: &str = "Akun karyawan ini sedang dinonaktifkan. Hubungi owner/HR.";
const ERR_USERNAME_TAKEN: &str = "Username sudah dipakai karyawan lain.";

#[derive(db::FromRow)]
struct ClaimPreviewRow {
    employee_code: String,
    full_name: String,
    email: String,
    username: Option<String>,
    is_active: bool,
    auth_user_id: Option<String>,
    role_code: String,
    role_name: String,
}

#[derive(db::FromRow)]
struct ActivateEmployeeRow {
    id: Uuid,
    employee_code: String,
    full_name: String,
    email: String,
    username: Option<String>,
    is_active: bool,
    auth_user_id: Option<String>,
}

#[derive(db::FromRow)]
struct ActivatedRow {
    id: Uuid,
    email: String,
    employee_code: String,
}

#[derive(db::FromRow)]
struct ClaimedRow {
    id: Uuid,
    employee_code: String,
}

#[derive(db::FromRow)]
struct ExistingClaimRow {
    auth_user_id: Option<String>,
    is_active: bool,
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn enforce_rate_limit(
    request: &Request,
    prefix: &str,
    limit: u32,
    message: &str,
) -> laravel::Result<Option<Response>> {
    let key = format!("{prefix}:{}", client_ip(request));
    if check_rate_limit(&key, limit, RATE_WINDOW_MS).await? {
        Ok(None)
    } else {
        Ok(Some(json_error(StatusCode::TOO_MANY_REQUESTS, message)))
    }
}

fn parse_json_object(request: &Request) -> Result<Map<String, Value>, Response> {
    let body = body_of(request);
    match body.as_object() {
        Some(object) => Ok(object.clone()),
        None => Err(invalid(json!({
            "formErrors": ["Expected an object"],
            "fieldErrors": {}
        }))),
    }
}

fn parse_required_username(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<String> {
    let Some(raw) = object.get("username") else {
        field_errors.insert("username".into(), json!(["Required"]));
        return None;
    };
    if raw.is_null() {
        field_errors.insert("username".into(), json!(["Expected string"]));
        return None;
    }
    match parse_username(object, field_errors) {
        Some(Some(username)) => Some(username),
        Some(None) => {
            field_errors.insert("username".into(), json!(["Required"]));
            None
        }
        None => None,
    }
}

fn parse_required_password(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<String> {
    match object.get("password").and_then(Value::as_str) {
        Some(raw) => {
            let count = raw.chars().count();
            if !(8..=128).contains(&count) {
                field_errors.insert("password".into(), json!(["Expected 8..=128 characters"]));
                None
            } else {
                Some(raw.to_owned())
            }
        }
        None => {
            field_errors.insert("password".into(), json!(["Required"]));
            None
        }
    }
}

fn validation_failure(field_errors: Map<String, Value>) -> Response {
    invalid(json!({ "formErrors": [], "fieldErrors": field_errors }))
}

fn validate_activation_status(auth_user_id: Option<&str>, is_active: bool) -> Option<Response> {
    if auth_user_id.is_some_and(|s| !s.is_empty()) {
        return Some(json_error(StatusCode::CONFLICT, ERR_ALREADY_LINKED));
    }
    if !is_active {
        return Some(json_error(StatusCode::FORBIDDEN, ERR_EMPLOYEE_INACTIVE));
    }
    None
}

fn extract_bearer_token(request: &Request) -> Option<&str> {
    let header = request.header("authorization")?;
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))?
        .trim();
    (!token.is_empty()).then_some(token)
}

fn hash_activation_code(code: &str) -> String {
    hash_agent_token(&code.trim().to_uppercase())
}

/// `POST /api/auth/username-lookup`: public login email lookup for active employees by username.
pub async fn username_lookup(request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_rate_limit(&request, "lookup", 10, ERR_TOO_MANY_ATTEMPTS).await? {
        return Ok(limited);
    }

    let object = match parse_json_object(&request) {
        Ok(object) => object,
        Err(response) => return Ok(response),
    };

    let mut field_errors = Map::new();
    let username = parse_required_username(&object, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(validation_failure(field_errors));
    }
    let username = username.expect("validated");

    let email = db::query!("SELECT email FROM employees WHERE username = {username} AND is_active = true LIMIT 1")
        .scalar::<String>()
        .await?;

    Ok(Json(json!({ "email": email })).into_response())
}

/// `POST /api/auth/claim-preview`: validates an activation code and previews employee onboarding details.
pub async fn claim_preview(request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_rate_limit(&request, "claim-preview", 12, ERR_TOO_MANY_ATTEMPTS).await? {
        return Ok(limited);
    }

    let object = match parse_json_object(&request) {
        Ok(object) => object,
        Err(response) => return Ok(response),
    };

    let mut field_errors = Map::new();
    let code = parse_required_string(&object, "code", 6, 32, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(validation_failure(field_errors));
    }
    let code_hash = hash_activation_code(&code.expect("validated"));

    let row = db::query!(
        "SELECT e.employee_code, e.full_name, e.email, e.username, e.is_active, e.auth_user_id,
                r.code AS role_code, r.name AS role_name
         FROM employees e
         INNER JOIN roles r ON r.id = e.role_id
         WHERE e.claim_code_hash = {code_hash}
         LIMIT 1"
    )
    .select_one_as::<ClaimPreviewRow>()
    .await?;

    let Some(row) = row else {
        return Ok(json_error(StatusCode::NOT_FOUND, ERR_CODE_NOT_FOUND));
    };
    if let Some(status_error) = validate_activation_status(row.auth_user_id.as_deref(), row.is_active) {
        return Ok(status_error);
    }

    Ok(Json(json!({
        "valid": true,
        "employee": {
            "employee_code": row.employee_code,
            "full_name": row.full_name,
            "email": row.email,
            "username": row.username,
            "role_code": row.role_code,
            "role_name": row.role_name,
        }
    }))
    .into_response())
}

/// `POST /api/auth/activate-account`: creates/confirms a Supabase Auth user, links employee, and writes an audit log.
pub async fn activate_account(request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_rate_limit(&request, "activate", 5, ERR_TOO_MANY_ACTIVATIONS).await? {
        return Ok(limited);
    }

    let platform = if request.header("x-platform") == Some("flutter") {
        "flutter"
    } else {
        "web"
    };

    let object = match parse_json_object(&request) {
        Ok(object) => object,
        Err(response) => return Ok(response),
    };

    let mut field_errors = Map::new();
    let code = parse_required_string(&object, "code", 6, 32, &mut field_errors);
    let password = parse_required_password(&object, &mut field_errors);
    let requested_username = parse_username(&object, &mut field_errors).flatten();
    if !field_errors.is_empty() {
        return Ok(validation_failure(field_errors));
    }

    let code_hash = hash_activation_code(&code.expect("validated"));
    let password = password.expect("validated");

    let emp = db::query!(
        "SELECT id, employee_code, full_name, email, username, is_active, auth_user_id
         FROM employees
         WHERE claim_code_hash = {code_hash}
         LIMIT 1"
    )
    .select_one_as::<ActivateEmployeeRow>()
    .await?;

    let Some(emp) = emp else {
        return Ok(json_error(StatusCode::NOT_FOUND, ERR_CODE_NOT_FOUND));
    };
    if let Some(status_error) = validate_activation_status(emp.auth_user_id.as_deref(), emp.is_active) {
        return Ok(status_error);
    }

    let next_username = if emp.username.as_deref().is_none_or(str::is_empty) {
        requested_username
    } else {
        None
    };

    if let Some(ref uname) = next_username {
        let duplicate = db::query!("SELECT id FROM employees WHERE lower(username) = {uname} LIMIT 1")
            .scalar::<Uuid>()
            .await?;
        if duplicate.is_some() {
            return Ok(json_error(StatusCode::CONFLICT, ERR_USERNAME_TAKEN));
        }
    }

    let supa_user = match ensure_confirmed_supabase_user(EnsureSupabaseUserInput {
        email: &emp.email,
        password: &password,
        full_name: &emp.full_name,
        employee_code: &emp.employee_code,
    })
    .await
    {
        Ok(user) => user,
        Err(_) => {
            return Ok(json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal mengaktifkan akun login. Silakan coba lagi atau hubungi admin.",
            ));
        }
    };

    let emp_id = emp.id;
    let supa_id = supa_user.id.as_str();
    let next_username_ref = next_username.as_deref();
    let username_set = next_username.is_some();

    let tx_result = db::transaction(async |tx| {
        let claimed = db::query!(
            tx,
            "UPDATE employees
             SET auth_user_id = {supa_id},
                 claim_code_hash = NULL,
                 username = COALESCE({next_username_ref}, username)
             WHERE id = {emp_id} AND auth_user_id IS NULL
             RETURNING id, email, employee_code"
        )
        .update_returning_as::<ActivatedRow>()
        .await?;

        let Some(row) = claimed else {
            return Ok(None);
        };

        let actor_id = row.id;
        let entity_id = row.id.to_string();
        let after_data = json!({
            "employee_code": row.employee_code,
            "username_set": username_set,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor_id}, {platform}, 'auth', 'activate_account', {entity_id}, {after_data})"
        )
        .insert()
        .await?;

        Ok(Some(row))
    })
    .await;

    let claimed = match tx_result {
        Ok(Some(row)) => row,
        Ok(None) => return Ok(json_error(StatusCode::CONFLICT, "Akun karyawan ini sudah diklaim.")),
        Err(error) => {
            if unique_constraint_name(&error).is_some() {
                return Ok(json_error(StatusCode::CONFLICT, ERR_USERNAME_TAKEN));
            }
            return Err(error);
        }
    };

    Ok(Json(json!({
        "activated": true,
        "email": claimed.email,
        "employee_id": claimed.id,
        "employee_code": claimed.employee_code,
    }))
    .into_response())
}

/// `POST /api/auth/claim`: links an authenticated Supabase session (with email claim) using an activation code.
pub async fn claim(request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_rate_limit(&request, "claim", 5, ERR_TOO_MANY_ATTEMPTS).await? {
        return Ok(limited);
    }

    let Some(token) = extract_bearer_token(&request) else {
        return Ok(json_error(
            StatusCode::UNAUTHORIZED,
            "Unauthorized: missing Bearer token.",
        ));
    };

    let config = laravel::config();
    let supabase = config.section::<Supabase>();
    let (Some(secret), Some(issuer)) = (supabase.session_secret(), supabase.session_issuer()) else {
        return Ok(json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Authentication service is not configured.",
        ));
    };

    let verified = verify_supabase_token(token, &secret, &issuer);
    let Some((sub, email)) = verified.and_then(|session| {
        session
            .email
            .filter(|e| !e.is_empty())
            .filter(|_| !session.auth_user_id.is_empty())
            .map(|e| (session.auth_user_id, e))
    }) else {
        return Ok(json_error(
            StatusCode::UNAUTHORIZED,
            "Unauthorized: token tanpa identitas email.",
        ));
    };

    let object = match parse_json_object(&request) {
        Ok(object) => object,
        Err(response) => return Ok(response),
    };

    let mut field_errors = Map::new();
    let code = parse_required_string(&object, "code", 6, 32, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(validation_failure(field_errors));
    }
    let code_hash = hash_activation_code(&code.expect("validated"));

    let platform = match request.header("x-platform") {
        Some("flutter") => "flutter",
        Some("system") => "system",
        _ => "web",
    };

    let claimed = db::transaction(async |tx| {
        let claimed = db::query!(
            tx,
            "UPDATE employees
             SET auth_user_id = {sub}, claim_code_hash = NULL
             WHERE lower(email) = {email}
               AND auth_user_id IS NULL
               AND is_active = true
               AND claim_code_hash = {code_hash}
             RETURNING id, employee_code"
        )
        .update_returning_as::<ClaimedRow>()
        .await?;

        if let Some(ref row) = claimed {
            let actor_id = row.id;
            let entity_id = row.id.to_string();
            let after_data = json!({
                "employee_code": row.employee_code,
            });
            db::query!(
                tx,
                "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
                 VALUES ({actor_id}, {platform}, 'auth', 'claim_employee_account', {entity_id}, {after_data})"
            )
            .insert()
            .await?;
        }

        Ok(claimed)
    })
    .await?;

    let Some(claimed) = claimed else {
        let existing = db::query!("SELECT auth_user_id, is_active FROM employees WHERE lower(email) = {email} LIMIT 1")
            .select_one_as::<ExistingClaimRow>()
            .await?;
        if let Some(ref row) = existing {
            if !row.is_active {
                return Ok(json_error(StatusCode::FORBIDDEN, ERR_EMPLOYEE_INACTIVE));
            }
            if row.auth_user_id.as_deref().is_some_and(|id| !id.is_empty()) {
                return Ok(json_error(
                    StatusCode::CONFLICT,
                    "Karyawan ini sudah diklaim akun lain.",
                ));
            }
        }
        return Ok(json_error(
            StatusCode::FORBIDDEN,
            "Kode aktivasi tidak cocok dengan email ini.",
        ));
    };

    Ok(Json(json!({
        "claimed": true,
        "employee_id": claimed.id,
        "employee_code": claimed.employee_code,
    }))
    .into_response())
}

/// `POST /api/me/username`: updates the authenticated caller's username, mapping uniqueness conflicts to 409.
pub async fn set_username(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let object = match parse_json_object(&request) {
        Ok(object) => object,
        Err(response) => return Ok(response),
    };

    let mut field_errors = Map::new();
    let username = parse_required_username(&object, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(validation_failure(field_errors));
    }
    let username = username.expect("validated");

    let employee_id = user.employee.id;
    let updated = db::query!("UPDATE employees SET username = {username} WHERE id = {employee_id} RETURNING username")
        .scalar::<String>()
        .await;

    match updated {
        Ok(saved) => Ok(Json(json!({ "username": saved })).into_response()),
        Err(error) => {
            if unique_constraint_name(&error).is_some() {
                return Ok(json_error(StatusCode::CONFLICT, ERR_USERNAME_TAKEN));
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::{hash_activation_code, parse_required_password, parse_required_username};

    #[test]
    fn required_username_rejects_missing_or_null() {
        let mut errors = Map::new();
        assert!(parse_required_username(&Map::new(), &mut errors).is_none());
        assert!(errors.contains_key("username"));

        let mut null_errors = Map::new();
        let obj: Map<String, Value> = serde_json::from_value(json!({ "username": null })).expect("obj");
        assert!(parse_required_username(&obj, &mut null_errors).is_none());
        assert!(null_errors.contains_key("username"));
    }

    #[test]
    fn password_is_not_trimmed_and_enforces_bounds() {
        let mut errors = Map::new();
        let obj: Map<String, Value> = serde_json::from_value(json!({ "password": "        " })).expect("obj");
        assert_eq!(parse_required_password(&obj, &mut errors).as_deref(), Some("        "));
        assert!(errors.is_empty());

        let short: Map<String, Value> = serde_json::from_value(json!({ "password": "1234567" })).expect("obj");
        assert!(parse_required_password(&short, &mut errors).is_none());
        assert!(errors.contains_key("password"));
    }

    #[test]
    fn activation_code_hash_normalizes_case_and_whitespace() {
        assert_eq!(hash_activation_code("  ab12cd  "), hash_activation_code("AB12CD"));
    }
}
