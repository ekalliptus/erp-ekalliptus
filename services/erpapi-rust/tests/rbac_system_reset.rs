mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

const ROLE_OWNER: &str = "00000000-0000-4000-8000-000000009101";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-000000009102";
const RBAC_DELETE: &str = "00000000-0000-4000-8000-000000009201";
const PREVIEW: &str = "/api/rbac/system/reset-preview";
const RESET: &str = "/api/rbac/system/reset-data";

/// Signs in a fresh employee so tests never share the in-memory reset limit.
async fn seed(caller_role: &str) -> laravel::Result<(String, &'static str)> {
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let caller: &'static str =
        Box::leak(format!("00000000-0000-4000-8000-{:012x}", 0x9001 + usize::from(n)).into_boxed_str());
    db::query!("INSERT INTO roles (id, code, name) VALUES ({ROLE_OWNER}::uuid, 'owner', 'Owner'), ({ROLE_STAFF}::uuid, 'staff', 'Staff') ON CONFLICT (code) DO NOTHING")
        .insert()
        .await?;
    let role_id = if caller_role == "owner" { ROLE_OWNER } else { ROLE_STAFF };
    db::query!("INSERT INTO permissions (id, module, action) VALUES ({RBAC_DELETE}::uuid, 'rbac', 'delete') ON CONFLICT DO NOTHING").insert().await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({role_id}::uuid, {RBAC_DELETE}::uuid) ON CONFLICT DO NOTHING").insert().await?;
    db::query!("INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES ({caller}::uuid, {role_id}::uuid, {caller}, 'EK-R01', 'Pemanggil', 'caller@example.test')")
        .insert()
        .await?;
    Ok((support::session_token(caller).await, caller))
}

/// Fills the operational tables the reset wipes, plus the master data it must leave alone.
async fn fill(caller: &str) -> laravel::Result<()> {
    let account = "00000000-0000-4000-8000-000000009301";
    let category = "00000000-0000-4000-8000-000000009302";
    db::query!("INSERT INTO finance_accounts (id, name, type, balance) VALUES ({account}::uuid, 'Kas', 'cash', 75000), ('00000000-0000-4000-8000-000000009303'::uuid, 'Bank', 'bank', 0)").insert().await?;
    db::query!("INSERT INTO finance_categories (id, name, kind) VALUES ({category}::uuid, 'Jasa', 'income')")
        .insert()
        .await?;
    db::query!("INSERT INTO finance_transactions (account_id, category_id, type, amount, description, created_by) VALUES ({account}::uuid, {category}::uuid, 'income', 25000, 'Cetak', {caller}::uuid)").insert().await?;
    db::query!("INSERT INTO finance_obligations (kind, counterparty_name, amount, created_by) VALUES ('payable', 'Toko', 5000, {caller}::uuid)").insert().await?;
    db::query!("INSERT INTO warehouses (name) VALUES ('Gudang')")
        .insert()
        .await?;
    db::query!("INSERT INTO inventory_items (sku, name) VALUES ('SKU-1', 'Kertas')")
        .insert()
        .await?;
    db::query!("INSERT INTO inventory_stocks (item_id, warehouse_id, qty) SELECT i.id, w.id, 3 FROM inventory_items i CROSS JOIN warehouses w LIMIT 1").insert().await?;
    db::query!("INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, created_by) SELECT i.id, w.id, 'in', 3, {caller}::uuid FROM inventory_items i CROSS JOIN warehouses w LIMIT 1").insert().await?;
    db::query!("INSERT INTO suppliers (name) VALUES ('Pemasok')")
        .insert()
        .await?;
    db::query!("INSERT INTO purchase_orders (po_number, supplier_id, warehouse_id, total_amount, created_by) SELECT 'PO-1', s.id, w.id, 100, {caller}::uuid FROM suppliers s CROSS JOIN warehouses w LIMIT 1").insert().await?;
    db::query!("INSERT INTO office_locations (name, latitude, longitude) VALUES ('Kantor', 0, 0)")
        .insert()
        .await?;
    db::query!("INSERT INTO attendances (employee_id, attendance_date) VALUES ({caller}::uuid, '2026-12-01'), ({caller}::uuid, '2026-12-02')").insert().await?;
    db::query!("INSERT INTO payroll_runs (period_start, period_end, created_by) VALUES ('2026-11-01', '2026-11-30', {caller}::uuid)").insert().await?;
    db::query!("INSERT INTO print_devices (device_name, agent_token_hash) VALUES ('Bridge', 'hash-reset')")
        .insert()
        .await?;
    db::query!("INSERT INTO print_pricing_rules (paper_size, color_mode, price_per_page) VALUES ('a4', 'color', 1500)")
        .insert()
        .await?;
    db::query!("INSERT INTO print_jobs (job_code, device_id, file_name, file_mime, file_size_bytes, file_object_key, created_by) SELECT 'PRT-R1', d.id, 'a.pdf', 'application/pdf', 10, 'print-jobs/a.pdf', {caller}::uuid FROM print_devices d LIMIT 1").insert().await?;
    db::query!("INSERT INTO print_wa_outbox (wa_chat_id, kind, message_text) VALUES ('c', 'received', 'm')")
        .insert()
        .await?;
    db::query!("INSERT INTO notifications (recipient_auth_user_id, module, event_type, title, body) VALUES ({caller}, 'printer', 'x', 't', 'b')").insert().await?;
    let empty = json!({});
    db::query!("INSERT INTO erp_events (channel, event_type, payload) VALUES ('erp:printer', 'x', {empty})")
        .insert()
        .await?;
    db::query!("INSERT INTO audit_logs (actor_id, platform, module, action) VALUES ({caller}::uuid, 'web', 'finance', 'before-reset')").insert().await?;
    let changelog = json!([]);
    db::query!("INSERT INTO portfolio_projects (slug, title, tagline, summary, category, offer_type, availability_status, price_type) VALUES ('p1', 'Proyek', 't', 's', 'website', 'ready_to_buy', 'available', 'negotiable')").insert().await?;
    db::query!("INSERT INTO app_releases (platform, version, build_number, title, changelog) VALUES ('android', '1.0.0', 1, 'Rilis', {changelog})").insert().await?;
    db::query!("INSERT INTO ai_feature_configs (feature_key) VALUES ('consult')")
        .insert()
        .await?;
    Ok(())
}

