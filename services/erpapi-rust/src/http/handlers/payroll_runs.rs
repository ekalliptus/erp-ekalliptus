use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::upload_object;
use super::rbac_employees_input::{body_of, invalid, parse_uuid_field};
use crate::actions::finance::{into_rejected_response, parse_required_date_ymd, rejected};
use crate::actions::finance_pdf::{PayrollSlipPdfInput, generate_payroll_slip_pdf};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;
use crate::models::print_job::format_rupiah;

pub(super) fn can_view_all(role_code: &str) -> bool {
    matches!(role_code, "owner" | "hr" | "finance")
}

/// `GET /api/payroll/runs`: lists payroll runs newest first, sanitizing totals for non-managerial roles.
pub async fn index(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Json<Value>> {
    let view_all = can_view_all(&user.role.code);
    let rows = db::query!(
        "SELECT id, period_start::text AS period_start, period_end::text AS period_end, status,
                total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at
         FROM payroll_runs
         ORDER BY created_at DESC"
    )
    .select_as::<PayrollRunRow>()
    .await?;

    Ok(Json(json!({
        "runs": rows.iter().map(|row| row.to_sanitized_json(view_all)).collect::<Vec<_>>()
    })))
}

/// `GET /api/payroll/runs/{id}`: returns one run and its items, scoped to self unless HR/finance/owner.
pub async fn show(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(run_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid payroll run id UUID.")));
    };

    let Some(run) = db::query!(
        "SELECT id, period_start::text AS period_start, period_end::text AS period_end, status,
                total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at
         FROM payroll_runs
         WHERE id = {run_id}
         LIMIT 1"
    )
    .select_one_as::<PayrollRunRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Payroll run not found." })),
        )
            .into_response());
    };

    let view_all = can_view_all(&user.role.code);
    let scope = if view_all { None } else { Some(user.employee.id) };
    let items = db::query!(
        "SELECT pi.id, pi.payroll_run_id, pi.employee_id, e.employee_code, e.full_name, e.email,
                pi.base_salary, pi.allowances, pi.overtime_pay, pi.deductions, pi.net_salary,
                pi.slip_pdf_object_key, pi.finance_transaction_id
         FROM payroll_items pi
         JOIN employees e ON e.id = pi.employee_id
         WHERE pi.payroll_run_id = {run_id}
           AND ({scope}::uuid IS NULL OR pi.employee_id = {scope}::uuid)
         ORDER BY e.employee_code ASC"
    )
    .select_as::<DetailedPayrollItemRow>()
    .await?;

    Ok(Json(json!({
        "run": run.to_sanitized_json(view_all),
        "items": items.iter().map(DetailedPayrollItemRow::to_json).collect::<Vec<_>>(),
    }))
    .into_response())
}

/// `POST /api/payroll/runs`: generates a draft payroll run from active employees and period attendance.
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
    let period_start = parse_required_date_ymd(object, "period_start", &mut field_errors);
    let period_end = parse_required_date_ymd(object, "period_end", &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (period_start, period_end) = (period_start.expect("validated"), period_end.expect("validated"));

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let (final_run, items) = db::transaction(async |tx| {
        let active_employees = db::query!(
            tx,
            "SELECT id, base_salary FROM employees WHERE is_active = true ORDER BY employee_code ASC"
        )
        .select_as::<ActiveEmployeeRow>()
        .await?;

        let att_rows = db::query!(
            tx,
            "SELECT employee_id,
                    coalesce(sum(overtime_minutes), 0)::bigint AS total_overtime,
                    coalesce(sum(late_minutes), 0)::bigint AS total_late
             FROM attendances
             WHERE attendance_date >= {period_start}::date
               AND attendance_date <= {period_end}::date
             GROUP BY employee_id"
        )
        .select_as::<AttendanceStatsRow>()
        .await?;

        let stats: BTreeMap<Uuid, (i64, i64)> = att_rows
            .into_iter()
            .map(|r| (r.employee_id, (r.total_overtime, r.total_late)))
            .collect();

        let run = db::query!(
            tx,
            "INSERT INTO payroll_runs (period_start, period_end, status, total_disbursed, created_by, created_at)
             VALUES ({period_start}::date, {period_end}::date, 'draft', 0, {actor}, {now})
             RETURNING id, period_start::text AS period_start, period_end::text AS period_end, status,
                       total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at"
        )
        .insert_returning_as::<PayrollRunRow>()
        .await?
        .expect("inserted payroll run must be returned");

        let mut total_disbursed = 0_i64;
        let mut inserted_items = Vec::with_capacity(active_employees.len());
        for emp in active_employees {
            let (overtime, late) = stats.get(&emp.id).copied().unwrap_or((0, 0));
            let overtime_pay = overtime.saturating_mul(500);
            let deductions = late.saturating_mul(1000);
            let net = emp.base_salary + overtime_pay - deductions;
            if net > 0 {
                total_disbursed += net;
            }

            let item = db::query!(
                tx,
                "INSERT INTO payroll_items (
                    payroll_run_id, employee_id, base_salary, allowances, overtime_pay, deductions
                 ) VALUES (
                    {run.id}, {emp.id}, {emp.base_salary}, 0, {overtime_pay}, {deductions}
                 )
                 RETURNING id, payroll_run_id, employee_id, base_salary, allowances, overtime_pay,
                           deductions, net_salary, slip_pdf_object_key, finance_transaction_id"
            )
            .insert_returning_as::<PayrollItemRow>()
            .await?
            .expect("inserted payroll item must be returned");
            inserted_items.push(item);
        }

        let final_run = db::query!(
            tx,
            "UPDATE payroll_runs
             SET total_disbursed = {total_disbursed}
             WHERE id = {run.id}
             RETURNING id, period_start::text AS period_start, period_end::text AS period_end, status,
                       total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at"
        )
        .update_returning_as::<PayrollRunRow>()
        .await?
        .expect("created payroll run must update");

        let entity = run.id.to_string();
        let after_data = json!({
            "run": final_run.to_json(),
            "item_count": inserted_items.len(),
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'payroll', 'create_payroll_run', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok((final_run, inserted_items))
    })
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "run": final_run.to_json(),
            "items": items.iter().map(PayrollItemRow::to_json).collect::<Vec<_>>(),
        })),
    )
        .into_response())
}

