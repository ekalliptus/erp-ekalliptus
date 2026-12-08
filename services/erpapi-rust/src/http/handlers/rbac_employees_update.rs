use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::rbac_employees::{forbidden, generate_activation_code};
use super::rbac_employees_input::{body_of, employee_conflict, invalid, parse_email, parse_username, parse_uuid_field};
use crate::actions::finance::{into_rejected_response, rejected};
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{
    invalid_job_id_response, parse_optional_bool, parse_optional_nullable_string, parse_optional_rupiah,
    parse_required_string,
};
use crate::models::{Employee, Role};

#[derive(db::FromRow)]
struct PermNameRow {
    perm: String,
}

/// `PATCH /api/rbac/employees/{id}`: changes only the fields that were sent.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(employee_id) = parse_id(&id) else {
        return Ok(invalid_job_id_response());
    };
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let employee_code = optional(
        object,
        "employee_code",
        |_, errors| parse_required_string(object, "employee_code", 2, 32, errors),
        &mut field_errors,
    );
    let full_name = optional(
        object,
        "full_name",
        |_, errors| parse_required_string(object, "full_name", 2, 120, errors),
        &mut field_errors,
    );
    let email = optional(
        object,
        "email",
        |_, errors| parse_email(object, errors),
        &mut field_errors,
    );
    let username = optional(
        object,
        "username",
        |_, errors| parse_username(object, errors).flatten(),
        &mut field_errors,
    );
    let phone = optional(
        object,
        "phone",
        |_, errors| parse_optional_nullable_string(object, "phone", 32, errors),
        &mut field_errors,
    );
    let role_id = optional(
        object,
        "role_id",
        |_, errors| parse_uuid_field(object, "role_id", errors),
        &mut field_errors,
    );
    let base_salary = optional(
        object,
        "base_salary",
        |_, errors| parse_optional_rupiah(object, "base_salary", errors),
        &mut field_errors,
    );
    let is_active = optional(
        object,
        "is_active",
        |_, errors| parse_optional_bool(object, "is_active", errors),
        &mut field_errors,
    );
    let avatar_object_key = optional(
        object,
        "avatar_object_key",
        |_, errors| parse_optional_nullable_string(object, "avatar_object_key", 255, errors),
        &mut field_errors,
    );
    if let Some(ref key) = avatar_object_key
        && !key.is_empty()
        && (!super::storage::is_safe_object_key(key) || !key.starts_with("avatar/"))
    {
        field_errors.insert(
            "avatar_object_key".into(),
            json!(["object_key avatar tidak valid atau harus berawalan avatar/."]),
        );
    }
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    if [
        employee_code.is_none(),
        full_name.is_none(),
        email.is_none(),
        username.is_none(),
        phone.is_none(),
        role_id.is_none(),
        base_salary.is_none(),
        is_active.is_none(),
        avatar_object_key.is_none(),
    ]
    .into_iter()
    .all(|absent| absent)
    {
        return Ok(invalid(json!(
            "Minimal satu data karyawan harus dikirim untuk diperbarui."
        )));
    }

    let is_self = employee_id == user.employee.id;
    let outcome = db::transaction(async |tx| {
        let Some(before) = db::query!(tx, "SELECT * FROM employees WHERE id = {employee_id} FOR UPDATE")
            .select_one_as::<Employee>()
            .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Employee not found."));
        };
        let before_role = db::query!(tx, "SELECT * FROM roles WHERE id = {before.role_id} LIMIT 1")
            .select_one_as::<Role>()
            .await?;
        if before_role.as_ref().is_some_and(|role| role.code == "owner") && user.role.code != "owner" {
            return Err(rejected(
                StatusCode::FORBIDDEN,
                "Forbidden: hanya Owner yang dapat mengubah data akun Owner.",
            ));
        }

        let next_role = match role_id {
            Some(next_id) => match db::query!(tx, "SELECT * FROM roles WHERE id = {next_id} LIMIT 1")
                .select_one_as::<Role>()
                .await?
            {
                Some(next_role) => {
                    if next_role.code == "owner" && user.role.code != "owner" {
                        return Err(rejected(
                            StatusCode::FORBIDDEN,
                            "Forbidden: hanya Owner yang dapat menetapkan role Owner.",
                        ));
                    }
                    Some(next_role)
                }
                None => {
                    return Err(rejected(StatusCode::BAD_REQUEST, "Role yang dipilih tidak ditemukan."));
                }
            },
            None => None,
        };
        if is_self && is_active == Some(false) {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "Anda tidak dapat menonaktifkan akun sendiri.",
            ));
        }
        if is_self
            && next_role.as_ref().is_some_and(|role| role.code != "owner")
            && before_role.as_ref().is_some_and(|role| role.code == "owner")
        {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "Anda tidak dapat menurunkan role Owner milik sendiri.",
            ));
        }
        if is_self && next_role.as_ref().is_some_and(|r| r.id != before.role_id) && user.role.code != "owner" {
            return Err(rejected(
                StatusCode::FORBIDDEN,
                "Forbidden: Anda tidak dapat mengubah role akun sendiri.",
            ));
        }
        if user.role.code != "owner"
            && let Some(ref next) = next_role
        {
            let target_perms = db::query!(
                tx,
                "SELECT (p.module || ':' || p.action) AS perm
                 FROM role_permissions rp
                 JOIN permissions p ON p.id = rp.permission_id
                 WHERE rp.role_id = {next.id}"
            )
            .select_as::<PermNameRow>()
            .await?;
            if target_perms.iter().any(|row| !user.permissions.contains(&row.perm)) {
                return Err(rejected(
                    StatusCode::FORBIDDEN,
                    "Forbidden: Anda tidak dapat menetapkan role dengan izin melebihi milik Anda.",
                ));
            }
        }

        let loses_owner = before_role.as_ref().is_some_and(|role| role.code == "owner")
            && (next_role.as_ref().is_some_and(|role| role.code != "owner") || is_active == Some(false));
        if loses_owner && before.is_active {
            let active_owners = db::query!(
                tx,
                "SELECT count(*)::int AS count FROM (
                    SELECT e.id FROM employees e
                    JOIN roles r ON r.id = e.role_id
                    WHERE r.code = 'owner' AND e.is_active
                    FOR UPDATE OF e
                 ) active_owners"
            )
            .scalar::<i32>()
            .await?
            .unwrap_or(0);
            if active_owners <= 1 {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    "Minimal harus ada satu akun Owner yang aktif.",
                ));
            }
        }

        let before_json = before.to_json();
        let (employee_code, full_name, email, username, phone, role_id, base_salary, avatar_object_key) = (
            employee_code.as_deref(),
            full_name.as_deref(),
            email.as_deref(),
            username.as_deref(),
            phone.as_deref(),
            role_id.as_ref(),
            base_salary.as_ref(),
            avatar_object_key.as_deref(),
        );
        let updated = db::query!(
            tx,
            "UPDATE employees SET
                employee_code = COALESCE({employee_code}, employee_code),
                full_name = COALESCE({full_name}, full_name),
                email = COALESCE({email}, email),
                username = COALESCE({username}, username),
                phone = COALESCE({phone}, phone),
                role_id = COALESCE({role_id}, role_id),
                base_salary = COALESCE({base_salary}, base_salary),
                is_active = COALESCE({is_active}, is_active),
                avatar_object_key = COALESCE({avatar_object_key}, avatar_object_key)
             WHERE id = {employee_id}
             RETURNING *"
        )
        .update_returning_as::<Employee>()
        .await;
        let updated = match updated {
            Ok(updated) => updated.expect("an existing employee updates"),
            Err(error) => {
                return match employee_conflict(&error) {
                    Some(message) => Err(rejected(StatusCode::CONFLICT, message)),
                    None => Err(error),
                };
            }
        };

        let actor = user.employee.id;
        let platform = user.platform.as_str();
        let entity = employee_id.to_string();
        let after_json = updated.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'rbac', 'update_employee', {entity}, {before_json}, {after_json})"
        )
        .insert()
        .await?;

        Ok(updated)
    })
    .await;

    match outcome {
        Ok(updated) => Ok(Json(json!({ "employee": updated.to_json() })).into_response()),
        Err(error) => into_rejected_response(error),
    }
}

