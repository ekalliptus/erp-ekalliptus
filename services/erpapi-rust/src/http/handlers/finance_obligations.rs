use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use crate::actions::finance::{
    LockedAccount, ModuleNotice, into_rejected_response, notify_module_viewers_in_tx, parse_optional_nullable_date_ymd,
    parse_required_enum, parse_required_positive_rupiah, rejected,
};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{parse_optional_nullable_string, parse_required_string};
use crate::http::handlers::rbac_employees_input::{body_of, invalid, parse_uuid_field};
use crate::models::FinanceTransaction;
use crate::models::print_device::parse_uuid;
use crate::models::print_job::format_rupiah;

const OBLIGATION_KINDS: [&str; 2] = ["receivable", "payable"];

/// `GET /api/finance/obligations`: lists receivables and payables newest first.
pub async fn index() -> laravel::Result<Json<Value>> {
    let rows = db::query!(
        "SELECT id, kind, counterparty_name, amount, paid_amount, due_date::text AS due_date,
                status, note, created_by, created_at
         FROM finance_obligations
         ORDER BY created_at DESC"
    )
    .select_as::<ObligationRow>()
    .await?;

    Ok(Json(
        json!({ "obligations": rows.iter().map(ObligationRow::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /api/finance/obligations`: creates an open receivable or payable record with audit log.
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
    let kind = parse_required_enum(object, "kind", &OBLIGATION_KINDS, &mut field_errors);
    let counterparty_name = parse_required_string(object, "counterparty_name", 2, 120, &mut field_errors);
    let amount = parse_required_positive_rupiah(object, "amount", &mut field_errors);
    let due_date = parse_optional_nullable_date_ymd(object, "due_date", &mut field_errors);
    let note = parse_optional_nullable_string(object, "note", 500, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (kind, counterparty_name, amount) = (
        kind.expect("validated"),
        counterparty_name.expect("validated"),
        amount.expect("validated"),
    );

    let due_date_ref = due_date.as_deref();
    let note_ref = note.as_deref();
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let created = db::transaction(async |tx| {
        let ob = db::query!(
            tx,
            "INSERT INTO finance_obligations (kind, counterparty_name, amount, due_date, note, created_by, created_at)
             VALUES ({kind}, {counterparty_name}, {amount}, {due_date_ref}::date, {note_ref}, {actor}, {now})
             RETURNING id, kind, counterparty_name, amount, paid_amount, due_date::text AS due_date,
                       status, note, created_by, created_at"
        )
        .insert_returning_as::<ObligationRow>()
        .await?
        .expect("inserted obligation must be returned");

        let entity = ob.id.to_string();
        let after_data = ob.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'finance', 'create_obligation', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok(ob)
    })
    .await?;

    Ok((StatusCode::CREATED, Json(json!({ "obligation": created.to_json() }))).into_response())
}

/// `POST /api/finance/obligations/{id}/pay`: applies a partial or full payment against an obligation and posts the cash tx.
pub async fn pay(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(ob_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid obligation id UUID.")));
    };

    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let account_id = parse_uuid_field(object, "account_id", &mut field_errors);
    let amount = parse_required_positive_rupiah(object, "amount", &mut field_errors);
    let receipt_object_key = parse_optional_nullable_string(object, "receipt_object_key", 255, &mut field_errors);
    let note = parse_optional_nullable_string(object, "note", 300, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (account_id, amount) = (account_id.expect("validated"), amount.expect("validated"));

    let actor = user.employee.id;
    let auth_user_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(ob) = db::query!(
            tx,
            "SELECT id, kind, counterparty_name, amount, paid_amount, due_date::text AS due_date,
                    status, note, created_by, created_at
             FROM finance_obligations WHERE id = {ob_id} FOR UPDATE"
        )
        .select_one_as::<ObligationRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Obligation not found."));
        };

        if ob.status == "paid" || ob.status == "void" {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Obligation is already {}.", ob.status),
            ));
        }

        let remaining = ob.amount - ob.paid_amount;
        if amount > remaining {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Payment exceeds remaining obligation ({remaining})."),
            ));
        }

        let Some(acc) = db::query!(
            tx,
            "SELECT id, name, balance, is_active FROM finance_accounts WHERE id = {account_id} FOR UPDATE"
        )
        .select_one_as::<LockedAccount>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Finance account not found."));
        };

        let tx_type = if ob.kind == "receivable" { "income" } else { "expense" };
        if tx_type == "expense" && acc.balance < amount {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Insufficient balance in {}.", acc.name),
            ));
        }

        let next_balance = if tx_type == "income" {
            acc.balance + amount
        } else {
            acc.balance - amount
        };
        db::query!(
            tx,
            "UPDATE finance_accounts SET balance = {next_balance} WHERE id = {acc.id}"
        )
        .update()
        .await?;

        let next_paid = ob.paid_amount + amount;
        let next_status = if next_paid >= ob.amount { "paid" } else { "partial" };
        let updated_ob = db::query!(
            tx,
            "UPDATE finance_obligations
             SET paid_amount = {next_paid}, status = {next_status}
             WHERE id = {ob.id}
             RETURNING id, kind, counterparty_name, amount, paid_amount, due_date::text AS due_date,
                       status, note, created_by, created_at"
        )
        .update_returning_as::<ObligationRow>()
        .await?
        .expect("locked obligation must update");

        let description = note.as_deref().filter(|s| !s.is_empty()).map_or_else(
            || {
                let prefix = if ob.kind == "receivable" {
                    "Pelunasan Piutang"
                } else {
                    "Pembayaran Hutang"
                };
                format!("{prefix}: {}", ob.counterparty_name)
            },
            str::to_owned,
        );
        let receipt_ref = receipt_object_key.as_deref();
        let now = laravel::now().timestamp();
        let fin_tx = db::query!(
            tx,
            "INSERT INTO finance_transactions (
                account_id, type, amount, description, reference_type, reference_id,
                receipt_object_key, status, created_by, approved_by, transacted_at
             ) VALUES (
                {acc.id}, {tx_type}, {amount}, {description}, 'obligation', {ob.id},
                {receipt_ref}, 'posted', {actor}, {actor}, {now}
             )
             RETURNING *"
        )
        .insert_returning_as::<FinanceTransaction>()
        .await?
        .expect("inserted finance transaction must be returned");

        let entity = ob.id.to_string();
        let before_data = ob.to_json();
        let after_data = json!({ "obligation": updated_ob.to_json(), "transaction": fin_tx.to_json() });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'pay_obligation', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "obligation_id": ob.id,
            "transaction_id": fin_tx.id,
            "amount": amount.to_string(),
        });
        emit_erp_event_in_tx(tx, "erp:finance", "obligation_paid", &event_payload).await?;

        let title = if ob.kind == "receivable" {
            "Piutang dibayar"
        } else {
            "Hutang dibayar"
        };
        let remaining_after = updated_ob.amount - updated_ob.paid_amount;
        let notice_body = format!(
            "{}: {} (sisa {}).",
            ob.counterparty_name,
            format_rupiah(amount),
            format_rupiah(remaining_after)
        );
        notify_module_viewers_in_tx(
            tx,
            "finance",
            ModuleNotice {
                event_type: "obligation_paid",
                title,
                body: &notice_body,
                exclude_auth_user_id: auth_user_id,
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;

        Ok((updated_ob, fin_tx))
    })
    .await;

    let (obligation, fin_tx) = match outcome {
        Ok(pair) => pair,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({
        "obligation": obligation.to_json(),
        "transaction": fin_tx.to_json(),
    }))
    .into_response())
}

#[derive(db::FromRow)]
struct ObligationRow {
    id: Uuid,
    kind: String,
    counterparty_name: String,
    amount: i64,
    paid_amount: i64,
    due_date: Option<String>,
    status: String,
    note: Option<String>,
    created_by: Uuid,
    created_at: Timestamp,
}

impl ObligationRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "counterparty_name": self.counterparty_name,
            "amount": self.amount.to_string(),
            "paid_amount": self.paid_amount.to_string(),
            "due_date": self.due_date,
            "status": self.status,
            "note": self.note,
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}