/// `POST /api/payroll/runs/{id}/approve`: transitions a draft run to approved and records audit + event.
pub async fn approve(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(run_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid payroll run id UUID.")));
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(before) = db::query!(
            tx,
            "SELECT id, period_start::text AS period_start, period_end::text AS period_end, status,
                    total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at
             FROM payroll_runs
             WHERE id = {run_id}
             FOR UPDATE"
        )
        .select_one_as::<PayrollRunRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Payroll run not found."));
        };

        if before.status != "draft" {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Cannot approve payroll run in status {}.", before.status),
            ));
        }

        let updated = db::query!(
            tx,
            "UPDATE payroll_runs
             SET status = 'approved', approved_by = {actor}
             WHERE id = {run_id}
             RETURNING id, period_start::text AS period_start, period_end::text AS period_end, status,
                       total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at"
        )
        .update_returning_as::<PayrollRunRow>()
        .await?
        .expect("locked payroll run must update");

        let entity = run_id.to_string();
        let before_data = before.to_json();
        let after_data = updated.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'payroll', 'approve_payroll_run', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "payroll_run_id": run_id,
            "total_disbursed": updated.total_disbursed.to_string(),
        });
        emit_erp_event_in_tx(tx, "erp:finance", "payroll_approved", &event_payload).await?;

        Ok(updated)
    })
    .await;

    let run = match outcome {
        Ok(run) => run,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "run": run.to_json() })).into_response())
}

