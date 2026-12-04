use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};

use crate::http::guards::AuthenticatedEmployee;

/// Builds the role-specific workspace payload shown inside `GET /api/me/profile-summary`.
pub(super) async fn build(
    user: &AuthenticatedEmployee,
    today_str: &str,
    since_30_ts: Timestamp,
    since_24h_ts: Timestamp,
) -> laravel::Result<Value> {
    match user.role.code.as_str() {
        "owner" => owner_workspace(since_24h_ts).await,
        "finance" if has(user, "finance:view") => finance_workspace(user, since_30_ts).await,
        "warehouse" if has(user, "inventory:view") => warehouse_workspace(user.employee.id, since_30_ts).await,
        "hr" if has(user, "attendance:view") => hr_workspace(user, today_str).await,
        _ => staff_workspace(user).await,
    }
}

fn has(user: &AuthenticatedEmployee, permission: &str) -> bool {
    user.permissions.contains(permission)
}

async fn owner_workspace(since_24h_ts: Timestamp) -> laravel::Result<Value> {
    let total_cash_balance =
        db::query!("SELECT coalesce(sum(balance), 0)::text FROM finance_accounts WHERE is_active = true")
            .scalar::<String>()
            .await?
            .unwrap_or_else(|| "0".to_owned());

    let emp_stats = db::query!(
        "SELECT
            count(*) FILTER (WHERE is_active = true)::int AS active_count,
            count(*) FILTER (WHERE is_active = true AND auth_user_id IS NULL)::int AS unclaimed_count
         FROM employees"
    )
    .select_one_as::<EmployeeStats>()
    .await?
    .unwrap_or_default();

    let metrics = db::query!(
        "SELECT
            (SELECT count(*)::int FROM office_locations) AS office_locations_count,
            (SELECT count(*)::int FROM warehouses) AS warehouses_count,
            (SELECT count(*)::int FROM finance_transactions WHERE status = 'pending') AS pending_finance_tx,
            (SELECT count(*)::int FROM attendances WHERE approval_status = 'pending') AS pending_attendance_approvals,
            (SELECT count(*)::int FROM payroll_runs WHERE status = 'draft') AS draft_payroll_runs,
            (SELECT count(*)::int FROM payroll_runs WHERE status = 'approved') AS approved_unpaid_payroll_runs,
            (SELECT count(*)::int FROM inventory_stocks s JOIN inventory_items i ON i.id = s.item_id WHERE s.qty <= i.min_stock) AS low_stock_alerts,
            (SELECT count(*)::int FROM audit_logs WHERE created_at >= {since_24h_ts}) AS audit_events_24h"
    )
    .select_one_as::<OwnerCounts>()
    .await?
    .unwrap_or_default();

    let offices = db::query!(
        "SELECT id, name, latitude, longitude, radius_meters, work_start_time, work_end_time
         FROM office_locations ORDER BY name ASC"
    )
    .select_as::<OwnerOfficeRow>()
    .await?;

    let role_distribution = db::query!(
        "SELECT r.code AS role_code, r.name AS role_name, count(e.id)::int AS employee_count
         FROM roles r
         LEFT JOIN employees e ON e.role_id = r.id AND e.is_active = true
         GROUP BY r.id, r.code, r.name
         ORDER BY r.code ASC"
    )
    .select_as::<RoleDistRow>()
    .await?;

    Ok(json!({
        "kind": "owner",
        "executive_metrics": {
            "total_cash_balance": total_cash_balance,
            "active_employees_count": emp_stats.active_count,
            "unclaimed_employees_count": emp_stats.unclaimed_count,
            "office_locations_count": metrics.office_locations_count,
            "warehouses_count": metrics.warehouses_count,
            "pending_finance_tx": metrics.pending_finance_tx,
            "pending_attendance_approvals": metrics.pending_attendance_approvals,
            "draft_payroll_runs": metrics.draft_payroll_runs,
            "approved_unpaid_payroll_runs": metrics.approved_unpaid_payroll_runs,
            "low_stock_alerts": metrics.low_stock_alerts,
            "audit_events_24h": metrics.audit_events_24h,
        },
        "offices": offices,
        "role_distribution": role_distribution,
    }))
}