/// `POST /api/rbac/employees/{id}/unlink-auth`: detaches an employee's login, wiping that login's push tokens and notifications.
pub async fn unlink_auth(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya Owner yang dapat memutus tautan akun login.",
        ));
    }
    let Some(employee_id) = parse_id(&id) else {
        return Ok(invalid_job_id_response());
    };
    if employee_id == user.employee.id {
        return Ok(invalid(json!("Anda tidak dapat memutus tautan akun sendiri.")));
    }
    let issue_claim_code = body_of(&request)["issue_claim_code"].as_bool().unwrap_or(true);

    let Some(before) = employee(employee_id).await? else {
        return Ok(not_found_employee());
    };
    let Some(auth_user_id) = before.auth_user_id.clone() else {
        return Ok(invalid(json!("Karyawan ini belum tertaut ke akun login.")));
    };
    let issued = issue_claim_code.then(generate_activation_code);
    let claim_hash = issued.as_ref().map(|issued| issued.hash.as_str());

    let updated = db::transaction(async |tx| {
        db::query!(tx, "DELETE FROM device_tokens WHERE auth_user_id = {auth_user_id}").delete().await?;
        db::query!(tx, "DELETE FROM notifications WHERE recipient_auth_user_id = {auth_user_id}").delete().await?;

        let updated = db::query!(
            tx,
            "UPDATE employees SET auth_user_id = NULL, claim_code_hash = {claim_hash} WHERE id = {employee_id} RETURNING *"
        )
        .update_returning_as::<Employee>()
        .await?
        .expect("an existing employee updates");

        let actor = user.employee.id;
        let platform = user.platform.as_str();
        let entity = employee_id.to_string();
        let before_json = json!({ "auth_user_id": auth_user_id });
        let after_json = json!({ "auth_user_id": null, "claim_code_issued": issued.is_some() });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'rbac', 'unlink_employee_auth', {entity}, {before_json}, {after_json})"
        )
        .insert()
        .await?;

        Ok(updated)
    })
    .await?;

    let mut response = json!({ "ok": true, "employee": updated.to_json() });
    if let Some(issued) = issued {
        response["claim_code"] = Value::String(issued.code);
    }
    Ok(Json(response).into_response())
}

