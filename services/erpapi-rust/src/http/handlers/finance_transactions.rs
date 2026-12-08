use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::upload_and_sign_download;
use crate::actions::finance::{
    ModuleNotice, into_rejected_response, lock_accounts_sorted, notify_module_viewers_in_tx, parse_required_enum,
    parse_required_positive_rupiah, rejected,
};
use crate::actions::finance_pdf::{InvoicePdfInput, generate_invoice_pdf};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{
    parse_optional_enum, parse_optional_nullable_string, parse_patch_uuid, parse_required_string,
};
use crate::http::handlers::rbac_employees_input::{body_of, invalid, parse_uuid_field};
use crate::models::print_device::parse_uuid;
use crate::models::print_job::format_rupiah;

const TX_TYPES: [&str; 3] = ["income", "expense", "transfer"];
const TX_INPUT_STATUSES: [&str; 2] = ["pending", "posted"];
const SIGNED_URL_TTL_SECONDS: i64 = 3600;

#[laravel::query]
pub struct TransactionQuery {
    pub status: Option<String>,
    #[serde(rename = "type")]
    pub tx_type: Option<String>,
    pub account_id: Option<String>,
    pub limit: Option<i64>,
}

/// `GET /api/finance/transactions`: lists transactions newest first with optional status, type, account, and limit filters.
pub async fn index(Query(query): Query<TransactionQuery>) -> laravel::Result<Response> {
    let status_filter = query
        .status
        .as_deref()
        .filter(|s| matches!(*s, "pending" | "posted" | "void"));
    let type_filter = query
        .tx_type
        .as_deref()
        .filter(|s| matches!(*s, "income" | "expense" | "transfer"));
    let account_id = match query.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => match parse_uuid(raw) {
            Some(uuid) => Some(uuid),
            None => return Ok(invalid(json!("Invalid account_id UUID."))),
        },
        None => None,
    };
    let limit = query.limit.filter(|&l| l > 0).unwrap_or(100).min(300);

    let account_id_ref = account_id.as_ref();
    let rows = db::query!(
        "SELECT t.id, t.account_id, t.target_account_id, t.category_id, t.type AS tx_type, t.amount,
                t.description, t.reference_type, t.reference_id, t.receipt_object_key, t.status,
                t.created_by, t.approved_by, t.transacted_at,
                a.name AS account_name, c.name AS category_name
         FROM finance_transactions t
         JOIN finance_accounts a ON a.id = t.account_id
         LEFT JOIN finance_categories c ON c.id = t.category_id
         WHERE ({status_filter}::text IS NULL OR t.status = {status_filter}::text)
           AND ({type_filter}::text IS NULL OR t.type = {type_filter}::text)
           AND ({account_id_ref}::uuid IS NULL OR t.account_id = {account_id_ref}::uuid)
         ORDER BY t.transacted_at DESC
         LIMIT {limit}"
    )
    .select_as::<ListedTransactionRow>()
    .await?;

    Ok(Json(json!({
        "transactions": rows.iter().map(ListedTransactionRow::to_json).collect::<Vec<_>>()
    }))
    .into_response())
}