async fn finance_workspace(user: &AuthenticatedEmployee, since_30_ts: Timestamp) -> laravel::Result<Value> {
    let accounts = db::query!(
        "SELECT id, name, type AS account_type, balance
         FROM finance_accounts
         WHERE is_active = true
         ORDER BY name ASC"
    )
    .select_as::<FinanceAccountPreview>()
    .await?;

    let total_cash_balance: i128 = accounts.iter().map(|row| i128::from(row.balance)).sum();
    let accounts_preview: Vec<Value> = accounts
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "name": row.name,
                "type": row.account_type,
                "balance": row.balance.to_string(),
            })
        })
        .collect();

    let pending_transactions_count =
        db::query!("SELECT count(*)::int FROM finance_transactions WHERE status = 'pending'")
            .scalar::<i32>()
            .await?
            .unwrap_or(0);

    let obligations = db::query!(
        "SELECT
            coalesce(sum(CASE WHEN kind = 'receivable' AND status IN ('open', 'partial') THEN amount - paid_amount ELSE 0 END), 0)::text AS open_receivable,
            coalesce(sum(CASE WHEN kind = 'payable' AND status IN ('open', 'partial') THEN amount - paid_amount ELSE 0 END), 0)::text AS open_payable
         FROM finance_obligations"
    )
    .select_one_as::<ObligationSums>()
    .await?
    .unwrap_or_default();

    let cashflow30 = db::query!(
        "SELECT
            coalesce(sum(CASE WHEN type = 'income' AND status = 'posted' THEN amount ELSE 0 END), 0)::text AS month_income,
            coalesce(sum(CASE WHEN type = 'expense' AND status = 'posted' THEN amount ELSE 0 END), 0)::text AS month_expense
         FROM finance_transactions
         WHERE transacted_at >= {since_30_ts}"
    )
    .select_one_as::<CashflowSums>()
    .await?
    .unwrap_or_default();

    let approved_payroll_to_pay = if has(user, "payroll:view") {
        db::query!("SELECT count(*)::int FROM payroll_runs WHERE status = 'approved'")
            .scalar::<i32>()
            .await?
            .unwrap_or(0)
    } else {
        0
    };

    Ok(json!({
        "kind": "finance",
        "finance_metrics": {
            "total_cash_balance": total_cash_balance.to_string(),
            "active_accounts_count": accounts.len(),
            "pending_transactions_count": pending_transactions_count,
            "open_receivable_total": obligations.open_receivable,
            "open_payable_total": obligations.open_payable,
            "month_income": cashflow30.month_income,
            "month_expense": cashflow30.month_expense,
            "approved_payroll_to_pay": approved_payroll_to_pay,
        },
        "accounts_preview": accounts_preview,
    }))
}

