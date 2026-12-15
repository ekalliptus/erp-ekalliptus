mod support;

use laravel::db;
use laravel::db::sqlx;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

/// Runs a write in a savepoint and tells whether the database refused it, so the test goes on.
/// The statements are the test's own, built from ids the database handed back.
async fn refused(sql: String) -> bool {
    db::transaction(async |tx| tx.query(sqlx::AssertSqlSafe(sql.clone())).statement().await.map(|_| ()))
        .await
        .is_err()
}

/// The tables production had in `public` when the test schema was generated.
const PRODUCTION_TABLES: [&str; 35] = [
    "ai_feature_configs",
    "ai_usage_logs",
    "app_releases",
    "attendances",
    "audit_logs",
    "blog_posts",
    "device_tokens",
    "employees",
    "erp_events",
    "finance_accounts",
    "finance_categories",
    "finance_obligations",
    "finance_transactions",
    "inventory_items",
    "inventory_stocks",
    "notifications",
    "office_locations",
    "payroll_items",
    "payroll_runs",
    "permissions",
    "portfolio_projects",
    "pos_sale_items",
    "pos_sales",
    "print_devices",
    "print_jobs",
    "print_maintenance_runs",
    "print_pricing_rules",
    "print_wa_outbox",
    "purchase_orders",
    "role_permissions",
    "roles",
    "stock_movements",
    "suppliers",
    "warehouses",
    "website_orders",
];

#[laravel::test]
async fn postgres_uses_the_existing_vps_connection_budget(_app: Application) {
    let config = laravel::config();
    let pool = &config.database.connections["postgres"];
    assert_eq!(pool.max_connections, 5);
    assert_eq!(pool.acquire_timeout, 10.seconds());
    assert_eq!(pool.idle_timeout, Some(30.seconds().into()));
}

