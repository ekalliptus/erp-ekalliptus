use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use super::rbac_employees::forbidden;
use super::rbac_employees_input::invalid;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::invalid_job_id_response;
use crate::models::Employee;

/// `DELETE /api/rbac/employees/{id}`: permanently removes an employee who has no operational history.
pub async fn destroy(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden("Forbidden: hanya Owner yang dapat menghapus karyawan."));
    }
    let Some(employee_id) = crate::models::print_device::parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };
    if employee_id == user.employee.id {
        return Ok(invalid(json!("Anda tidak dapat menghapus akun sendiri.")));
    }

    let Some(before) = employee(employee_id).await? else {
        return Ok((StatusCode::NOT_FOUND, Json(json!({ "error": "Employee not found." }))).into_response());
    };

    let history: Vec<ReferenceCount> = db::query!(
        "SELECT 'attendances' AS table_name, count(*)::int AS count FROM attendances WHERE employee_id = {employee_id} OR approved_by = {employee_id}
         UNION ALL SELECT 'payroll_items', count(*)::int FROM payroll_items WHERE employee_id = {employee_id}
         UNION ALL SELECT 'payroll_runs', count(*)::int FROM payroll_runs WHERE created_by = {employee_id} OR approved_by = {employee_id}
         UNION ALL SELECT 'finance_transactions', count(*)::int FROM finance_transactions WHERE created_by = {employee_id} OR approved_by = {employee_id}
         UNION ALL SELECT 'finance_obligations', count(*)::int FROM finance_obligations WHERE created_by = {employee_id}
         UNION ALL SELECT 'stock_movements', count(*)::int FROM stock_movements WHERE created_by = {employee_id}
         UNION ALL SELECT 'purchase_orders', count(*)::int FROM purchase_orders WHERE created_by = {employee_id}
         UNION ALL SELECT 'audit_logs', count(*)::int FROM audit_logs WHERE actor_id = {employee_id}
         ORDER BY 1"
    )
    .select_as()
    .await?;
    let references: serde_json::Map<String, Value> = history
        .iter()
        .filter(|entry| entry.count > 0)
        .map(|entry| (entry.table_name.clone(), Value::from(entry.count)))
        .collect();
    if !references.is_empty() {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "error": "Karyawan memiliki riwayat operasional sehingga tidak dapat dihapus permanen. Nonaktifkan akun sebagai gantinya.",
                "can_deactivate": true,
                "references": references,
            })),
        )
            .into_response());
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let entity = employee_id.to_string();
    let before_json = before.to_json();
    db::transaction(async |tx| {
        if let Some(auth_user_id) = before.auth_user_id.as_deref() {
            db::query!(tx, "DELETE FROM device_tokens WHERE auth_user_id = {auth_user_id}")
                .delete()
                .await?;
            db::query!(
                tx,
                "DELETE FROM notifications WHERE recipient_auth_user_id = {auth_user_id}"
            )
            .delete()
            .await?;
        }
        db::query!(tx, "DELETE FROM notifications WHERE actor_employee_id = {employee_id}")
            .delete()
            .await?;
        db::query!(tx, "DELETE FROM employees WHERE id = {employee_id}")
            .delete()
            .await?;
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data)
             VALUES ({actor}, {platform}, 'rbac', 'delete_employee', {entity}, {before_json})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Json(json!({ "ok": true, "mode": "deleted", "employee_id": employee_id })).into_response())
}

/// `GET /api/rbac/audit-logs`: who did what, newest first.
pub async fn audit_logs(Query(query): Query<AuditQuery>) -> laravel::Result<Json<Value>> {
    let limit = query.limit.unwrap_or(100).clamp(1, 300);
    let module = query.module.clone();
    let rows = db::query!(
        "SELECT l.id, l.actor_id, e.full_name AS actor_name, e.email AS actor_email, l.platform, l.module, l.action,
                l.entity_id, l.before_data, l.after_data, l.created_at
         FROM audit_logs l LEFT JOIN employees e ON e.id = l.actor_id
         WHERE ({module}::text IS NULL OR l.module = {module}::text)
         ORDER BY l.created_at DESC, l.id DESC
         LIMIT {limit}"
    )
    .select_as::<AuditLog>()
    .await?;

    Ok(Json(
        json!({ "audit_logs": rows.iter().map(AuditLog::to_json).collect::<Vec<_>>() }),
    ))
}

#[derive(db::FromRow)]
struct ReferenceCount {
    table_name: String,
    count: i32,
}

#[derive(db::FromRow, serde::Serialize)]
struct AuditLog {
    id: Uuid,
    actor_id: Option<Uuid>,
    actor_name: Option<String>,
    actor_email: Option<String>,
    platform: String,
    module: String,
    action: String,
    entity_id: Option<String>,
    before_data: Option<Value>,
    after_data: Option<Value>,
    created_at: Timestamp,
}

impl AuditLog {
    fn to_json(&self) -> Value {
        let mut value = json!(self);
        value["created_at"] = json!(format!("{:.3}", self.created_at));
        value
    }
}

#[laravel::query]
pub struct AuditQuery {
    module: Option<String>,
    limit: Option<i64>,
}

async fn employee(id: Uuid) -> laravel::Result<Option<Employee>> {
    db::query!("SELECT * FROM employees WHERE id = {id} LIMIT 1")
        .select_one_as()
        .await
}