const WIPED: [&str; 19] = [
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

async fn counts() -> laravel::Result<Vec<(String, i32)>> {
    Ok(db::query!(
        "SELECT 'print_wa_outbox' AS t, count(*)::int AS c FROM print_wa_outbox
        UNION ALL SELECT 'print_jobs', count(*)::int FROM print_jobs
        UNION ALL SELECT 'payroll_runs', count(*)::int FROM payroll_runs
        UNION ALL SELECT 'finance_transactions', count(*)::int FROM finance_transactions
        UNION ALL SELECT 'finance_obligations', count(*)::int FROM finance_obligations
        UNION ALL SELECT 'stock_movements', count(*)::int FROM stock_movements
        UNION ALL SELECT 'purchase_orders', count(*)::int FROM purchase_orders
        UNION ALL SELECT 'inventory_stocks', count(*)::int FROM inventory_stocks
        UNION ALL SELECT 'inventory_items', count(*)::int FROM inventory_items
        UNION ALL SELECT 'suppliers', count(*)::int FROM suppliers
        UNION ALL SELECT 'attendances', count(*)::int FROM attendances
        UNION ALL SELECT 'notifications', count(*)::int FROM notifications
        UNION ALL SELECT 'erp_events', count(*)::int FROM erp_events
        UNION ALL SELECT 'audit_logs', count(*)::int FROM audit_logs
        UNION ALL SELECT 'finance_accounts', count(*)::int FROM finance_accounts
        UNION ALL SELECT 'employees', count(*)::int FROM employees
        UNION ALL SELECT 'print_devices', count(*)::int FROM print_devices
        UNION ALL SELECT 'print_pricing_rules', count(*)::int FROM print_pricing_rules
        ORDER BY 1"
    )
    .select()
    .await?
    .iter()
    .map(|row| (row.try_get("t").unwrap(), row.try_get("c").unwrap()))
    .collect())
}

#[laravel::test(app = support::with_sessions)]
async fn reset_routes_are_for_owners_only(app: Application) -> laravel::Result<()> {
    app.get(PREVIEW).await.assert_unauthorized();
    app.post(RESET)
        .json(json!({ "confirm_phrase": "RESET SEMUA DATA" }))
        .await
        .assert_unauthorized();
    let (staff, _caller) = seed("staff").await?;
    app.get(PREVIEW)
        .token(&staff)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya role Owner yang dapat mengakses reset data sistem." }));
    app.post(RESET)
        .token(&staff)
        .json(json!({ "confirm_phrase": "RESET SEMUA DATA" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya role Owner yang dapat mereset data sistem." }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn preview_counts_what_would_go_and_what_stays(app: Application) -> laravel::Result<()> {
    let (token, caller) = seed("owner").await?;
    fill(caller).await?;
    app.get(PREVIEW).token(&token).await.assert_ok().assert_json(json!({
        "counts": {
            "print_wa_outbox": 1, "print_jobs": 1, "pos_sale_items": 0, "pos_sales": 0, "payroll_items": 0, "payroll_runs": 1,
            "finance_transactions": 1, "finance_obligations": 1, "stock_movements": 1, "purchase_orders": 1,
            "inventory_stocks": 1, "inventory_items": 1, "suppliers": 1, "attendances": 2, "ai_usage_logs": 0,
            "notifications": 1, "erp_events": 1, "audit_logs": 1
        },
        "total_rows": 15,
        "accounts_to_zero": 1,
        "preserved_summary": { "portfolio_projects": 1, "app_releases": 1, "employees": 1, "ai_feature_configs": 1, "print_devices": 1 }
    }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn reset_needs_the_exact_phrase_and_is_rate_limited(app: Application) -> laravel::Result<()> {
    let (token, caller) = seed("owner").await?;
    fill(caller).await?;

    // The limit is three requests a minute, valid or not, and is checked before the phrase.
    let limit_error = json!({ "error": "Terlalu banyak permintaan reset. Coba lagi dalam 1 menit." });
    for phrase in [json!("RESET SEMUA DATA"), json!("RESET SEMUA DATAX"), json!(5)] {
        let response = app
            .post(RESET)
            .token(&token)
            .json(json!({ "confirm_phrase": phrase }))
            .await;
        if phrase == json!("RESET SEMUA DATA") {
            response.assert_ok();
        } else {
            response.assert_bad_request();
            assert!(
                response.json()["error"]["fieldErrors"]["confirm_phrase"][0].is_string(),
                "{}",
                response.text()
            );
        }
    }
    for body in [json!({ "confirm_phrase": "salah" }), json!({}), json!(null)] {
        app.post(RESET)
            .token(&token)
            .json(body)
            .await
            .assert_status(429)
            .assert_exact_json(limit_error.clone());
    }
    app.travel(61.seconds());
    app.post(RESET)
        .token(&token)
        .json(json!({ "confirm_phrase": "RESET SEMUA DATA" }))
        .await
        .assert_ok();
    app.travel(61.seconds());
    app.post(RESET)
        .token(&token)
        .json(json!({ "confirm_phrase": "RESET SEMUA DATA" }))
        .await
        .assert_ok();
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn reset_wipes_operational_tables_zeroes_balances_and_keeps_masters(app: Application) -> laravel::Result<()> {
    let (token, caller) = seed("owner").await?;
    fill(caller).await?;
    let http = laravel::http::client::fake().with("*", client_object_gone());

    let response = app
        .post(RESET)
        .token(&token)
        .json(json!({ "confirm_phrase": "RESET SEMUA DATA" }))
        .await;
    response.assert_ok();
    let body = response.json();
    assert_eq!(body["ok"], true);
    assert_eq!(body["accounts_zeroed"], 1);
    assert_eq!(body["storage_objects_deleted"], 1);
    let deleted = &body["deleted_counts"];
    assert_eq!(deleted["attendances"], 2);
    assert_eq!(deleted["finance_transactions"], 1);
    assert_eq!(deleted["audit_logs"], 1);
    assert_eq!(deleted["pos_sales"], 0);
    let total: i64 = deleted
        .as_object()
        .expect("object")
        .values()
        .map(|value| value.as_i64().expect("number"))
        .sum();
    assert_eq!(total, 15);
    assert_eq!(body["total_deleted"], total);
    let after = counts().await?;
    for (table, count) in &after {
        // The reset itself records one audit entry and one event per realtime channel.
        let expected = match table.as_str() {
            "audit_logs" => 1,
            "erp_events" => 4,
            "finance_accounts" => 2,
            t if WIPED.contains(&t) => 0,
            _ => 1,
        };
        assert_eq!(*count, expected, "{table}");
    }
    let balances: Vec<String> = db::query!("SELECT balance::text AS b FROM finance_accounts ORDER BY name")
        .select_as::<String>()
        .await?;
    assert_eq!(balances, vec!["0", "0"]);
    app.assert_database_has("finance_categories", json!({ "name": "Jasa" }))
        .await;
    app.assert_database_has("warehouses", json!({ "name": "Gudang" })).await;
    app.assert_database_has("office_locations", json!({ "name": "Kantor" }))
        .await;
    app.assert_database_has(
        "print_devices",
        json!({ "device_name": "Bridge", "agent_token_hash": "hash-reset" }),
    )
    .await;
    app.assert_database_has("print_pricing_rules", json!({ "price_per_page": 1500 }))
        .await;
    app.assert_database_has("portfolio_projects", json!({ "slug": "p1" }))
        .await;
    app.assert_database_has("app_releases", json!({ "version": "1.0.0" }))
        .await;
    app.assert_database_has("ai_feature_configs", json!({ "feature_key": "consult" }))
        .await;
    app.assert_database_count("audit_logs", 1).await;
    app.assert_database_has("audit_logs", json!({ "actor_id": caller, "platform": "web", "module": "rbac", "action": "reset_all_operational_data", "entity_id": "system" })).await;
    app.assert_database_count("erp_events", 4).await;
    for channel in ["erp:finance", "erp:inventory", "erp:attendance", "erp:printer"] {
        app.assert_database_has("erp_events", json!({ "channel": channel, "event_type": "system_data_reset", "payload": { "actor_id": caller, "total_deleted": 15, "accounts_zeroed": 1 } })).await;
    }
    let requests = http.recorded();
    let deleted: Vec<&laravel::http::client::Request> = requests
        .iter()
        .filter(|(request, _)| request.method() == laravel::http::Method::DELETE)
        .map(|(request, _)| request)
        .collect();
    assert_eq!(
        deleted.len(),
        1,
        "only the print file is deleted; receipts, selfies and the like are absent from this dataset"
    );
    assert!(deleted[0].url().ends_with("/storage/v1/object/assets"));
    assert_eq!(deleted[0].data()["prefixes"], json!(["print-jobs/a.pdf"]));
    Ok(())
}

fn client_object_gone() -> laravel::http::client::FakeResponse {
    laravel::http::client::response().status(404)
}