/// `POST /api/payroll/runs/{id}/pay`: disburses an approved run, posts finance expense, and uploads slip PDFs.
pub async fn pay(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(run_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid payroll run id UUID.")));
    };

    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let finance_account_id = parse_uuid_field(object, "finance_account_id", &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let finance_account_id = finance_account_id.expect("validated");

    let actor = user.employee.id;
    let auth_user_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();
    let paid_at = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let Some(run) = db::query!(
            tx,
            "SELECT id, period_start::text AS period_start, period_end::text AS period_end, status,
                    total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at
             FROM payroll_runs
             WHERE id = {run_id}
             FOR UPDATE"
        )
        .select_one_as::<PayrollRunRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Payroll run not found."));
        };

        if run.status != "approved" {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Payroll run must be approved before payment (current: {}).", run.status),
            ));
        }

        let items = db::query!(
            tx,
            "SELECT pi.id, pi.employee_id, e.auth_user_id, e.employee_code, e.full_name, e.email,
                    pi.base_salary, pi.allowances, pi.overtime_pay, pi.deductions, pi.net_salary
             FROM payroll_items pi
             JOIN employees e ON e.id = pi.employee_id
             WHERE pi.payroll_run_id = {run_id}
             ORDER BY e.employee_code ASC"
        )
        .select_as::<PayItemRow>()
        .await?;

        let total_net: i64 = items.iter().map(|item| item.net_salary.max(0)).sum();

        let Some(account) = db::query!(
            tx,
            "SELECT id, name, balance, is_active FROM finance_accounts WHERE id = {finance_account_id} FOR UPDATE"
        )
        .select_one_as::<crate::actions::finance::LockedAccount>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Finance account not found."));
        };

        if account.balance < total_net {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!(
                    "Insufficient balance in {} ({} < {}).",
                    account.name, account.balance, total_net
                ),
            ));
        }

        let payroll_category_id = db::query!(
            tx,
            "SELECT id FROM finance_categories WHERE kind = 'expense' AND name = 'Penggajian Karyawan' LIMIT 1"
        )
        .scalar::<Uuid>()
        .await?;

        let (fin_tx_id, txid) = if total_net > 0 {
            let next_balance = account.balance - total_net;
            db::query!(
                tx,
                "UPDATE finance_accounts SET balance = {next_balance} WHERE id = {account.id}"
            )
            .update()
            .await?;

            let category_ref = payroll_category_id.as_ref();
            let description = format!("Pembayaran Payroll Periode {} s/d {}", run.period_start, run.period_end);
            let fin_tx = db::query!(
                tx,
                "INSERT INTO finance_transactions (
                    account_id, category_id, type, amount, description, reference_type, reference_id,
                    status, created_by, approved_by, transacted_at
                 ) VALUES (
                    {account.id}, {category_ref}, 'expense', {total_net}, {description}, 'payroll_run', {run.id},
                    'posted', {actor}, {actor}, {paid_at}
                 )
                 RETURNING id, pg_current_xact_id()::text AS txid"
            )
            .insert_returning_as::<CreatedTxRow>()
            .await?
            .expect("inserted finance transaction must return id and txid");
            (Some(fin_tx.id), fin_tx.txid)
        } else {
            (None, String::new())
        };

        let paid_run = db::query!(
            tx,
            "UPDATE payroll_runs
             SET status = 'paid',
                 total_disbursed = {total_net},
                 finance_account_id = {account.id},
                 paid_at = {paid_at}
             WHERE id = {run.id}
             RETURNING id, period_start::text AS period_start, period_end::text AS period_end, status,
                       total_disbursed, finance_account_id, approved_by, paid_at, created_by, created_at"
        )
        .update_returning_as::<PayrollRunRow>()
        .await?
        .expect("locked payroll run must update");

        let fin_tx_ref = fin_tx_id.as_ref();
        for item in &items {
            let slip_key = format!("slips/{}/{}.pdf", run.id, item.employee_code);
            db::query!(
                tx,
                "UPDATE payroll_items
                 SET slip_pdf_object_key = {slip_key}, finance_transaction_id = {fin_tx_ref}
                 WHERE id = {item.id}"
            )
            .update()
            .await?;
        }

        let entity = run.id.to_string();
        let before_data = run.to_json();
        let after_data = json!({
            "run": paid_run.to_json(),
            "finance_transaction_id": fin_tx_id,
            "txid": txid,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'payroll', 'pay_payroll_run', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "payroll_run_id": run.id,
            "finance_transaction_id": fin_tx_id,
            "amount": total_net.to_string(),
        });
        emit_erp_event_in_tx(tx, "erp:finance", "payroll_disbursed", &event_payload).await?;

        for item in &items {
            let Some(recipient) = item.auth_user_id.as_deref().filter(|id| !id.is_empty()) else {
                continue;
            };
            if auth_user_id == Some(recipient) {
                continue;
            }
            let notice_body = format!(
                "Slip gaji periode {} s/d {}: {} (slip PDF tersedia).",
                run.period_start,
                run.period_end,
                format_rupiah(item.net_salary)
            );
            let item_entity = item.id.to_string();
            db::query!(
                tx,
                "INSERT INTO notifications (
                    recipient_auth_user_id, actor_employee_id, module, event_type, title, body, entity_id
                 ) VALUES (
                    {recipient}, {actor}, 'payroll', 'payroll_paid', 'Gaji dibayarkan', {notice_body}, {item_entity}
                 )"
            )
            .insert()
            .await?;
        }

        Ok(PaidRunOutcome {
            run: paid_run,
            items,
            finance_transaction_id: fin_tx_id,
            txid,
        })
    })
    .await;

    let tx_out = match outcome {
        Ok(out) => out,
        Err(error) => return into_rejected_response(error),
    };

    let run_id_str = tx_out.run.id.to_string();
    for item in &tx_out.items {
        let pdf_bytes = generate_payroll_slip_pdf(&PayrollSlipPdfInput {
            run_id: &run_id_str,
            period_start: &tx_out.run.period_start,
            period_end: &tx_out.run.period_end,
            employee_code: &item.employee_code,
            employee_name: &item.full_name,
            employee_email: &item.email,
            base_salary: item.base_salary,
            allowances: item.allowances,
            overtime_pay: item.overtime_pay,
            deductions: item.deductions,
            net_salary: item.net_salary,
            paid_at,
        });
        let key = format!("slips/{run_id_str}/{}.pdf", item.employee_code);
        upload_object(&key, pdf_bytes, "application/pdf").await?;
    }

    Ok(Json(json!({
        "run": tx_out.run.to_json(),
        "finance_transaction_id": tx_out.finance_transaction_id,
        "txid": tx_out.txid,
    }))
    .into_response())
}

