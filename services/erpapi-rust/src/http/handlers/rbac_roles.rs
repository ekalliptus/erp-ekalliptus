use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::{db, http::Request};
use serde_json::json;

use super::rbac_employees::forbidden;
use super::rbac_employees_input::{body_of, invalid};
use crate::http::guards::AuthenticatedEmployee;

/// `PUT /api/rbac/roles/{id}/permissions`: replaces everything a role may do. Only an owner may, and they
/// can never lock themselves out of managing roles.
pub async fn replace(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden("Forbidden: only owner can update role permissions."));
    }
    let Some(role_id) = crate::models::print_device::parse_uuid(&id) else {
        return Ok(invalid(json!("Missing role id.")));
    };

    let body = body_of(&request);
    let permission_ids = match body["permission_ids"].as_array() {
        Some(ids)
            if ids
                .iter()
                .all(|id| id.as_str().and_then(crate::models::print_device::parse_uuid).is_some()) =>
        {
            ids.iter()
                .filter_map(|id| id.as_str().and_then(crate::models::print_device::parse_uuid))
                .collect::<Vec<Uuid>>()
        }
        _ => {
            return Ok(invalid(
                json!({ "formErrors": [], "fieldErrors": { "permission_ids": ["Expected a list of UUIDs"] } }),
            ));
        }
    };

    let Some(role) = db::query!("SELECT id, code FROM roles WHERE id = {role_id} LIMIT 1")
        .select_one_as::<RoleRow>()
        .await?
    else {
        return Ok((StatusCode::NOT_FOUND, Json(json!({ "error": "Role not found." }))).into_response());
    };
    if role.code == "owner" {
        let keeps_access = db::query!(
            "SELECT count(*)::int AS count FROM permissions p
             WHERE p.module = 'rbac' AND p.action IN ('view', 'update')
               AND p.id NOT IN ({...permission_ids})"
        )
        .scalar::<i32>()
        .await?
        .unwrap_or(1)
            == 0;
        if !keeps_access {
            return Ok(invalid(json!(
                "Role Owner wajib mempertahankan izin rbac:view dan rbac:update agar tidak terkunci."
            )));
        }
    }

    let before = db::query!(
        "SELECT role_id, permission_id FROM role_permissions WHERE role_id = {role_id} ORDER BY permission_id"
    )
    .select_as::<GrantedRow>()
    .await?;
    let before_json = json!(before);
    let after = json!({ "permission_ids": permission_ids });

    db::transaction(async |tx| {
        db::query!(tx, "DELETE FROM role_permissions WHERE role_id = {role_id}")
            .delete()
            .await?;
        let grants: Vec<Grant> = permission_ids
            .iter()
            .map(|permission_id| Grant {
                role_id,
                permission_id: *permission_id,
            })
            .collect();
        db::query!(
            tx,
            "INSERT INTO role_permissions (role_id, permission_id) VALUES {...grants(role_id, permission_id)}"
        )
        .insert()
        .await?;

        let actor = user.employee.id;
        let platform = user.platform.as_str();
        let entity = role_id.to_string();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'rbac', 'update_role_permissions', {entity}, {before_json}, {after})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Json(json!({ "ok": true, "role_id": role_id, "count": permission_ids.len() })).into_response())
}

struct Grant {
    role_id: Uuid,
    permission_id: Uuid,
}

#[derive(db::FromRow)]
struct RoleRow {
    code: String,
}

#[derive(db::FromRow, serde::Serialize)]
struct GrantedRow {
    role_id: Uuid,
    permission_id: Uuid,
}