async fn warehouse_workspace(employee_id: Uuid, since_30_ts: Timestamp) -> laravel::Result<Value> {
    let warehouses_list = db::query!("SELECT id, name, address, is_default FROM warehouses ORDER BY name ASC")
        .select_as::<WarehouseRow>()
        .await?;

    let counts = db::query!(
        "SELECT
            (SELECT count(*)::int FROM inventory_items WHERE is_active = true) AS active_items_count,
            (SELECT count(*)::int FROM inventory_stocks s JOIN inventory_items i ON i.id = s.item_id WHERE s.qty <= i.min_stock) AS low_stock_alerts,
            (SELECT count(*)::int FROM purchase_orders WHERE status IN ('draft', 'ordered')) AS open_purchase_orders,
            (SELECT count(*)::int FROM stock_movements WHERE created_by = {employee_id} AND created_at >= {since_30_ts}) AS my_movements_30d"
    )
    .select_one_as::<WarehouseCounts>()
    .await?
    .unwrap_or_default();

    let low_stock_preview = db::query!(
        "SELECT i.id AS item_id, i.sku, i.name, i.unit, w.name AS warehouse_name, s.qty, i.min_stock
         FROM inventory_stocks s
         JOIN inventory_items i ON i.id = s.item_id
         JOIN warehouses w ON w.id = s.warehouse_id
         WHERE s.qty <= i.min_stock
         ORDER BY s.qty ASC
         LIMIT 5"
    )
    .select_as::<LowStockRow>()
    .await?;

    Ok(json!({
        "kind": "warehouse",
        "warehouse_metrics": {
            "warehouses_count": warehouses_list.len(),
            "active_items_count": counts.active_items_count,
            "low_stock_alerts": counts.low_stock_alerts,
            "open_purchase_orders": counts.open_purchase_orders,
            "my_movements_30d": counts.my_movements_30d,
        },
        "low_stock_preview": low_stock_preview,
        "warehouses_list": warehouses_list,
    }))
}

async fn hr_workspace(user: &AuthenticatedEmployee, today_str: &str) -> laravel::Result<Value> {
    let can_rbac = has(user, "rbac:view");
    let can_payroll = has(user, "payroll:view");

    let emp_stats = if can_rbac {
        db::query!(
            "SELECT
                count(*) FILTER (WHERE is_active = true)::int AS active_count,
                count(*) FILTER (WHERE is_active = true AND auth_user_id IS NULL)::int AS unclaimed_count
             FROM employees"
        )
        .select_one_as::<EmployeeStats>()
        .await?
        .unwrap_or_default()
    } else {
        EmployeeStats::default()
    };

    let counts = db::query!(
        "SELECT
            (SELECT count(*)::int FROM attendances WHERE attendance_date = {today_str}::date AND status IN ('present', 'late')) AS present_today_count,
            (SELECT count(*)::int FROM attendances WHERE approval_status = 'pending') AS pending_attendance_approvals,
            (SELECT count(*)::int FROM office_locations) AS offices_count"
    )
    .select_one_as::<HrCounts>()
    .await?
    .unwrap_or_default();

    let draft_payroll_runs = if can_payroll {
        db::query!("SELECT count(*)::int FROM payroll_runs WHERE status = 'draft'")
            .scalar::<i32>()
            .await?
            .unwrap_or(0)
    } else {
        0
    };

    let pending_leaves_preview = db::query!(
        "SELECT a.id, a.employee_id, e.full_name AS employee_name, e.employee_code,
                a.attendance_date::text AS attendance_date, a.status, a.note
         FROM attendances a
         JOIN employees e ON e.id = a.employee_id
         WHERE a.approval_status = 'pending'
         ORDER BY a.attendance_date DESC
         LIMIT 5"
    )
    .select_as::<PendingLeaveRow>()
    .await?;

    let unclaimed_employees_preview = if can_rbac {
        db::query!(
            "SELECT e.id, e.employee_code, e.full_name, e.email, r.name AS role_name
             FROM employees e
             JOIN roles r ON r.id = e.role_id
             WHERE e.is_active = true AND e.auth_user_id IS NULL
             ORDER BY e.employee_code ASC
             LIMIT 5"
        )
        .select_as::<UnclaimedEmployeeRow>()
        .await?
    } else {
        Vec::new()
    };

    Ok(json!({
        "kind": "hr",
        "hr_metrics": {
            "active_employees_count": emp_stats.active_count,
            "unclaimed_employees_count": emp_stats.unclaimed_count,
            "present_today_count": counts.present_today_count,
            "pending_attendance_approvals": counts.pending_attendance_approvals,
            "draft_payroll_runs": draft_payroll_runs,
            "offices_count": counts.offices_count,
        },
        "pending_leaves_preview": pending_leaves_preview,
        "unclaimed_employees_preview": unclaimed_employees_preview,
    }))
}

