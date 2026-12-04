use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/support/erp_baseline.sql"
    )))
    .unprepared()
    .await?;

    Ok(())
}
