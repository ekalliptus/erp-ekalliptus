use laravel::db::AnyTransaction;

/// Website orders from ekalliptus.com, which the CRM Supabase used to hold.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!(
        "../../../../../packages/db/migrations/20261214_website_orders.sql"
    ))
    .unprepared()
    .await?;

    Ok(())
}
