use std::collections::BTreeSet;

use laravel::db::{self, AnyTransaction};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Value, json};

use crate::actions::realtime::emit_erp_event_in_tx;
use crate::models::print_job::{build_wa_message_text, fallback_price};
use crate::models::{FinanceTransaction, PrintJob};

pub struct PostFinanceOutcome {
    pub job: PrintJob,
    pub transaction: FinanceTransaction,
    pub account_balance: i64,
}

#[derive(db::FromRow)]
struct PricingSpec {
    price_per_page: i64,
    duplex_discount_per_page: i64,
}

#[derive(db::FromRow)]
struct FinanceAccountLock {
    id: Uuid,
    name: String,
    balance: i64,
    is_active: bool,
}

/// Resolves active pricing for a paper size and color mode, falling back to Node's static matrix.
pub async fn resolve_pricing_for_spec(
    tx: &mut AnyTransaction<'_>,
    paper_size: &str,
    color_mode: &str,
) -> laravel::Result<(i64, i64)> {
    let rule = db::query!(
        tx,
        "SELECT price_per_page, duplex_discount_per_page
         FROM print_pricing_rules
         WHERE paper_size = {paper_size} AND color_mode = {color_mode} AND is_active = true
         LIMIT 1"
    )
    .select_one_as::<PricingSpec>()
    .await?;

    Ok(match rule {
        Some(spec) => (spec.price_per_page, spec.duplex_discount_per_page),
        None => (fallback_price(paper_size, color_mode), 0),
    })
}

pub async fn enqueue_wa_outbox_in_tx(tx: &mut AnyTransaction<'_>, job: &PrintJob, kind: &str) -> laravel::Result<()> {
    let Some(wa_chat_id) = job.wa_chat_id.as_deref().filter(|id| !id.is_empty()) else {
        return Ok(());
    };

    let message_text = build_wa_message_text(kind, job);
    db::query!(
        tx,
        "INSERT INTO print_wa_outbox (job_id, device_id, wa_chat_id, kind, message_text, status)
         VALUES ({job.id}, {job.device_id}, {wa_chat_id}, {kind}, {message_text}, 'pending')
         ON CONFLICT (job_id, kind) WHERE job_id IS NOT NULL
         DO UPDATE SET
             device_id = EXCLUDED.device_id,
             wa_chat_id = EXCLUDED.wa_chat_id,
             message_text = EXCLUDED.message_text,
             status = 'pending',
             attempt_count = 0,
             last_error = NULL,
             sent_at = NULL"
    )
    .insert()
    .await?;

    Ok(())
}

pub struct ApproverNotice<'a> {
    pub event_type: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub exclude_auth_user_id: Option<&'a str>,
    pub actor_employee_id: Option<Uuid>,
    pub entity_id: &'a str,
    pub payload: Value,
}

pub async fn notify_printer_approvers_in_tx(
    tx: &mut AnyTransaction<'_>,
    notice: ApproverNotice<'_>,
) -> laravel::Result<usize> {
    let rows = db::query!(
        tx,
        "SELECT e.auth_user_id
         FROM employees e
         JOIN role_permissions rp ON rp.role_id = e.role_id
         JOIN permissions p ON p.id = rp.permission_id
         WHERE p.module = 'printer'
           AND p.action = 'approve'
           AND e.is_active = true
           AND e.auth_user_id IS NOT NULL"
    )
    .select_as::<String>()
    .await?;

    let recipients: BTreeSet<String> = rows
        .into_iter()
        .filter(|id| !id.is_empty() && notice.exclude_auth_user_id != Some(id.as_str()))
        .collect();

    let count = recipients.len();
    for recipient_auth_user_id in recipients {
        db::query!(
            tx,
            "INSERT INTO notifications (
                recipient_auth_user_id, actor_employee_id, module, event_type,
                title, body, entity_id, payload
             ) VALUES (
                {recipient_auth_user_id}, {notice.actor_employee_id}, 'printer', {notice.event_type},
                {notice.title}, {notice.body}, {notice.entity_id}, {notice.payload}
             )"
        )
        .insert()
        .await?;
    }

    Ok(count)
}

