mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

/// The tables production had in `public` when the test schema was generated.
const PRODUCTION_TABLES: [&str; 34] = [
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