#[derive(db::FromRow)]
pub(super) struct PayrollRunRow {
    pub id: Uuid,
    pub period_start: String,
    pub period_end: String,
    pub status: String,
    pub total_disbursed: i64,
    pub finance_account_id: Option<Uuid>,
    pub approved_by: Option<Uuid>,
    pub paid_at: Option<Timestamp>,
    pub created_by: Uuid,
    pub created_at: Timestamp,
}

impl PayrollRunRow {
    pub(super) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "period_start": self.period_start,
            "period_end": self.period_end,
            "status": self.status,
            "total_disbursed": self.total_disbursed.to_string(),
            "finance_account_id": self.finance_account_id,
            "approved_by": self.approved_by,
            "paid_at": self.paid_at.map(|ts| format!("{ts:.3}")),
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
        })
    }

    fn to_sanitized_json(&self, view_all: bool) -> Value {
        let mut out = self.to_json();
        if !view_all {
            out["total_disbursed"] = json!("0");
            out["finance_account_id"] = json!(null);
        }
        out
    }
}

#[derive(db::FromRow)]
pub(super) struct PayrollItemRow {
    pub id: Uuid,
    pub payroll_run_id: Uuid,
    pub employee_id: Uuid,
    pub base_salary: i64,
    pub allowances: i64,
    pub overtime_pay: i64,
    pub deductions: i64,
    pub net_salary: i64,
    pub slip_pdf_object_key: Option<String>,
    pub finance_transaction_id: Option<Uuid>,
}

impl PayrollItemRow {
    pub(super) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "payroll_run_id": self.payroll_run_id,
            "employee_id": self.employee_id,
            "base_salary": self.base_salary.to_string(),
            "allowances": self.allowances.to_string(),
            "overtime_pay": self.overtime_pay.to_string(),
            "deductions": self.deductions.to_string(),
            "net_salary": self.net_salary.to_string(),
            "slip_pdf_object_key": self.slip_pdf_object_key,
            "finance_transaction_id": self.finance_transaction_id,
        })
    }
}

#[derive(db::FromRow)]
struct DetailedPayrollItemRow {
    id: Uuid,
    payroll_run_id: Uuid,
    employee_id: Uuid,
    employee_code: String,
    full_name: String,
    email: String,
    base_salary: i64,
    allowances: i64,
    overtime_pay: i64,
    deductions: i64,
    net_salary: i64,
    slip_pdf_object_key: Option<String>,
    finance_transaction_id: Option<Uuid>,
}

impl DetailedPayrollItemRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "payroll_run_id": self.payroll_run_id,
            "employee_id": self.employee_id,
            "employee_code": self.employee_code,
            "full_name": self.full_name,
            "email": self.email,
            "base_salary": self.base_salary.to_string(),
            "allowances": self.allowances.to_string(),
            "overtime_pay": self.overtime_pay.to_string(),
            "deductions": self.deductions.to_string(),
            "net_salary": self.net_salary.to_string(),
            "slip_pdf_object_key": self.slip_pdf_object_key,
            "finance_transaction_id": self.finance_transaction_id,
        })
    }
}

#[derive(db::FromRow)]
struct ActiveEmployeeRow {
    id: Uuid,
    base_salary: i64,
}

#[derive(db::FromRow)]
struct AttendanceStatsRow {
    employee_id: Uuid,
    total_overtime: i64,
    total_late: i64,
}

#[derive(db::FromRow)]
struct PayItemRow {
    id: Uuid,
    auth_user_id: Option<String>,
    employee_code: String,
    full_name: String,
    email: String,
    base_salary: i64,
    allowances: i64,
    overtime_pay: i64,
    deductions: i64,
    net_salary: i64,
}

#[derive(db::FromRow)]
struct CreatedTxRow {
    id: Uuid,
    txid: String,
}

struct PaidRunOutcome {
    run: PayrollRunRow,
    items: Vec<PayItemRow>,
    finance_transaction_id: Option<Uuid>,
    txid: String,
}
