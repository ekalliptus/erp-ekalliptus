use laravel::prelude::*;
use laravel::{db, http::Request};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

use super::rbac_employees_input::{body_of, employee_conflict, invalid, parse_email, parse_username, parse_uuid_field};
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{
    invalid_job_id_response, parse_optional_bool, parse_optional_nullable_string, parse_required_rupiah,
    parse_required_string,
};
use crate::models::Employee;

/// `POST /api/rbac/employees`: adds an employee, optionally with a one-time activation code for their login.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let employee_code = parse_required_string(object, "employee_code", 2, 32, &mut field_errors);
    let full_name = parse_required_string(object, "full_name", 2, 120, &mut field_errors);
    let email = parse_email(object, &mut field_errors);
    let username = parse_username(object, &mut field_errors);
    let phone = parse_optional_nullable_string(object, "phone", 32, &mut field_errors);
    let role_id = parse_uuid_field(object, "role_id", &mut field_errors);
    let base_salary = parse_required_rupiah(object, "base_salary", &mut field_errors);
    let issue_claim_code = parse_optional_bool(object, "issue_claim_code", &mut field_errors).unwrap_or(false);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (employee_code, full_name, email, username, role_id, base_salary) = (
        employee_code.expect("validated"),
        full_name.expect("validated"),
        email.expect("validated"),
        username.flatten(),
        role_id.expect("validated"),
        base_salary.expect("validated"),
    );

    let target_role = db::query!("SELECT id, code FROM roles WHERE id = {role_id} LIMIT 1")
        .select_one_as::<RoleRef>()
        .await?;
    let Some(target_role) = target_role else {
        return Ok(invalid(json!("Role yang dipilih tidak ditemukan.")));
    };
    if target_role.code == "owner" && user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya Owner yang dapat membuat karyawan dengan role Owner.",
        ));
    }

    let issued = issue_claim_code.then(generate_activation_code);
    let claim_hash = issued.as_ref().map(|issued| issued.hash.as_str());
    let created = db::query!(
        "INSERT INTO employees (employee_code, full_name, email, username, phone, role_id, base_salary, claim_code_hash)
         VALUES ({employee_code}, {full_name}, {email}, {username}, {phone}, {role_id}, {base_salary}, {claim_hash})
         RETURNING *"
    )
    .insert_returning_as::<Employee>()
    .await;
    let created = match created {
        Ok(created) => created.expect("insert returning returns the new employee"),
        Err(error) => {
            return Ok(match employee_conflict(&error) {
                Some(message) => (StatusCode::CONFLICT, Json(json!({ "error": message }))).into_response(),
                None => return Err(error),
            });
        }
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let entity = created.id.to_string();
    let after = json!({
        "id": created.id,
        "employee_code": created.employee_code,
        "full_name": created.full_name,
        "email": created.email,
        "username": created.username,
        "role_id": created.role_id,
        "base_salary": created.base_salary.to_string(),
        "is_active": created.is_active,
        "claim_code_issued": issued.is_some(),
    });
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
         VALUES ({actor}, {platform}, 'rbac', 'create_employee', {entity}, {after})"
    )
    .insert()
    .await?;

    let mut response = json!({ "employee": created.to_json() });
    if let Some(issued) = issued {
        response["claim_code"] = Value::String(issued.code);
    }
    Ok((StatusCode::CREATED, Json(response)).into_response())
}

/// `POST /api/rbac/employees/{id}/claim-code`: a new activation code for an employee who has no login yet.
pub async fn store_claim_code(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(employee_id) = crate::models::print_device::parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let target = db::query!(
        "SELECT e.id, e.auth_user_id, e.email, e.full_name, r.code AS role_code
         FROM employees e JOIN roles r ON r.id = e.role_id WHERE e.id = {employee_id} LIMIT 1"
    )
    .select_one_as::<ClaimTarget>()
    .await?;
    let Some(target) = target else {
        return Ok((StatusCode::NOT_FOUND, Json(json!({ "error": "Employee not found." }))).into_response());
    };
    if target.role_code == "owner" && user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya Owner yang dapat membuat kode aktivasi untuk akun Owner.",
        ));
    }
    if target.auth_user_id.is_some() {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({ "error": "Karyawan ini sudah tertaut ke akun login. Putus tautan akun terlebih dahulu bila perlu aktivasi ulang." })),
        )
            .into_response());
    }

    let issued = generate_activation_code();
    db::query!("UPDATE employees SET claim_code_hash = {issued.hash} WHERE id = {employee_id}")
        .update()
        .await?;
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let entity = employee_id.to_string();
    let after = json!({ "email": target.email });
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
         VALUES ({actor}, {platform}, 'rbac', 'generate_claim_code', {entity}, {after})"
    )
    .insert()
    .await?;

    Ok(Json(json!({ "code": issued.code, "email": target.email, "full_name": target.full_name })).into_response())
}

/// An activation code the employee types in once. Only its SHA-256 hash is stored.
pub(super) fn generate_activation_code() -> IssuedCode {
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should generate 16 bytes");
    const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let code: String = bytes
        .iter()
        .map(|byte| ALPHABET[usize::from(byte % 62)] as char)
        .take(10)
        .collect();
    let code = format!("EK-{}", code.to_ascii_uppercase());

    IssuedCode {
        hash: crate::models::print_device::hash_agent_token(&code),
        code,
    }
}

pub(super) struct IssuedCode {
    pub code: String,
    pub hash: String,
}

pub(crate) fn forbidden(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": message }))).into_response()
}

#[derive(db::FromRow)]
struct RoleRef {
    code: String,
}

#[derive(db::FromRow)]
struct ClaimTarget {
    auth_user_id: Option<String>,
    email: String,
    full_name: String,
    role_code: String,
}