/// `POST /api/finance/transactions`: creates an income, expense, or transfer, updating balances atomically when posted.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreateTransactionInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    if input.status == "posted" && !user.permissions.contains("finance:approve") {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Forbidden: finance:approve required to post transactions directly." })),
        )
            .into_response());
    }

    let actor = user.employee.id;
    let auth_user_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();
    let lock_ids = match input.tx_type.as_str() {
        "transfer" => match input.target_account_id {
            Some(target) => vec![input.account_id, target],
            None => vec![input.account_id],
        },
        _ => vec![input.account_id],
    };

    let outcome = db::transaction(async |tx| {
        let locked = lock_accounts_sorted(tx, &lock_ids, |acc_id| {
            format!("Finance account {acc_id} not found.")
        })
        .await?;
        let source_acc = locked.get(&input.account_id).expect("source locked");
        if !source_acc.is_active {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Finance account {} is inactive.", source_acc.name),
            ));
        }

        let mut before_balances = BTreeMap::new();
        before_balances.insert(source_acc.id.to_string(), source_acc.balance.to_string());
        let mut after_balances = BTreeMap::new();

        if input.status == "posted" {
            match input.tx_type.as_str() {
                "income" => {
                    let next_bal = source_acc
                        .balance
                        .checked_add(input.amount)
                        .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance."))?;
                    db::query!(
                        tx,
                        "UPDATE finance_accounts SET balance = {next_bal} WHERE id = {source_acc.id}"
                    )
                    .update()
                    .await?;
                    after_balances.insert(source_acc.id.to_string(), next_bal.to_string());
                }
                "expense" => {
                    if source_acc.balance < input.amount {
                        return Err(rejected(
                            StatusCode::BAD_REQUEST,
                            format!(
                                "Insufficient balance in {} ({} < {}).",
                                source_acc.name, source_acc.balance, input.amount
                            ),
                        ));
                    }
                    let next_bal = source_acc
                        .balance
                        .checked_sub(input.amount)
                        .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance."))?;
                    db::query!(
                        tx,
                        "UPDATE finance_accounts SET balance = {next_bal} WHERE id = {source_acc.id}"
                    )
                    .update()
                    .await?;
                    after_balances.insert(source_acc.id.to_string(), next_bal.to_string());
                }
                "transfer" => {
                    if let Some(target_id) = input.target_account_id {
                        let target_acc = locked.get(&target_id).expect("target locked");
                        if !target_acc.is_active {
                            return Err(rejected(
                                StatusCode::BAD_REQUEST,
                                format!("Finance account {} is inactive.", target_acc.name),
                            ));
                        }
                        before_balances.insert(target_acc.id.to_string(), target_acc.balance.to_string());
                        if source_acc.balance < input.amount {
                            return Err(rejected(
                                StatusCode::BAD_REQUEST,
                                format!("Insufficient balance in {} for transfer.", source_acc.name),
                            ));
                        }
                        let next_source = source_acc
                            .balance
                            .checked_sub(input.amount)
                            .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance."))?;
                        let next_target = target_acc
                            .balance
                            .checked_add(input.amount)
                            .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance."))?;
                        db::query!(
                            tx,
                            "UPDATE finance_accounts SET balance = {next_source} WHERE id = {source_acc.id}"
                        )
                        .update()
                        .await?;
                        db::query!(
                            tx,
                            "UPDATE finance_accounts SET balance = {next_target} WHERE id = {target_acc.id}"
                        )
                        .update()
                        .await?;
                        after_balances.insert(source_acc.id.to_string(), next_source.to_string());
                        after_balances.insert(target_acc.id.to_string(), next_target.to_string());
                    }
                }
                _ => {}
            }
        }

        let target_account_id = if input.tx_type == "transfer" {
            input.target_account_id
        } else {
            None
        };
        let target_ref = target_account_id.as_ref();
        let category_ref = input.category_id.as_ref();
        let reference_type_ref = input.reference_type.as_deref();
        let reference_id_ref = input.reference_id.as_ref();
        let receipt_ref = input.receipt_object_key.as_deref();
        let approved_by = if input.status == "posted" { Some(actor) } else { None };
        let approved_by_ref = approved_by.as_ref();
        let now = laravel::now().timestamp();

        let inserted = db::query!(
            tx,
            "INSERT INTO finance_transactions (
                account_id, target_account_id, category_id, type, amount, description,
                reference_type, reference_id, receipt_object_key, status, created_by, approved_by, transacted_at
             ) VALUES (
                {input.account_id}, {target_ref}, {category_ref}, {input.tx_type}, {input.amount}, {input.description},
                {reference_type_ref}, {reference_id_ref}, {receipt_ref}, {input.status}, {actor}, {approved_by_ref}, {now}
             )
             RETURNING id, account_id, target_account_id, category_id, type AS tx_type, amount,
                       description, status, receipt_object_key, transacted_at, pg_current_xact_id()::text AS txid"
        )
        .insert_returning_as::<CreatedTransactionRow>()
        .await?
        .expect("inserted finance transaction must be returned");

        let entity = inserted.id.to_string();
        let tx_json = inserted.to_json();
        let action = format!("create_{}", input.tx_type);
        let before_data = json!({ "balances": before_balances });
        let after_data = json!({ "transaction": tx_json, "balances": after_balances });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', {action}, {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "transaction_id": inserted.id,
            "type": inserted.tx_type,
            "amount": inserted.amount.to_string(),
            "status": inserted.status,
            "account_id": inserted.account_id,
            "balances": after_balances,
        });
        emit_erp_event_in_tx(tx, "erp:finance", "transaction_recorded", &event_payload).await?;

        let title = match input.tx_type.as_str() {
            "income" => "Kas masuk dicatat",
            "expense" => "Kas keluar dicatat",
            _ => "Transfer antar kas dicatat",
        };
        let prefix = if input.status == "pending" {
            "Menunggu persetujuan: "
        } else {
            ""
        };
        let desc_suffix = if input.description.is_empty() {
            String::new()
        } else {
            format!(" ({})", input.description)
        };
        let body = format!("{prefix}{}: {}{desc_suffix}", source_acc.name, format_rupiah(input.amount));
        notify_module_viewers_in_tx(
            tx,
            "finance",
            ModuleNotice {
                event_type: "transaction_recorded",
                title,
                body: &body,
                exclude_auth_user_id: auth_user_id,
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;

        Ok(inserted)
    })
    .await;

    let inserted = match outcome {
        Ok(inserted) => inserted,
        Err(error) => return into_rejected_response(error),
    };

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "transaction": inserted.to_json(),
            "txid": inserted.txid,
        })),
    )
        .into_response())
}

