use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

/// `GET /api/rbac/roles`: every role with the permissions it grants.
pub async fn roles() -> laravel::Result<Json<Value>> {
    let granted = db::query!(
        "SELECT rp.role_id, p.id, p.module, p.action
         FROM role_permissions rp JOIN permissions p ON p.id = rp.permission_id
         ORDER BY p.module, p.action, p.id"
    )
    .select_as::<Granted>()
    .await?;

    let roles = db::query!("SELECT id, code, name, description FROM roles ORDER BY code")
        .select_as::<Role>()
        .await?;
    let permissions_of = |role_id: Uuid| {
        granted
            .iter()
            .filter(|granted| granted.role_id == role_id)
            .map(|granted| json!({ "id": granted.id, "module": granted.module, "action": granted.action }))
            .collect::<Vec<_>>()
    };

    Ok(Json(json!({
        "roles": roles
            .into_iter()
            .map(|role| json!({
                "id": role.id,
                "code": role.code,
                "name": role.name,
                "description": role.description,
                "permissions": permissions_of(role.id),
            }))
            .collect::<Vec<_>>(),
    })))
}

/// `GET /api/rbac/permissions`: every permission the ERP knows, by module then action.
pub async fn permissions() -> laravel::Result<Json<Value>> {
    let rows = db::query!("SELECT id, module, action FROM permissions ORDER BY module, action")
        .select_as::<Permission>()
        .await?;

    Ok(Json(json!({ "permissions": rows })))
}

/// `GET /api/rbac/employees`: every employee with their role, without the secrets the API never sends.
pub async fn employees() -> laravel::Result<Json<Value>> {
    let rows = db::query!(
        "SELECT e.id, e.auth_user_id, r.code AS role_code, r.name AS role_name, e.employee_code, e.full_name,
                e.email, e.username, e.phone, e.base_salary::text AS base_salary, e.is_active,
                (e.claim_code_hash IS NOT NULL) AS has_claim_code, e.avatar_object_key,
                (e.face_enrolled_at IS NOT NULL) AS face_enrolled, e.face_enrolled_at, e.created_at
         FROM employees e JOIN roles r ON r.id = e.role_id
         ORDER BY e.employee_code"
    )
    .select_as::<ListedEmployee>()
    .await?;

    Ok(Json(
        json!({ "employees": rows.iter().map(ListedEmployee::to_json).collect::<Vec<_>>() }),
    ))
}

#[derive(db::FromRow)]
struct Role {
    id: Uuid,
    code: String,
    name: String,
    description: String,
}

#[derive(db::FromRow)]
struct Granted {
    role_id: Uuid,
    id: Uuid,
    module: String,
    action: String,
}

#[derive(db::FromRow, serde::Serialize)]
struct Permission {
    id: Uuid,
    module: String,
    action: String,
}

#[derive(db::FromRow)]
struct ListedEmployee {
    id: Uuid,
    auth_user_id: Option<String>,
    role_code: String,
    role_name: String,
    employee_code: String,
    full_name: String,
    email: String,
    username: Option<String>,
    phone: Option<String>,
    base_salary: String,
    is_active: bool,
    has_claim_code: bool,
    avatar_object_key: Option<String>,
    face_enrolled: bool,
    face_enrolled_at: Option<Timestamp>,
    created_at: Timestamp,
}

impl ListedEmployee {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "auth_user_id": self.auth_user_id,
            "role_code": self.role_code,
            "role_name": self.role_name,
            "employee_code": self.employee_code,
            "full_name": self.full_name,
            "email": self.email,
            "username": self.username,
            "phone": self.phone,
            "base_salary": self.base_salary,
            "is_active": self.is_active,
            "has_claim_code": self.has_claim_code,
            "avatar_object_key": self.avatar_object_key,
            "face_enrolled": self.face_enrolled,
            "face_enrolled_at": self.face_enrolled_at.map(|at| format!("{at:.3}")),
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}