/// `DELETE /api/rbac/employees/{id}/face`: forgets an employee's enrolled face.
pub async fn destroy_face(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    if !matches!(user.role.code.as_str(), "owner" | "hr") {
        return Ok(forbidden(
            "Forbidden: hanya Owner atau HR yang dapat mereset data wajah.",
        ));
    }
    let Some(employee_id) = parse_id(&id) else {
        return Ok(invalid_job_id_response());
    };

    let Some(before) = employee(employee_id).await? else {
        return Ok(not_found_employee());
    };
    if role(before.role_id).await?.is_some_and(|role| role.code == "owner") && user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya Owner yang dapat mereset data wajah akun Owner.",
        ));
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let entity = employee_id.to_string();
    let before_json = json!({ "face_enrolled_at": before.face_enrolled_at.map(|at| format!("{at:.3}")), "has_reference_photo": before.face_reference_selfie_key.is_some() });
    let after_json = json!({ "face_enrolled": false });
    db::transaction(async |tx| {
        db::query!(tx, "UPDATE employees SET face_descriptors = NULL, face_reference_selfie_key = NULL, face_enrolled_at = NULL WHERE id = {employee_id}")
            .update()
            .await?;
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'rbac', 'reset_employee_face', {entity}, {before_json}, {after_json})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Json(json!({ "ok": true, "id": employee_id })).into_response())
}

/// Reads a field only when the request carries it, recording any complaint in `field_errors`.
fn optional<T>(
    object: &Map<String, Value>,
    key: &str,
    read: impl FnOnce(&Map<String, Value>, &mut Map<String, Value>) -> Option<T>,
    field_errors: &mut Map<String, Value>,
) -> Option<T> {
    if !object.contains_key(key) {
        return None;
    }
    let mut errors = Map::new();
    let value = read(object, &mut errors);
    field_errors.extend(errors);
    value
}

async fn employee(id: Uuid) -> laravel::Result<Option<Employee>> {
    db::query!("SELECT * FROM employees WHERE id = {id} LIMIT 1")
        .select_one_as()
        .await
}

async fn role(id: Uuid) -> laravel::Result<Option<Role>> {
    db::query!("SELECT * FROM roles WHERE id = {id} LIMIT 1")
        .select_one_as()
        .await
}

fn parse_id(raw: &str) -> Option<Uuid> {
    crate::models::print_device::parse_uuid(raw)
}

fn not_found_employee() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Employee not found." }))).into_response()
}