/// `POST /api/finance/transactions/{id}/approve`: posts a pending transaction and updates account balance(s).
pub async fn approve(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(tx_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid transaction id UUID.")));
    };

    let actor = user.employee.id;
    let auth_user_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();

    let outcome =
        db::transaction(async |tx| {
            let Some(row) = db::query!(tx, "SELECT * FROM finance_transactions WHERE id = {tx_id} FOR UPDATE")
                .select_one_as::<crate::models::FinanceTransaction>()
                .await?
            else {
                return Err(rejected(StatusCode::NOT_FOUND, "Transaction not found."));
            };

            if row.status != "pending" {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    format!("Cannot approve transaction in status {}.", row.status),
                ));
            }

            let lock_ids = match (row.tx_type.as_str(), row.target_account_id) {
                ("transfer", Some(target)) => vec![row.account_id, target],
                _ => vec![row.account_id],
            };
            let accounts = lock_accounts_sorted(tx, &lock_ids, |_| "Account not found.".to_owned()).await?;
            let src = accounts.get(&row.account_id).expect("source locked");
            if !src.is_active {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    format!("Finance account {} is inactive.", src.name),
                ));
            }

            match row.tx_type.as_str() {
                "income" => {
                    let next_bal = src
                        .balance
                        .checked_add(row.amount)
                        .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance."))?;
                    db::query!(
                        tx,
                        "UPDATE finance_accounts SET balance = {next_bal} WHERE id = {src.id}"
                    )
                    .update()
                    .await?;
                }
                "expense" => {
                    if src.balance < row.amount {
                        return Err(rejected(
                            StatusCode::BAD_REQUEST,
                            format!("Insufficient balance in {}.", src.name),
                        ));
                    }
                    let next_bal = src
                        .balance
                        .checked_sub(row.amount)
                        .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance."))?;
                    db::query!(
                        tx,
                        "UPDATE finance_accounts SET balance = {next_bal} WHERE id = {src.id}"
                    )
                    .update()
                    .await?;
                }
                "transfer" => {
                    if let Some(target_id) = row.target_account_id {
                        let dst = accounts.get(&target_id).expect("target locked");
                        if !dst.is_active {
                            return Err(rejected(
                                StatusCode::BAD_REQUEST,
                                format!("Finance account {} is inactive.", dst.name),
                            ));
                        }
                        if src.balance < row.amount {
                            return Err(rejected(
                                StatusCode::BAD_REQUEST,
                                format!("Insufficient balance in {}.", src.name),
                            ));
                        }
                        let next_src = src.balance.checked_sub(row.amount).ok_or_else(|| {
                            rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance.")
                        })?;
                        let next_dst = dst.balance.checked_add(row.amount).ok_or_else(|| {
                            rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance.")
                        })?;
                        db::query!(
                            tx,
                            "UPDATE finance_accounts SET balance = {next_src} WHERE id = {src.id}"
                        )
                        .update()
                        .await?;
                        db::query!(
                            tx,
                            "UPDATE finance_accounts SET balance = {next_dst} WHERE id = {dst.id}"
                        )
                        .update()
                        .await?;
                    }
                }
                _ => {}
            }

            let posted = db::query!(
                tx,
                "UPDATE finance_transactions
             SET status = 'posted', approved_by = {actor}
             WHERE id = {row.id}
             RETURNING id, status, pg_current_xact_id()::text AS txid"
            )
            .update_returning_as::<StatusTxidRow>()
            .await?
            .expect("locked transaction must update");

            let entity = row.id.to_string();
            let before_data = row.to_json();
            let after_data = json!(posted);
            db::query!(
                tx,
                "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'approve_transaction', {entity}, {before_data}, {after_data})"
            )
            .insert()
            .await?;

            let event_payload = json!({
                "transaction_id": row.id,
                "amount": row.amount.to_string(),
            });
            emit_erp_event_in_tx(tx, "erp:finance", "transaction_approved", &event_payload).await?;

            let label = tx_type_label(&row.tx_type);
            let body = format!(
                "{label} {} disetujui oleh {}.",
                format_rupiah(row.amount),
                user.employee.full_name
            );
            notify_module_viewers_in_tx(
                tx,
                "finance",
                ModuleNotice {
                    event_type: "transaction_approved",
                    title: "Transaksi disetujui",
                    body: &body,
                    exclude_auth_user_id: auth_user_id,
                    actor_employee_id: Some(actor),
                    entity_id: Some(&entity),
                },
            )
            .await?;

            Ok(posted)
        })
        .await;

    let posted = match outcome {
        Ok(posted) => posted,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "transaction": posted })).into_response())
}

