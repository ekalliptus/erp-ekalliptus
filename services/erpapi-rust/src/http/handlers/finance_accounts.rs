use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::{Timestamp, ToSpan};
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use crate::actions::finance::{into_rejected_response, parse_required_enum, rejected, unique_constraint_name};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{parse_optional_nullable_string, parse_optional_rupiah, parse_required_string};
use crate::http::handlers::rbac_employees_input::{body_of, invalid};

const ACCOUNT_TYPES: [&str; 4] = ["cash", "bank", "ewallet", "qris"];
const CATEGORY_KINDS: [&str; 2] = ["income", "expense"];

/// `GET /api/finance/accounts`: lists all finance accounts ordered by name.
pub async fn accounts_index() -> laravel::Result<Json<Value>> {
    let rows = db::query!("SELECT * FROM finance_accounts ORDER BY name ASC")
        .select_as::<FinanceAccountRow>()
        .await?;

    Ok(Json(
        json!({ "accounts": rows.iter().map(FinanceAccountRow::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /api/finance/accounts`: creates a finance account with audit log and realtime event.
pub async fn accounts_store(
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
    let name = parse_required_string(object, "name", 2, 100, &mut field_errors);
    let account_type = parse_required_enum(object, "type", &ACCOUNT_TYPES, &mut field_errors);
    let account_number = parse_optional_nullable_string(object, "account_number", 64, &mut field_errors);
    let initial_balance = parse_optional_rupiah(object, "initial_balance", &mut field_errors).unwrap_or(0);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (name, account_type) = (name.expect("validated"), account_type.expect("validated"));
    let account_number_ref = account_number.as_deref();
    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let created = db::transaction(async |tx| {
        let acc = db::query!(
            tx,
            "INSERT INTO finance_accounts (name, type, account_number, balance)
             VALUES ({name}, {account_type}, {account_number_ref}, {initial_balance})
             RETURNING *"
        )
        .insert_returning_as::<FinanceAccountRow>()
        .await
        .map_err(|error| {
            if unique_constraint_name(&error).as_deref() == Some("finance_accounts_name_unique") {
                return rejected(StatusCode::CONFLICT, "Nama akun kas sudah digunakan.");
            }
            error
        })?
        .expect("inserted finance account must be returned");

        let entity = acc.id.to_string();
        let after_data = acc.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'finance', 'create_account', {entity}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({ "account_id": acc.id, "name": acc.name });
        emit_erp_event_in_tx(tx, "erp:finance", "account_created", &event_payload).await?;

        Ok(acc)
    })
    .await;

    let acc = match created {
        Ok(acc) => acc,
        Err(error) => return into_rejected_response(error),
    };

    Ok((StatusCode::CREATED, Json(json!({ "account": acc.to_json() }))).into_response())
}

/// `GET /api/finance/categories`: lists all finance categories ordered by kind then name.
pub async fn categories_index() -> laravel::Result<Json<Value>> {
    let rows = db::query!("SELECT id, name, kind FROM finance_categories ORDER BY kind ASC, name ASC")
        .select_as::<FinanceCategoryRow>()
        .await?;

    Ok(Json(json!({ "categories": rows })))
}

/// `POST /api/finance/categories`: creates a finance category and records an audit log.
pub async fn categories_store(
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
    let name = parse_required_string(object, "name", 2, 80, &mut field_errors);
    let kind = parse_required_enum(object, "kind", &CATEGORY_KINDS, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (name, kind) = (name.expect("validated"), kind.expect("validated"));
    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let created = db::transaction(async |tx| {
        let cat = db::query!(
            tx,
            "INSERT INTO finance_categories (name, kind) VALUES ({name}, {kind}) RETURNING id, name, kind"
        )
        .insert_returning_as::<FinanceCategoryRow>()
        .await
        .map_err(|error| {
            if unique_constraint_name(&error).as_deref() == Some("finance_categories_name_kind_uq") {
                return rejected(StatusCode::CONFLICT, "Kategori keuangan sudah ada.");
            }
            error
        })?
        .expect("inserted finance category must be returned");

        let entity = cat.id.to_string();
        let after_data = json!(cat);
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'finance', 'create_category', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok(cat)
    })
    .await;

    let cat = match created {
        Ok(cat) => cat,
        Err(error) => return into_rejected_response(error),
    };

    Ok((StatusCode::CREATED, Json(json!({ "category": cat }))).into_response())
}

/// `GET /api/finance/summary`: cash balance, posted PnL, obligations, and 30-day Jakarta daily cashflow.
pub async fn summary() -> laravel::Result<Json<Value>> {
    let total_balance =
        db::query!("SELECT coalesce(sum(balance), 0)::text FROM finance_accounts WHERE is_active = true")
            .scalar::<String>()
            .await?
            .unwrap_or_else(|| "0".to_owned());

    let pnl = db::query!(
        "SELECT
            coalesce(sum(CASE WHEN type = 'income' AND status = 'posted' THEN amount ELSE 0 END), 0)::text AS total_income,
            coalesce(sum(CASE WHEN type = 'expense' AND status = 'posted' THEN amount ELSE 0 END), 0)::text AS total_expense
         FROM finance_transactions"
    )
    .select_one_as::<PnlRow>()
    .await?
    .unwrap_or_default();

    let since_30_ts = laravel::now().minus(30.days()).timestamp();
    let daily_series = db::query!(
        "SELECT
            to_char(date_trunc('day', transacted_at AT TIME ZONE 'Asia/Jakarta'), 'YYYY-MM-DD') AS day,
            coalesce(sum(CASE WHEN type = 'income' AND status = 'posted' THEN amount ELSE 0 END), 0)::text AS income,
            coalesce(sum(CASE WHEN type = 'expense' AND status = 'posted' THEN amount ELSE 0 END), 0)::text AS expense
         FROM finance_transactions
         WHERE transacted_at >= {since_30_ts}
         GROUP BY 1
         ORDER BY 1 ASC"
    )
    .select_as::<DailyCashflowRow>()
    .await?;

    let obligations = db::query!(
        "SELECT
            coalesce(sum(CASE WHEN kind = 'receivable' AND status IN ('open', 'partial') THEN amount - paid_amount ELSE 0 END), 0)::text AS open_receivable,
            coalesce(sum(CASE WHEN kind = 'payable' AND status IN ('open', 'partial') THEN amount - paid_amount ELSE 0 END), 0)::text AS open_payable
         FROM finance_obligations"
    )
    .select_one_as::<ObligationTotalsRow>()
    .await?
    .unwrap_or_default();

    let income_big: i128 = pnl.total_income.parse().unwrap_or(0);
    let expense_big: i128 = pnl.total_expense.parse().unwrap_or(0);

    Ok(Json(json!({
        "total_balance": total_balance,
        "total_income": income_big.to_string(),
        "total_expense": expense_big.to_string(),
        "net_profit": (income_big - expense_big).to_string(),
        "open_receivable": obligations.open_receivable,
        "open_payable": obligations.open_payable,
        "daily_cashflow": daily_series,
    })))
}

#[derive(db::FromRow)]
pub(crate) struct FinanceAccountRow {
    pub id: Uuid,
    pub name: String,
    #[db(rename = "type")]
    pub account_type: String,
    pub account_number: Option<String>,
    pub balance: i64,
    pub is_active: bool,
    pub created_at: Timestamp,
}

impl FinanceAccountRow {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "type": self.account_type,
            "account_number": self.account_number,
            "balance": self.balance.to_string(),
            "is_active": self.is_active,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow, serde::Serialize)]
struct FinanceCategoryRow {
    id: Uuid,
    name: String,
    kind: String,
}

#[derive(db::FromRow)]
struct PnlRow {
    total_income: String,
    total_expense: String,
}

impl Default for PnlRow {
    fn default() -> Self {
        Self {
            total_income: "0".to_owned(),
            total_expense: "0".to_owned(),
        }
    }
}

#[derive(db::FromRow, serde::Serialize)]
struct DailyCashflowRow {
    day: String,
    income: String,
    expense: String,
}

#[derive(db::FromRow)]
struct ObligationTotalsRow {
    open_receivable: String,
    open_payable: String,
}

impl Default for ObligationTotalsRow {
    fn default() -> Self {
        Self {
            open_receivable: "0".to_owned(),
            open_payable: "0".to_owned(),
        }
    }
}
