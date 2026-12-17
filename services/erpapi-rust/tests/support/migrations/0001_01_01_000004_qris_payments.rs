use laravel::db::AnyTransaction;

/// QRIS payments the cashier waits for, and the signals from the merchant's phone that confirm them.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!(
        "../../../../../packages/db/migrations/20261217_qris_payments.sql"
    ))
    .unprepared()
    .await?;

    Ok(())
}