async fn staff_workspace(user: &AuthenticatedEmployee) -> laravel::Result<Value> {
    let offices = if has(user, "attendance:view") {
        db::query!(
            "SELECT id, name, radius_meters, work_start_time, work_end_time
             FROM office_locations
             ORDER BY name ASC"
        )
        .select_as::<StaffOfficeRow>()
        .await?
    } else {
        Vec::new()
    };

    let active_catalog_items = if has(user, "inventory:view") {
        db::query!("SELECT count(*)::int FROM inventory_items WHERE is_active = true")
            .scalar::<i32>()
            .await?
            .unwrap_or(0)
    } else {
        0
    };

    Ok(json!({
        "kind": "staff",
        "staff_metrics": {
            "offices_count": offices.len(),
            "active_catalog_items": active_catalog_items,
        },
        "offices": offices,
    }))
}

#[derive(Default, db::FromRow)]
struct EmployeeStats {
    active_count: i32,
    unclaimed_count: i32,
}

#[derive(Default, db::FromRow)]
struct OwnerCounts {
    office_locations_count: i32,
    warehouses_count: i32,
    pending_finance_tx: i32,
    pending_attendance_approvals: i32,
    draft_payroll_runs: i32,
    approved_unpaid_payroll_runs: i32,
    low_stock_alerts: i32,
    audit_events_24h: i32,
}

#[derive(db::FromRow, Serialize)]
struct OwnerOfficeRow {
    id: Uuid,
    name: String,
    latitude: f64,
    longitude: f64,
    radius_meters: i32,
    work_start_time: String,
    work_end_time: String,
}

#[derive(db::FromRow, Serialize)]
struct RoleDistRow {
    role_code: String,
    role_name: String,
    employee_count: i32,
}

#[derive(db::FromRow)]
struct FinanceAccountPreview {
    id: Uuid,
    name: String,
    account_type: String,
    balance: i64,
}

#[derive(db::FromRow)]
struct ObligationSums {
    open_receivable: String,
    open_payable: String,
}

impl Default for ObligationSums {
    fn default() -> Self {
        Self {
            open_receivable: "0".to_owned(),
            open_payable: "0".to_owned(),
        }
    }
}

#[derive(db::FromRow)]
struct CashflowSums {
    month_income: String,
    month_expense: String,
}

impl Default for CashflowSums {
    fn default() -> Self {
        Self {
            month_income: "0".to_owned(),
            month_expense: "0".to_owned(),
        }
    }
}

#[derive(db::FromRow, Serialize)]
struct WarehouseRow {
    id: Uuid,
    name: String,
    address: Option<String>,
    is_default: bool,
}

#[derive(Default, db::FromRow)]
struct WarehouseCounts {
    active_items_count: i32,
    low_stock_alerts: i32,
    open_purchase_orders: i32,
    my_movements_30d: i32,
}

#[derive(db::FromRow, Serialize)]
struct LowStockRow {
    item_id: Uuid,
    sku: String,
    name: String,
    unit: String,
    warehouse_name: String,
    qty: i32,
    min_stock: i32,
}

#[derive(Default, db::FromRow)]
struct HrCounts {
    present_today_count: i32,
    pending_attendance_approvals: i32,
    offices_count: i32,
}

#[derive(db::FromRow, Serialize)]
struct PendingLeaveRow {
    id: Uuid,
    employee_id: Uuid,
    employee_name: String,
    employee_code: String,
    attendance_date: String,
    status: String,
    note: Option<String>,
}

#[derive(db::FromRow, Serialize)]
struct UnclaimedEmployeeRow {
    id: Uuid,
    employee_code: String,
    full_name: String,
    email: String,
    role_name: String,
}

#[derive(db::FromRow, Serialize)]
struct StaffOfficeRow {
    id: Uuid,
    name: String,
    radius_meters: i32,
    work_start_time: String,
    work_end_time: String,
}