#[laravel::test(app = support::with_database)]
async fn the_test_database_has_every_table_production_has(_app: Application) -> laravel::Result<()> {
    let tables = db::query!("SELECT table_name FROM information_schema.tables WHERE table_schema = 'public'")
        .select_as::<String>()
        .await?;

    let missing: Vec<&str> = PRODUCTION_TABLES
        .into_iter()
        .filter(|table| !tables.iter().any(|name| name == table))
        .collect();

    assert!(missing.is_empty(), "missing from the test database: {missing:?}");
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn a_repair_job_keeps_what_it_charged_and_refuses_what_cannot_be_charged(
    _app: Application,
) -> laravel::Result<()> {
    db::query!("INSERT INTO roles (code, name) VALUES ('owner', 'Owner')")
        .insert()
        .await?;
    let cashier = db::query!(
        "INSERT INTO employees (role_id, employee_code, full_name, email)
         SELECT id, 'EK-S01', 'Kasir', 'kasir@example.test' FROM roles WHERE code = 'owner'
         RETURNING id"
    )
    .insert_returning_as::<Uuid>()
    .await?
    .expect("employee");
    let service = db::query!(
        "INSERT INTO inventory_items (sku, name, unit, sell_price, item_type, base_minutes, difficulty_points)
         VALUES ('SVC-GANTI-KEYBOARD', 'Ganti Keyboard', 'jasa', 100000, 'service', 60, 2)
         RETURNING id"
    )
    .insert_returning_as::<Uuid>()
    .await?
    .expect("service");
    let group = db::query!(
        "INSERT INTO modifier_groups (code, name, selection, is_required)
         VALUES ('keyboard_mount', 'Tipe Pemasangan Keyboard', 'single', true)
         RETURNING id"
    )
    .insert_returning_as::<Uuid>()
    .await?
    .expect("group");
    db::query!(
        "INSERT INTO modifier_options (group_id, code, name, adjustment_type, is_default)
         VALUES ({group}, 'clip', 'Non-Tanam / Klip', 'fixed', true)"
    )
    .insert()
    .await?;
    let screwed = db::query!(
        "INSERT INTO modifier_options (group_id, code, name, adjustment_type, amount, extra_minutes, difficulty_points)
         VALUES ({group}, 'screwed', 'Tanam Baut', 'fixed', 100000, 60, 2)
         RETURNING id"
    )
    .insert_returning_as::<Uuid>()
    .await?
    .expect("option");
    db::query!("INSERT INTO service_modifier_groups (service_id, group_id) VALUES ({service}, {group})")
        .insert()
        .await?;

    let order = db::query!(
        "INSERT INTO work_orders (wo_number, customer_name, device_label, complaint, estimate_min, estimate_max, created_by)
         VALUES ('WO-20261215-0001', 'Budi', 'Asus X441', 'Keyboard tidak berfungsi', 100000, 375000, {cashier})
         RETURNING id"
    )
    .insert_returning_as::<Uuid>()
    .await?
    .expect("work order");
    let labor = db::query!(
        "INSERT INTO work_order_items
           (work_order_id, line_kind, inventory_item_id, item_name, base_price, unit_price, line_total, minutes, difficulty_points)
         VALUES ({order}, 'service_labor', {service}, 'Ganti Keyboard', 100000, 200000, 200000, 120, 4)
         RETURNING id"
    )
    .insert_returning_as::<Uuid>()
    .await?
    .expect("labor line");
    db::query!(
        "INSERT INTO work_order_item_modifiers
           (work_order_item_id, modifier_option_id, group_name, option_name, adjustment_type, amount, price_delta, extra_minutes, difficulty_points)
         VALUES ({labor}, {screwed}, 'Tipe Pemasangan Keyboard', 'Tanam Baut', 'fixed', 100000, 100000, 60, 2)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO work_order_items (work_order_id, line_kind, labor_item_id, item_name, qty, unit_price, line_total)
         VALUES ({order}, 'sparepart', {labor}, 'Keyboard Asus X441', 1, 185000, 185000)"
    )
    .insert()
    .await?;

    // The catalog moves on; the order keeps the name and the rupiah it was charged.
    db::query!("UPDATE modifier_options SET amount = 150000, name = 'Tanam Baut Baru' WHERE id = {screwed}")
        .update()
        .await?;
    db::query!("DELETE FROM modifier_options WHERE id = {screwed}")
        .delete()
        .await?;
    let kept = db::query!(
        "SELECT option_name || ':' || price_delta || ':' || (modifier_option_id IS NULL)
         FROM work_order_item_modifiers WHERE work_order_item_id = {labor}"
    )
    .scalar::<String>()
    .await?;
    assert_eq!(kept.as_deref(), Some("Tanam Baut:100000:true"));

    assert!(
        refused(format!(
            "INSERT INTO modifier_options (group_id, code, name, adjustment_type, amount, percent_bp)
             VALUES ('{group}', 'mixed', 'Persen bernominal', 'percent', 50000, 2000)"
        ))
        .await,
        "a percent option cannot also carry a rupiah amount"
    );
    assert!(
        refused(format!(
            "INSERT INTO modifier_options (group_id, code, name, adjustment_type, is_default)
             VALUES ('{group}', 'second_default', 'Bawaan kedua', 'fixed', true)"
        ))
        .await,
        "a group starts on one option at most"
    );
    assert!(
        refused(
            "INSERT INTO modifier_groups (code, name, selection, max_select) VALUES ('odd', 'Aneh', 'single', 2)"
                .into()
        )
        .await,
        "only a multi-choice group has a limit"
    );
    assert!(
        refused(format!(
            "INSERT INTO work_order_items (work_order_id, line_kind, item_name, qty, unit_price, line_total)
             VALUES ('{order}', 'service_labor', 'Salah hitung', 2, 50000, 50000)"
        ))
        .await,
        "a line total is the unit price times the quantity"
    );
    assert!(
        refused(format!(
            "INSERT INTO work_order_items (work_order_id, line_kind, item_name, unit_price, line_total, customer_supplied_part)
             VALUES ('{order}', 'sparepart', 'Part', 10000, 10000, true)"
        ))
        .await,
        "only a labor line says the customer brought the part"
    );
    assert!(
        refused(format!(
            "UPDATE work_orders SET status = 'invoiced' WHERE id = '{order}'"
        ))
        .await,
        "an invoiced order records when it was invoiced"
    );
    assert!(
        refused(format!(
            "UPDATE work_orders SET estimate_min = 500000, estimate_max = 100000 WHERE id = '{order}'"
        ))
        .await,
        "an estimate range runs low to high"
    );

    // A job that is finally free is closed without a sale; a charged one points at its sale.
    db::query!("UPDATE work_orders SET status = 'invoiced', invoiced_at = now() WHERE id = {order}")
        .update()
        .await?;
    Ok(())
}