/// `POST /api/finance/transactions/{id}/void`: marks a transaction void and reverses balances if it was posted.
pub async fn void(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(tx_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid transaction id UUID.")));
    };

    let actor = user.employee.id;
    let auth_user_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();

    let outcome =
        db::transaction(async |tx| {
            let Some(row) = db::query!(tx, "SELECT * FROM finance_transactions WHERE id = {tx_id} FOR UPDATE")
                .select_one_as::<crate::models::FinanceTransaction>()
                .await?
            else {
                return Err(rejected(StatusCode::NOT_FOUND, "Transaction not found."));
            };

            if row.status == "void" {
                return Err(rejected(StatusCode::BAD_REQUEST, "Transaction is already void."));
            }
            if matches!(row.reference_type.as_deref(), Some("pos_sale") | Some("payroll_run")) {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    "Cannot void linked POS/payroll transaction directly; use the POS void or payroll workflow.",
                ));
            }

            if row.status == "posted" {
                let lock_ids = match (row.tx_type.as_str(), row.target_account_id) {
                    ("transfer", Some(target)) => vec![row.account_id, target],
                    _ => vec![row.account_id],
                };
                let accounts = lock_accounts_sorted(tx, &lock_ids, |_| "Account not found.".to_owned()).await?;
                let src = accounts.get(&row.account_id).expect("source locked");

                match row.tx_type.as_str() {
                    "income" => {
                        if src.balance < row.amount {
                            return Err(rejected(
                                StatusCode::BAD_REQUEST,
                                format!("Cannot void income: {} balance is lower than amount.", src.name),
                            ));
                        }
                        let next_bal = src.balance.checked_sub(row.amount).ok_or_else(|| {
                            rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance.")
                        })?;
                        db::query!(
                            tx,
                            "UPDATE finance_accounts SET balance = {next_bal} WHERE id = {src.id}"
                        )
                        .update()
                        .await?;
                    }
                    "expense" => {
                        let next_bal = src.balance.checked_add(row.amount).ok_or_else(|| {
                            rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance.")
                        })?;
                        db::query!(
                            tx,
                            "UPDATE finance_accounts SET balance = {next_bal} WHERE id = {src.id}"
                        )
                        .update()
                        .await?;
                    }
                    "transfer" => {
                        if let Some(target_id) = row.target_account_id {
                            let dst = accounts.get(&target_id).expect("target locked");
                            if dst.balance < row.amount {
                                return Err(rejected(
                                    StatusCode::BAD_REQUEST,
                                    format!("Cannot void transfer: {} balance is lower than amount.", dst.name),
                                ));
                            }
                            let next_src = src.balance.checked_add(row.amount).ok_or_else(|| {
                                rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance.")
                            })?;
                            let next_dst = dst.balance.checked_sub(row.amount).ok_or_else(|| {
                                rejected(StatusCode::BAD_REQUEST, "Arithmetic overflow on account balance.")
                            })?;
                            db::query!(
                                tx,
                                "UPDATE finance_accounts SET balance = {next_src} WHERE id = {src.id}"
                            )
                            .update()
                            .await?;
                            db::query!(
                                tx,
                                "UPDATE finance_accounts SET balance = {next_dst} WHERE id = {dst.id}"
                            )
                            .update()
                            .await?;
                        }
                    }
                    _ => {}
                }
            }

            if row.reference_type.as_deref() == Some("print_job")
                && let Some(job_id) = row.reference_id
            {
                db::query!(
                    tx,
                    "UPDATE print_jobs SET finance_transaction_id = NULL, finance_posted_at = NULL WHERE id = {job_id}"
                )
                .update()
                .await?;
            }

            let voided = db::query!(
                tx,
                "UPDATE finance_transactions
             SET status = 'void'
             WHERE id = {row.id}
             RETURNING id, status, pg_current_xact_id()::text AS txid"
            )
            .update_returning_as::<StatusTxidRow>()
            .await?
            .expect("locked transaction must update");

            let entity = row.id.to_string();
            let before_data = row.to_json();
            let after_data = json!(voided);
            db::query!(
                tx,
                "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'void_transaction', {entity}, {before_data}, {after_data})"
            )
            .insert()
            .await?;

            let event_payload = json!({ "transaction_id": row.id });
            emit_erp_event_in_tx(tx, "erp:finance", "transaction_voided", &event_payload).await?;

            let label = tx_type_label(&row.tx_type);
            let body = format!(
                "{label} {} dibatalkan oleh {}.",
                format_rupiah(row.amount),
                user.employee.full_name
            );
            notify_module_viewers_in_tx(
                tx,
                "finance",
                ModuleNotice {
                    event_type: "transaction_voided",
                    title: "Transaksi dibatalkan",
                    body: &body,
                    exclude_auth_user_id: auth_user_id,
                    actor_employee_id: Some(actor),
                    entity_id: Some(&entity),
                },
            )
            .await?;

            Ok(voided)
        })
        .await;

    let voided = match outcome {
        Ok(voided) => voided,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "transaction": voided })).into_response())
}

