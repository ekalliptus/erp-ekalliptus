use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::agent_storage::sign_download_optional;
use crate::http::guards::AuthenticatedEmployee;

/// `GET /api/me`: the signed-in employee, what their role lets them do, and the dashboard figures their role may see.
pub async fn show(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Json<Value>> {
    let kpis = dashboard_kpis(&user).await?;
    let employee = &user.employee;
    let avatar_url = sign_download_optional(employee.avatar_object_key.as_deref(), 3600).await;

    Ok(Json(json!({
        "employee": {
            "id": employee.id,
            "auth_user_id": employee.auth_user_id,
            "role_id": employee.role_id,
            "employee_code": employee.employee_code,
            "full_name": employee.full_name,
            "email": employee.email,
            "username": employee.username,
            "claim_code_hash": employee.claim_code_hash,
            "phone": employee.phone,
            "base_salary": employee.base_salary.to_string(),
            "is_active": employee.is_active,
            "avatar_object_key": employee.avatar_object_key,
            "face_descriptors": employee.face_descriptors,
            "face_reference_selfie_key": employee.face_reference_selfie_key,
            "face_enrolled_at": employee.face_enrolled_at,
            "created_at": employee.created_at,
            "avatar_url": avatar_url,
        },
        "role": user.role.code,
        "role_name": user.role.name,
        "role_description": user.role.description,
        "permissions": user.permissions,
        "platform": user.platform,
        "kpis": kpis,
    })))
}

/// The dashboard's figures. A role that may not see an area is told zero for it.
async fn dashboard_kpis(user: &AuthenticatedEmployee) -> laravel::Result<Value> {
    let may = |module: &str, action: &str| user.permissions.contains(&format!("{module}:{action}"));
    let can_manage_payroll = matches!(user.role.code.as_str(), "owner" | "hr" | "finance");

    let total_cash_balance = if may("finance", "view") {
        db::query!("SELECT coalesce(sum(balance), 0)::text FROM finance_accounts WHERE is_active = true")
            .scalar::<String>()
            .await?
            .unwrap_or_default()
    } else {
        "0".to_owned()
    };
    let low_stock_alerts = if may("inventory", "view") {
        db::query!(
            "SELECT count(*)::int FROM inventory_stocks s JOIN inventory_items i ON i.id = s.item_id WHERE s.qty <= i.min_stock"
        )
        .scalar::<i32>()
        .await?
        .unwrap_or(0)
    } else {
        0
    };
    let pending_attendance_approvals = if may("attendance", "approve") {
        db::query!("SELECT count(*)::int FROM attendances WHERE approval_status = 'pending'")
            .scalar::<i32>()
            .await?
            .unwrap_or(0)
    } else {
        0
    };
    let draft_payroll_runs = if can_manage_payroll {
        db::query!("SELECT count(*)::int FROM payroll_runs WHERE status = 'draft'")
            .scalar::<i32>()
            .await?
            .unwrap_or(0)
    } else {
        0
    };

    Ok(json!({
        "total_cash_balance": total_cash_balance,
        "low_stock_alerts": low_stock_alerts,
        "pending_attendance_approvals": pending_attendance_approvals,
        "draft_payroll_runs": draft_payroll_runs,
    }))
}
