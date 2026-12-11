use laravel::db::AnyTransaction;

/// The first change made after the production schema the baseline was captured from.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!(
        "../../../../../packages/db/migrations/20261211_print_maintenance_runs.sql"
    ))
    .unprepared()
    .await?;

    Ok(())
}