/// `GET /api/finance/transactions/{id}/invoice-pdf`: renders an invoice PDF, uploads to storage, and returns a signed URL.
pub async fn invoice_pdf(Params(id): Params<String>) -> laravel::Result<Response> {
    let Some(tx_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid transaction id UUID.")));
    };

    let Some(row) = db::query!(
        "SELECT t.id, t.type AS tx_type, t.amount, t.description, t.status, t.transacted_at,
                a.name AS account_name, c.name AS category_name, e.full_name AS creator_name
         FROM finance_transactions t
         JOIN finance_accounts a ON a.id = t.account_id
         LEFT JOIN finance_categories c ON c.id = t.category_id
         JOIN employees e ON e.id = t.created_by
         WHERE t.id = {tx_id}
         LIMIT 1"
    )
    .select_one_as::<InvoiceRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Transaction not found." })),
        )
            .into_response());
    };

    let id_str = row.id.to_string();
    let pdf_bytes = generate_invoice_pdf(&InvoicePdfInput {
        id: &id_str,
        account_name: &row.account_name,
        category_name: row.category_name.as_deref(),
        tx_type: &row.tx_type,
        amount: row.amount,
        description: &row.description,
        status: &row.status,
        transacted_at: row.transacted_at,
        created_by_name: &row.creator_name,
    });

    let object_key = format!("invoices/{id_str}.pdf");
    let download_url =
        upload_and_sign_download(&object_key, pdf_bytes, "application/pdf", SIGNED_URL_TTL_SECONDS).await?;

    Ok(Json(json!({
        "object_key": object_key,
        "download_url": download_url,
    }))
    .into_response())
}

fn tx_type_label(tx_type: &str) -> &'static str {
    match tx_type {
        "transfer" => "Transfer",
        "income" => "Kas masuk",
        _ => "Kas keluar",
    }
}

