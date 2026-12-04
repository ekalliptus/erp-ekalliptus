use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, json};

use super::agent_storage::{sign_download, upload_and_sign_download};
use super::payroll_runs::{PayrollItemRow, can_view_all};
use super::print_jobs::parse_optional_rupiah;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::{into_rejected_response, rejected};
use crate::actions::finance_pdf::{PayrollSlipPdfInput, generate_payroll_slip_pdf};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

const SLIP_URL_TTL_SECONDS: i64 = 3600;

/// `PATCH /api/payroll/runs/{id}/items/{itemId}`: updates draft payroll item adjustments and run total.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params((run_param, item_param)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(run_id) = parse_uuid(&run_param) else {
        return Ok(invalid(json!("Invalid payroll run id UUID.")));
    };
    let Some(item_id) = parse_uuid(&item_param) else {
        return Ok(invalid(json!("Invalid payroll item id UUID.")));
    };

    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let allowances = parse_optional_rupiah(object, "allowances", &mut field_errors);
    let overtime_pay = parse_optional_rupiah(object, "overtime_pay", &mut field_errors);
    let deductions = parse_optional_rupiah(object, "deductions", &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(run_status) = db::query!(tx, "SELECT status FROM payroll_runs WHERE id = {run_id} FOR UPDATE")
            .scalar::<String>()
            .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Payroll run not found."));
        };

        if run_status != "draft" {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "Can only modify items while payroll run is draft.",
            ));
        }

        let Some(before) = db::query!(
            tx,
            "SELECT id, payroll_run_id, employee_id, base_salary, allowances, overtime_pay,
                    deductions, net_salary, slip_pdf_object_key, finance_transaction_id
             FROM payroll_items
             WHERE id = {item_id} AND payroll_run_id = {run_id}
             FOR UPDATE"
        )
        .select_one_as::<PayrollItemRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Payroll item not found."));
        };

        let next_allowances = allowances.unwrap_or(before.allowances);
        let next_overtime_pay = overtime_pay.unwrap_or(before.overtime_pay);
        let next_deductions = deductions.unwrap_or(before.deductions);

        let updated = db::query!(
            tx,
            "UPDATE payroll_items
             SET allowances = {next_allowances},
                 overtime_pay = {next_overtime_pay},
                 deductions = {next_deductions}
             WHERE id = {item_id}
             RETURNING id, payroll_run_id, employee_id, base_salary, allowances, overtime_pay,
                       deductions, net_salary, slip_pdf_object_key, finance_transaction_id"
        )
        .update_returning_as::<PayrollItemRow>()
        .await?
        .expect("locked payroll item must update");

        let total = db::query!(
            tx,
            "SELECT coalesce(sum(net_salary), 0)::bigint FROM payroll_items WHERE payroll_run_id = {run_id}"
        )
        .scalar::<i64>()
        .await?
        .unwrap_or(0);

        db::query!(
            tx,
            "UPDATE payroll_runs SET total_disbursed = {total} WHERE id = {run_id}"
        )
        .update()
        .await?;

        let entity = item_id.to_string();
        let before_data = before.to_json();
        let after_data = updated.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'payroll', 'update_payroll_item', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        Ok(updated)
    })
    .await;

    let item = match outcome {
        Ok(item) => item,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "item": item.to_json() })).into_response())
}

/// `GET /api/payroll/items/{itemId}/slip-url`: returns a signed download URL, generating the PDF if missing.
pub async fn slip_url(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(item_param): Params<String>,
) -> laravel::Result<Response> {
    let Some(item_id) = parse_uuid(&item_param) else {
        return Ok(invalid(json!("Invalid payroll item id UUID.")));
    };

    let Some(row) = db::query!(
        "SELECT pi.payroll_run_id, pi.employee_id, pi.slip_pdf_object_key,
                pi.base_salary, pi.allowances, pi.overtime_pay, pi.deductions, pi.net_salary,
                e.employee_code, e.full_name, e.email,
                pr.period_start::text AS period_start, pr.period_end::text AS period_end, pr.paid_at
         FROM payroll_items pi
         JOIN employees e ON e.id = pi.employee_id
         JOIN payroll_runs pr ON pr.id = pi.payroll_run_id
         WHERE pi.id = {item_id}
         LIMIT 1"
    )
    .select_one_as::<SlipRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Payroll item not found." })),
        )
            .into_response());
    };

    if !can_view_all(&user.role.code) && row.employee_id != user.employee.id {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Forbidden: cannot access another employee payroll slip." })),
        )
            .into_response());
    }

    let existing_key = row.slip_pdf_object_key.as_deref().filter(|k| !k.is_empty());
    let key = existing_key.map_or_else(
        || format!("slips/{}/{}.pdf", row.payroll_run_id, row.employee_code),
        str::to_owned,
    );

    let download_url = if existing_key.is_some() {
        sign_download(&key, SLIP_URL_TTL_SECONDS).await?
    } else {
        let run_id_str = row.payroll_run_id.to_string();
        let pdf_bytes = generate_payroll_slip_pdf(&PayrollSlipPdfInput {
            run_id: &run_id_str,
            period_start: &row.period_start,
            period_end: &row.period_end,
            employee_code: &row.employee_code,
            employee_name: &row.full_name,
            employee_email: &row.email,
            base_salary: row.base_salary,
            allowances: row.allowances,
            overtime_pay: row.overtime_pay,
            deductions: row.deductions,
            net_salary: row.net_salary,
            paid_at: row.paid_at.unwrap_or_else(|| laravel::now().timestamp()),
        });
        upload_and_sign_download(&key, pdf_bytes, "application/pdf", SLIP_URL_TTL_SECONDS).await?
    };

    Ok(Json(json!({
        "object_key": key,
        "download_url": download_url,
    }))
    .into_response())
}

#[derive(db::FromRow)]
struct SlipRow {
    payroll_run_id: Uuid,
    employee_id: Uuid,
    slip_pdf_object_key: Option<String>,
    base_salary: i64,
    allowances: i64,
    overtime_pay: i64,
    deductions: i64,
    net_salary: i64,
    employee_code: String,
    full_name: String,
    email: String,
    period_start: String,
    period_end: String,
    paid_at: Option<Timestamp>,
}
