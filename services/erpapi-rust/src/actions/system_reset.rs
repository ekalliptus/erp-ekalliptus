use laravel::db;
use laravel::str::Uuid;
use serde_json::{Value, json};

use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::handlers::agent_storage::delete_object;
use laravel::db::sqlx;

/// The tables a system reset empties, in the order the Node.js service deletes them.
pub const RESET_TABLES: [&str; 19] = [
    // Before pos_sales: an order that was charged points at its sale and keeps it from being deleted.
    "work_orders",
    "print_wa_outbox",
    "print_jobs",
    "pos_sale_items",
    "pos_sales",
    "payroll_items",
    "payroll_runs",
    "finance_transactions",
    "finance_obligations",
    "stock_movements",
    "purchase_orders",
    "inventory_stocks",
    "inventory_items",
    "suppliers",
    "attendances",
    "ai_usage_logs",
    "notifications",
    "erp_events",
    "audit_logs",
];

/// The object prefixes a reset may delete. Anything else in storage, such as portfolios and avatars, stays.
const TRANSACTIONAL_PREFIXES: [&str; 6] = ["receipt/", "selfie/", "slips/", "print-jobs/", "product/", "invoices/"];

/// Counts every operational table and summarises the master data a reset leaves alone.
pub async fn preview() -> laravel::Result<Value> {
    let mut counts = serde_json::Map::new();
    let mut total_rows = 0;
    for table in RESET_TABLES {
        let count: i32 = db::default_connection()?
            .query(sqlx::AssertSqlSafe(format!(
                "SELECT count(*)::int AS c FROM public.\"{table}\""
            )))
            .scalar()
            .await?
            .unwrap_or(0);
        total_rows += count;
        counts.insert(table.to_owned(), json!(count));
    }

    let accounts_to_zero: i32 = db::query!("SELECT count(*)::int AS c FROM finance_accounts WHERE balance <> 0")
        .scalar()
        .await?
        .unwrap_or(0);
    let portfolio_projects: i32 = db::query!("SELECT count(*)::int AS c FROM portfolio_projects")
        .scalar()
        .await?
        .unwrap_or(0);
    let app_releases: i32 = db::query!("SELECT count(*)::int AS c FROM app_releases")
        .scalar()
        .await?
        .unwrap_or(0);
    let employees: i32 = db::query!("SELECT count(*)::int AS c FROM employees")
        .scalar()
        .await?
        .unwrap_or(0);
    let ai_feature_configs: i32 = db::query!("SELECT count(*)::int AS c FROM ai_feature_configs")
        .scalar()
        .await?
        .unwrap_or(0);
    let print_devices: i32 = db::query!("SELECT count(*)::int AS c FROM print_devices")
        .scalar()
        .await?
        .unwrap_or(0);

    Ok(json!({
        "counts": counts,
        "total_rows": total_rows,
        "accounts_to_zero": accounts_to_zero,
        "preserved_summary": {
            "portfolio_projects": portfolio_projects,
            "app_releases": app_releases,
            "employees": employees,
            "ai_feature_configs": ai_feature_configs,
            "print_devices": print_devices,
        },
    }))
}

/// Empties the operational tables in one transaction, zeroes the cash accounts, then deletes the
/// transactional files from storage. A file that fails to delete is logged and skipped.
pub async fn execute(actor: Uuid, platform: &str) -> laravel::Result<Value> {
    let outcome = db::transaction(async |tx| {
        let keys = transactional_keys(tx).await?;

        let mut deleted_counts = serde_json::Map::new();
        let mut total_deleted: u64 = 0;
        for table in RESET_TABLES {
            // The table names come from the constant list above, never from a request.
            let removed = tx
                .query(sqlx::AssertSqlSafe(format!("DELETE FROM public.\"{table}\"")))
                .delete()
                .await?;
            deleted_counts.insert(table.to_owned(), json!(removed));
            total_deleted += removed;
        }
        tx.query("SELECT setval(pg_get_serial_sequence('public.erp_events', 'id'), 1, false)")
            .statement()
            .await?;

        let accounts_zeroed = tx
            .query("UPDATE public.finance_accounts SET balance = 0 WHERE balance <> 0")
            .update()
            .await?;

        let entity = "system";
        let after = json!({
            "deleted_counts": deleted_counts,
            "total_deleted": total_deleted,
            "accounts_zeroed": accounts_zeroed,
            "storage_keys_queued": keys.len(),
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'rbac', 'reset_all_operational_data', {entity}, {after})"
        )
        .insert()
        .await?;

        let payload = json!({ "actor_id": actor, "total_deleted": total_deleted, "accounts_zeroed": accounts_zeroed });
        for channel in ["erp:finance", "erp:inventory", "erp:attendance", "erp:printer"] {
            emit_erp_event_in_tx(tx, channel, "system_data_reset", &payload).await?;
        }

        Ok((deleted_counts, total_deleted, accounts_zeroed, keys))
    })
    .await?;

    let (deleted_counts, total_deleted, accounts_zeroed, keys) = outcome;
    let mut storage_objects_deleted = 0;
    for key in keys {
        match delete_object(&key).await {
            Ok(()) => storage_objects_deleted += 1,
            Err(error) => tracing::warn!(%key, %error, "[system-reset] Gagal menghapus objek storage"),
        }
    }

    Ok(json!({
        "ok": true,
        "deleted_counts": deleted_counts,
        "total_deleted": total_deleted,
        "accounts_zeroed": accounts_zeroed,
        "storage_objects_deleted": storage_objects_deleted,
    }))
}

/// Collects the storage objects the transactional tables point at, minus the ones an employee still uses.
async fn transactional_keys(tx: &mut laravel::db::AnyTransaction<'_>) -> laravel::Result<Vec<String>> {
    let protected: std::collections::BTreeSet<String> = db::query!(
        tx,
        "SELECT avatar_object_key AS key FROM employees WHERE avatar_object_key IS NOT NULL
         UNION SELECT face_reference_selfie_key FROM employees WHERE face_reference_selfie_key IS NOT NULL"
    )
    .select_as::<String>()
    .await?
    .into_iter()
    .collect();

    let candidates = db::query!(
        tx,
        "SELECT receipt_object_key AS key FROM finance_transactions WHERE receipt_object_key IS NOT NULL
         UNION ALL SELECT clock_in_selfie_key FROM attendances WHERE clock_in_selfie_key IS NOT NULL
         UNION ALL SELECT clock_out_selfie_key FROM attendances WHERE clock_out_selfie_key IS NOT NULL
         UNION ALL SELECT slip_pdf_object_key FROM payroll_items WHERE slip_pdf_object_key IS NOT NULL
         UNION ALL SELECT file_object_key FROM print_jobs WHERE file_object_key IS NOT NULL
         UNION ALL SELECT image_object_key FROM inventory_items WHERE image_object_key IS NOT NULL"
    )
    .select_as::<String>()
    .await?;

    let mut keys: Vec<String> = Vec::new();
    for candidate in candidates {
        let key = candidate.trim();
        let unsafe_key = key.is_empty() || key.contains("..") || key.starts_with('/') || key.contains('\\');
        let transactional = TRANSACTIONAL_PREFIXES.iter().any(|prefix| key.starts_with(prefix));
        if !unsafe_key && transactional && !protected.contains(key) && !keys.iter().any(|kept| kept == key) {
            keys.push(key.to_owned());
        }
    }

    Ok(keys)
}