struct CreateTransactionInput {
    account_id: Uuid,
    target_account_id: Option<Uuid>,
    category_id: Option<Uuid>,
    tx_type: String,
    amount: i64,
    description: String,
    reference_type: Option<String>,
    reference_id: Option<Uuid>,
    receipt_object_key: Option<String>,
    status: String,
}

impl CreateTransactionInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let account_id = parse_uuid_field(object, "account_id", &mut field_errors);
        let target_account_id = parse_patch_uuid(object, "target_account_id", &mut field_errors).flatten();
        let category_id = parse_patch_uuid(object, "category_id", &mut field_errors).flatten();
        let tx_type = parse_required_enum(object, "type", &TX_TYPES, &mut field_errors);
        let amount = parse_required_positive_rupiah(object, "amount", &mut field_errors);
        let description = parse_required_string(object, "description", 1, 500, &mut field_errors);
        let reference_type = parse_optional_nullable_string(object, "reference_type", 64, &mut field_errors);
        let reference_id = parse_patch_uuid(object, "reference_id", &mut field_errors).flatten();
        let receipt_object_key = parse_optional_nullable_string(object, "receipt_object_key", 255, &mut field_errors);
        let status = parse_optional_enum(object, "status", &TX_INPUT_STATUSES, &mut field_errors)
            .unwrap_or_else(|| "posted".to_owned());

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        let account_id = account_id.expect("validated");
        let tx_type = tx_type.expect("validated");
        if tx_type == "transfer" && (target_account_id.is_none() || target_account_id == Some(account_id)) {
            return Err(json!({
                "formErrors": ["Transfer requires a different target_account_id."],
                "fieldErrors": {},
            }));
        }

        Ok(Self {
            account_id,
            target_account_id,
            category_id,
            tx_type,
            amount: amount.expect("validated"),
            description: description.expect("validated"),
            reference_type,
            reference_id,
            receipt_object_key,
            status,
        })
    }
}

#[derive(db::FromRow)]
struct ListedTransactionRow {
    id: Uuid,
    account_id: Uuid,
    target_account_id: Option<Uuid>,
    category_id: Option<Uuid>,
    tx_type: String,
    amount: i64,
    description: String,
    reference_type: Option<String>,
    reference_id: Option<Uuid>,
    receipt_object_key: Option<String>,
    status: String,
    created_by: Uuid,
    approved_by: Option<Uuid>,
    transacted_at: Timestamp,
    account_name: String,
    category_name: Option<String>,
}

impl ListedTransactionRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "account_id": self.account_id,
            "target_account_id": self.target_account_id,
            "category_id": self.category_id,
            "type": self.tx_type,
            "amount": self.amount.to_string(),
            "description": self.description,
            "reference_type": self.reference_type,
            "reference_id": self.reference_id,
            "receipt_object_key": self.receipt_object_key,
            "status": self.status,
            "created_by": self.created_by,
            "approved_by": self.approved_by,
            "transacted_at": format!("{:.3}", self.transacted_at),
            "account_name": self.account_name,
            "category_name": self.category_name,
        })
    }
}

#[derive(db::FromRow)]
struct CreatedTransactionRow {
    id: Uuid,
    account_id: Uuid,
    target_account_id: Option<Uuid>,
    category_id: Option<Uuid>,
    tx_type: String,
    amount: i64,
    description: String,
    status: String,
    receipt_object_key: Option<String>,
    transacted_at: Timestamp,
    txid: String,
}

impl CreatedTransactionRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "account_id": self.account_id,
            "target_account_id": self.target_account_id,
            "category_id": self.category_id,
            "type": self.tx_type,
            "amount": self.amount.to_string(),
            "description": self.description,
            "status": self.status,
            "receipt_object_key": self.receipt_object_key,
            "transacted_at": format!("{:.3}", self.transacted_at),
            "txid": self.txid,
        })
    }
}

#[derive(db::FromRow, serde::Serialize)]
struct StatusTxidRow {
    id: Uuid,
    status: String,
    txid: String,
}

#[derive(db::FromRow)]
struct InvoiceRow {
    id: Uuid,
    tx_type: String,
    amount: i64,
    description: String,
    status: String,
    transacted_at: Timestamp,
    account_name: String,
    category_name: Option<String>,
    creator_name: String,
}
