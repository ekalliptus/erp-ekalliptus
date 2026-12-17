use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!("../../../../../packages/db/migrations/20261217_qris_exact.sql"))
        .unprepared()
        .await?;
    Ok(())
}