/// Validates and posts a printed job's revenue into finance inside an open transaction.
pub async fn post_print_job_finance_in_tx(
    tx: &mut AnyTransaction<'_>,
    job_id: Uuid,
    account_id: Uuid,
    actor_id: Option<Uuid>,
    platform: &str,
) -> laravel::Result<Result<PostFinanceOutcome, (StatusCode, String)>> {
    let Some(job) = db::query!(tx, "SELECT * FROM print_jobs WHERE id = {job_id} FOR UPDATE")
        .select_one_as::<PrintJob>()
        .await?
    else {
        return Ok(Err((StatusCode::NOT_FOUND, "Print job tidak ditemukan.".to_owned())));
    };

    if job.status != "printed" {
        return Ok(Err((
            StatusCode::BAD_REQUEST,
            format!(
                "Hanya job berstatus selesai cetak (printed) yang bisa dicatat ke keuangan (status saat ini: {}).",
                job.status
            ),
        )));
    }
    if job.finance_transaction_id.is_some() {
        return Ok(Err((
            StatusCode::CONFLICT,
            "Print job ini sudah tercatat di transaksi keuangan.".to_owned(),
        )));
    }
    if job.total_price <= 0 {
        return Ok(Err((
            StatusCode::BAD_REQUEST,
            "Total biaya cetak harus lebih besar dari Rp0 untuk dicatat ke kas.".to_owned(),
        )));
    }

    let Some(account) = db::query!(
        tx,
        "SELECT id, name, balance, is_active FROM finance_accounts WHERE id = {account_id} FOR UPDATE"
    )
    .select_one_as::<FinanceAccountLock>()
    .await?
    else {
        return Ok(Err((
            StatusCode::NOT_FOUND,
            "Akun kas tujuan tidak ditemukan.".to_owned(),
        )));
    };

    if !account.is_active {
        return Ok(Err((
            StatusCode::BAD_REQUEST,
            format!("Akun kas \"{}\" sedang nonaktif.", account.name),
        )));
    }

    let Some(created_by_actor) = actor_id.or(job.approved_by).or(job.created_by) else {
        return Ok(Err((
            StatusCode::BAD_REQUEST,
            "Actor pencatat transaksi keuangan tidak tersedia.".to_owned(),
        )));
    };

    let category_id = db::query!(
        tx,
        "SELECT id FROM finance_categories WHERE name = 'Jasa Cetak & Print' AND kind = 'income' LIMIT 1"
    )
    .scalar::<Uuid>()
    .await?;

    let next_balance = account.balance + job.total_price;
    db::query!(
        tx,
        "UPDATE finance_accounts SET balance = {next_balance} WHERE id = {account.id}"
    )
    .update()
    .await?;

    let now = laravel::now().timestamp();
    let description: String = format!(
        "Cetak {} - {} ({} hal x {})",
        job.job_code, job.file_name, job.pages_to_print, job.copies
    )
    .chars()
    .take(480)
    .collect();
    let approved_by_actor = job.approved_by.unwrap_or(created_by_actor);

    let transaction = db::query!(
        tx,
        "INSERT INTO finance_transactions (
            account_id, category_id, type, amount, description,
            reference_type, reference_id, status, created_by, approved_by, transacted_at
         ) VALUES (
            {account.id}, {category_id}, 'income', {job.total_price}, {description},
            'print_job', {job.id}, 'posted', {created_by_actor}, {approved_by_actor}, {now}
         )
         RETURNING *"
    )
    .insert_returning_as::<FinanceTransaction>()
    .await?
    .expect("inserted finance transaction must be returned");

    let updated_job = db::query!(
        tx,
        "UPDATE print_jobs
         SET finance_account_id = {account.id},
             finance_transaction_id = {transaction.id},
             finance_posted_at = {now},
             updated_at = {now}
         WHERE id = {job.id}
         RETURNING *"
    )
    .update_returning_as::<PrintJob>()
    .await?
    .expect("updated print job must be returned");

    let tx_entity = transaction.id.to_string();
    let fin_before = json!({
        "account_id": account.id,
        "balance": account.balance.to_string(),
    });
    let fin_after = json!({
        "account_id": account.id,
        "balance": next_balance.to_string(),
        "amount": job.total_price.to_string(),
        "print_job_id": job.id,
        "job_code": job.job_code,
    });
    db::query!(
        tx,
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
         VALUES ({actor_id}, {platform}, 'finance', 'post_print_income', {tx_entity}, {fin_before}, {fin_after})"
    )
    .insert()
    .await?;

    let job_entity = job.id.to_string();
    let job_before = json!({
        "finance_transaction_id": null,
        "finance_account_id": job.finance_account_id,
    });
    let job_after = json!({
        "finance_transaction_id": transaction.id,
        "finance_account_id": account.id,
        "total_price": job.total_price.to_string(),
    });
    db::query!(
        tx,
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
         VALUES ({actor_id}, {platform}, 'printer', 'post_finance', {job_entity}, {job_before}, {job_after})"
    )
    .insert()
    .await?;

    let fin_event = json!({
        "transaction_id": transaction.id,
        "account_id": account.id,
        "amount": job.total_price.to_string(),
        "print_job_id": job.id,
        "job_code": job.job_code,
    });
    emit_erp_event_in_tx(tx, "erp:finance", "print_income_posted", &fin_event).await?;

    let print_event = json!({
        "job_id": job.id,
        "job_code": job.job_code,
        "finance_transaction_id": transaction.id,
        "finance_account_id": account.id,
        "total_price": job.total_price.to_string(),
    });
    emit_erp_event_in_tx(tx, "erp:printer", "job_finance_posted", &print_event).await?;

    Ok(Ok(PostFinanceOutcome {
        job: updated_job,
        transaction,
        account_balance: next_balance,
    }))
}
