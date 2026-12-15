use laravel::db::AnyTransaction;

/// Service modifiers, pricing snapshots, and work orders for laptop repair jobs.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!(
        "../../../../../packages/db/migrations/20261215_service_pricing.sql"
    ))
    .unprepared()
    .await?;

    Ok(())
}
