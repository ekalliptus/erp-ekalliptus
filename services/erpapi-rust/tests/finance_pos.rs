#[path = "support/qris_cases.rs"]
mod qris_cases;
#[path = "support/repair_cases.rs"]
mod repair_cases;
mod support;

use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

const CATALOG: &str = "/api/finance/pos/catalog";
const SALES: &str = "/api/finance/pos/sales";
const QRIS: &str = "/api/finance/pos/qris";

/// A static merchant QRIS with made-up account numbers; its CRC was computed outside this crate.
const STATIC_QRIS: &str = "00020101021126630011ID.DANA.WWW011893600915000000000102150000000000000010303UMI51440014ID.CO.QRIS.WWW0215ID10200000000000303UMI5204899953033605802ID5918Ekalliptus Digital6010Kota Tegal61055211163046E93";

fn with_qris() -> Application {
    support::with_sessions_env(&[("POS_STATIC_QRIS", STATIC_QRIS)])
}

const ROLE_FINANCE: &str = "00000000-0000-4000-8000-00000000ea01";
const ROLE_INV: &str = "00000000-0000-4000-8000-00000000ea02";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000ea03";

const ACTOR: &str = "00000000-0000-4000-8000-00000000ea11";
const FIN_PEER: &str = "00000000-0000-4000-8000-00000000ea12";
const INV_PEER: &str = "00000000-0000-4000-8000-00000000ea13";
const NOP_USER: &str = "00000000-0000-4000-8000-00000000ea14";

const WH_DEFAULT: &str = "00000000-0000-4000-8000-00000000ea21";
const WH_BRANCH: &str = "00000000-0000-4000-8000-00000000ea22";
const ACC_ACTIVE: &str = "00000000-0000-4000-8000-00000000ea31";
const ACC_INACTIVE: &str = "00000000-0000-4000-8000-00000000ea32";
const ITEM_ACTIVE: &str = "00000000-0000-4000-8000-00000000ea41";
const ITEM_INACTIVE: &str = "00000000-0000-4000-8000-00000000ea42";
const MISSING_ID: &str = "00000000-0000-4000-8000-00000000eaff";

const ACC_BANK: &str = "00000000-0000-4000-8000-00000000ea33";
const ACC_QRIS: &str = "00000000-0000-4000-8000-00000000ea34";
const ACC_EWALLET: &str = "00000000-0000-4000-8000-00000000ea35";

async fn seed_pos() -> laravel::Result<(String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_FINANCE}::uuid, 'finance', 'Finance'),
         ({ROLE_INV}::uuid, 'warehouse', 'Warehouse'),
         ({ROLE_NOP}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for action in ["view", "create", "approve"] {
        db::query!("INSERT INTO permissions (module, action) VALUES ('finance', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {ROLE_FINANCE}::uuid, id FROM permissions WHERE module = 'finance' AND action = {action}"
        )
        .insert()
        .await?;
    }
    db::query!("INSERT INTO permissions (module, action) VALUES ('inventory', 'view') ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT {ROLE_INV}::uuid, id FROM permissions WHERE module = 'inventory' AND action = 'view'"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({ACTOR}::uuid, {ROLE_FINANCE}::uuid, 'pos-actor', 'EK-PS1', 'Kasir Satu', 'pos1@example.test'),
         ({FIN_PEER}::uuid, {ROLE_FINANCE}::uuid, 'pos-fin-peer', 'EK-PS2', 'Finance Peer', 'pos2@example.test'),
         ({INV_PEER}::uuid, {ROLE_INV}::uuid, 'pos-inv-peer', 'EK-PS3', 'Gudang Peer', 'pos3@example.test'),
         ({NOP_USER}::uuid, {ROLE_NOP}::uuid, 'pos-nop', 'EK-PS4', 'Staff Polos', 'pos4@example.test')"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO warehouses (id, name, address, is_default) VALUES
         ({WH_BRANCH}::uuid, 'Cabang A', 'Jl A', false),
         ({WH_DEFAULT}::uuid, 'Utama', 'Jl B', true)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance, is_active) VALUES
         ({ACC_ACTIVE}::uuid, 'Kasir Laci', 'cash', 100000, true),
         ({ACC_INACTIVE}::uuid, 'Kas Mati', 'cash', 999999, false)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO inventory_items (id, sku, name, unit, cost_price, sell_price, min_stock, is_active) VALUES
         ({ITEM_ACTIVE}::uuid, 'SKU-A1', 'Kertas F4 Rim', 'rim', 35000, 50000, 5, true),
         ({ITEM_INACTIVE}::uuid, 'SKU-Z9', 'Produk Lama', 'pcs', 1000, 2000, 1, false)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO inventory_stocks (item_id, warehouse_id, qty) VALUES
         ({ITEM_ACTIVE}::uuid, {WH_DEFAULT}::uuid, 8),
         ({ITEM_ACTIVE}::uuid, {WH_BRANCH}::uuid, 4)"
    )
    .insert()
    .await?;

    Ok((
        support::session_token("pos-actor").await,
        support::session_token("pos-nop").await,
    ))
}

/// Accounts of the kinds that take cashless payments; each starts at 100000.
async fn seed_cashless_accounts() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance, is_active) VALUES
         ({ACC_BANK}::uuid, 'BCA Toko', 'bank', 100000, true),
         ({ACC_QRIS}::uuid, 'QRIS Merchant', 'qris', 100000, true),
         ({ACC_EWALLET}::uuid, 'GoPay Toko', 'ewallet', 100000, true)"
    )
    .insert()
    .await?;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn pos_catalog_returns_default_warehouse_active_accounts_and_product_stocks(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_pos().await?;

    app.get(CATALOG).await.assert_unauthorized();
    app.get(CATALOG).token(&nop_token).await.assert_forbidden();

    let res = app.get(CATALOG).token(&token).await;
    res.assert_ok();
    let json = res.json();
    assert_eq!(json["default_warehouse_id"], WH_DEFAULT);
    assert_eq!(json["warehouses"][0]["id"], WH_DEFAULT);
    assert_eq!(json["warehouses"][1]["id"], WH_BRANCH);
    assert_eq!(json["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(json["accounts"][0]["id"], ACC_ACTIVE);
    assert_eq!(json["accounts"][0]["balance"], "100000");

    let products = json["products"].as_array().expect("products");
    assert_eq!(products.len(), 1);
    assert_eq!(products[0]["id"], ITEM_ACTIVE);
    assert_eq!(products[0]["cost_price"], "35000");
    assert_eq!(products[0]["sell_price"], "50000");
    assert_eq!(products[0]["total_stock"], 12);
    assert_eq!(products[0]["stocks_by_warehouse"][WH_DEFAULT], 8);
    assert_eq!(products[0]["stocks_by_warehouse"][WH_BRANCH], 4);
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn create_pos_sale_deducts_stock_calculates_discount_tax_and_alerts_low_stock(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?); // 2026-12-04 WIB
    let (token, nop_token) = seed_pos().await?;
    seed_cashless_accounts().await?;

    app.post(SALES)
        .json(json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "items": [] }))
        .await
        .assert_unauthorized();
    app.post(SALES)
        .token(&nop_token)
        .json(json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "items": [{ "item_name": "Jasa", "qty": 1, "unit_price": 1000 }] }))
        .await
        .assert_forbidden();

    // Schema validation
    for (mut body, field) in [
        (
            json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "items": [] }),
            "items",
        ),
        (
            json!({ "account_id": ACC_ACTIVE, "payment_method": "bitcoin", "items": [{ "item_name": "A", "qty": 1, "unit_price": 1000 }] }),
            "payment_method",
        ),
        (
            json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "tax_percent": 101, "items": [{ "item_name": "A", "qty": 1, "unit_price": 1000 }] }),
            "tax_percent",
        ),
    ] {
        let res = app.post(SALES).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    // Business guards + rollback
    app.post(SALES)
        .token(&token)
        .json(json!({ "account_id": ACC_INACTIVE, "payment_method": "cash", "items": [{ "item_name": "Jasa", "qty": 1, "unit_price": 1000 }] }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Akun kas Kas Mati sedang nonaktif." }));
    app.post(SALES)
        .token(&token)
        .json(json!({ "account_id": ACC_ACTIVE, "warehouse_id": MISSING_ID, "payment_method": "cash", "items": [{ "item_name": "Jasa", "qty": 1, "unit_price": 1000 }] }))
        .await
        .assert_not_found();
    app.post(SALES)
        .token(&token)
        .json(json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "items": [{ "inventory_item_id": ITEM_INACTIVE, "item_name": "X", "qty": 1, "unit_price": 2000 }] }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Produk Produk Lama sedang dinonaktifkan." }));
    app.post(SALES)
        .token(&token)
        .json(json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "items": [{ "inventory_item_id": ITEM_ACTIVE, "item_name": "Kertas", "qty": 5, "unit_price": 50000 }, { "inventory_item_id": ITEM_ACTIVE, "item_name": "Kertas", "qty": 4, "unit_price": 50000 }] }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Stok Kertas F4 Rim di Utama tidak mencukupi (tersisa 8, diminta 9)." }));
    app.post(SALES)
        .token(&token)
        .json(json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "discount_type": "percent", "discount_value": 101, "items": [{ "item_name": "Jasa", "qty": 1, "unit_price": 10000 }] }))
        .await
        .assert_bad_request();
    app.post(SALES)
        .token(&token)
        .json(json!({ "account_id": ACC_ACTIVE, "payment_method": "cash", "paid_amount": 5000, "items": [{ "item_name": "Jasa", "qty": 1, "unit_price": 10000 }] }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Nominal bayar kurang dari total tagihan POS." }));

    app.assert_database_count("pos_sales", 0).await;
    app.assert_database_count("finance_transactions", 0).await;

    // Valid sale into the bank, which can hold QRIS: 3+1=4 ITEM_ACTIVE @ 50_000 (200_000) + manual 100_000 = 300_000 subtotal; 10% disc (30_000) -> 270_000; 10% tax (27_000) -> 297_000 total; paid 300_000 -> change 3_000. Stock drops 8 -> 4 (<= min_stock 5).
    let created = app
        .post(SALES)
        .token(&token)
        .json(json!({
            "account_id": ACC_BANK,
            "customer_name": "  Pak Adi ",
            "payment_method": "qris",
            "discount_type": "percent",
            "discount_value": 10,
            "tax_percent": 10,
            "paid_amount": 300000,
            "note": "Lunas QRIS",
            "items": [
                { "inventory_item_id": ITEM_ACTIVE, "item_name": "Kertas F4 Rim", "qty": 3, "unit_price": 50000 },
                { "inventory_item_id": ITEM_ACTIVE, "item_name": "Kertas F4 Rim", "qty": 1, "unit_price": 50000 },
                { "item_name": "Jasa Jilid", "unit": "paket", "qty": 2, "unit_price": 50000 }
            ]
        }))
        .await;
    created.assert_created();
    let out = created.json();
    let sale_num = out["sale"]["sale_number"].as_str().expect("sale_number");
    assert!(sale_num.starts_with("POS-261204-"), "{sale_num}");
    assert_eq!(out["sale"]["subtotal"], "300000");
    assert_eq!(out["sale"]["discount_amount"], "30000");
    assert_eq!(out["sale"]["tax_amount"], "27000");
    assert_eq!(out["sale"]["total_amount"], "297000");
    assert_eq!(out["sale"]["paid_amount"], "300000");
    assert_eq!(out["sale"]["change_amount"], "3000");
    assert_eq!(out["sale"]["warehouse_id"], WH_DEFAULT);
    assert_eq!(out["sale"]["items"].as_array().unwrap().len(), 3);
    assert!(out["txid"].is_string());
    assert_eq!(
        out["low_stock_alerts"],
        json!([{ "name": "Kertas F4 Rim", "sku": "SKU-A1", "qty": 4 }])
    );

    let sale_id = out["sale"]["id"].as_str().unwrap().to_owned();
    let tx_id = out["sale"]["finance_transaction_id"].as_str().unwrap().to_owned();
    app.assert_database_has("finance_accounts", json!({ "id": ACC_BANK, "balance": 397000 }))
        .await;
    app.assert_database_has(
        "finance_transactions",
        json!({ "id": tx_id, "reference_type": "pos_sale", "reference_id": sale_id, "amount": 297000 }),
    )
    .await;
    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": ITEM_ACTIVE, "warehouse_id": WH_DEFAULT, "qty": 4 }),
    )
    .await;
    app.assert_database_has(
        "stock_movements",
        json!({ "item_id": ITEM_ACTIVE, "warehouse_id": WH_DEFAULT, "movement_type": "out", "qty_delta": -4 }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "finance", "action": "pos_sale_created", "entity_id": sale_id }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:finance", "event_type": "pos_sale_created" }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:inventory", "event_type": "stock_movement_recorded" }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "pos-fin-peer", "event_type": "pos_sale_created" }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "pos-inv-peer", "event_type": "low_stock_alert" }),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn pos_sale_refuses_an_account_that_cannot_hold_its_payment_method(app: Application) -> laravel::Result<()> {
    let (token, _nop_token) = seed_pos().await?;
    seed_cashless_accounts().await?;

    // A client that books a sale into an account of the wrong kind is told which kinds fit.
    for (account, method, named, kinds) in [
        (ACC_ACTIVE, "qris", "QRIS", "QRIS atau bank"),
        (ACC_ACTIVE, "transfer", "transfer", "bank"),
        (ACC_ACTIVE, "ewallet", "e-wallet", "e-wallet atau bank"),
        (ACC_BANK, "cash", "tunai", "kas"),
        (ACC_QRIS, "cash", "tunai", "kas"),
        (ACC_QRIS, "transfer", "transfer", "bank"),
        (ACC_EWALLET, "transfer", "transfer", "bank"),
    ] {
        app.post(SALES)
            .token(&token)
            .json(json!({ "account_id": account, "payment_method": method, "items": [{ "item_name": "Jasa", "qty": 1, "unit_price": 1000 }] }))
            .await
            .assert_bad_request()
            .assert_exact_json(json!({ "error": format!("Metode bayar {named} hanya dapat dicatat ke akun {kinds}.") }));
    }

    app.assert_database_count("pos_sales", 0).await;
    app.assert_database_count("finance_transactions", 0).await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_BANK, "balance": 100000 }))
        .await;

    // Each method books into an account of a kind that can hold it.
    for (account, method) in [
        (ACC_ACTIVE, "cash"),
        (ACC_QRIS, "qris"),
        (ACC_BANK, "qris"),
        (ACC_BANK, "transfer"),
        (ACC_EWALLET, "ewallet"),
        (ACC_BANK, "ewallet"),
    ] {
        app.post(SALES)
            .token(&token)
            .json(json!({ "account_id": account, "payment_method": method, "items": [{ "item_name": "Jasa", "qty": 1, "unit_price": 1000 }] }))
            .await
            .assert_created();
    }

    app.assert_database_count("pos_sales", 6).await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_ACTIVE, "balance": 101000 }))
        .await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_BANK, "balance": 103000 }))
        .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn list_pos_sales_filters_and_computes_jakarta_report_and_top_products(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?); // 2026-12-04 01:00 WIB
    let (token, nop_token) = seed_pos().await?;

    app.get(SALES).await.assert_unauthorized();
    app.get(SALES).token(&nop_token).await.assert_forbidden();

    let s1 = "00000000-0000-4000-8000-00000000eb01";
    let s2 = "00000000-0000-4000-8000-00000000eb02";
    let s3 = "00000000-0000-4000-8000-00000000eb03";
    let ts_today = "2026-12-03T17:30:00Z".parse::<Timestamp>()?; // 2026-12-04 00:30 WIB
    let ts_yest = "2026-12-03T16:30:00Z".parse::<Timestamp>()?; // 2026-12-03 23:30 WIB

    db::query!(
        "INSERT INTO pos_sales (id, sale_number, warehouse_id, account_id, cashier_id, payment_method, subtotal, discount_type, discount_value, discount_amount, tax_percent, tax_amount, total_amount, paid_amount, change_amount, status, created_at) VALUES
         ({s1}::uuid, 'POS-261204-0001', {WH_DEFAULT}::uuid, {ACC_ACTIVE}::uuid, {ACTOR}::uuid, 'cash', 100000, 'amount', 10000, 10000, 0, 0, 90000, 100000, 10000, 'completed', {ts_today}),
         ({s2}::uuid, 'POS-261203-0002', {WH_DEFAULT}::uuid, {ACC_ACTIVE}::uuid, {ACTOR}::uuid, 'qris', 50000, 'none', 0, 0, 10, 5000, 55000, 55000, 0, 'completed', {ts_yest}),
         ({s3}::uuid, 'POS-261204-0003', {WH_DEFAULT}::uuid, {ACC_ACTIVE}::uuid, {ACTOR}::uuid, 'cash', 20000, 'none', 0, 0, 0, 0, 20000, 20000, 0, 'void', {ts_today})"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO pos_sale_items (sale_id, sku, item_name, unit, qty, unit_price, line_total) VALUES
         ({s1}::uuid, 'SKU-A', 'Banner', 'pcs', 2, 50000, 100000),
         ({s2}::uuid, 'SKU-B', 'Kartu Nama', 'box', 1, 50000, 50000),
         ({s3}::uuid, 'SKU-C', 'Void Item', 'pcs', 1, 20000, 20000)"
    )
    .insert()
    .await?;

    let res = app.get(SALES).token(&token).await;
    res.assert_ok();
    let json = res.json();
    assert_eq!(json["sales"].as_array().unwrap().len(), 3);
    assert_eq!(json["sales"][0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(json["report"]["today_revenue"], "90000");
    assert_eq!(json["report"]["today_count"], 1);
    assert_eq!(json["report"]["today_avg_ticket"], "90000");
    assert_eq!(json["report"]["period_revenue"], "145000");
    assert_eq!(json["report"]["period_count"], 2);
    assert_eq!(json["report"]["period_discount_total"], "10000");
    assert_eq!(json["report"]["period_tax_total"], "5000");
    assert_eq!(json["report"]["void_count"], 1);
    assert_eq!(
        json["report"]["by_payment_method"],
        json!({
            "cash": { "count": 1, "total": "90000" },
            "qris": { "count": 1, "total": "55000" },
            "transfer": { "count": 0, "total": "0" },
            "ewallet": { "count": 0, "total": "0" }
        })
    );
    assert_eq!(json["report"]["top_products"][0]["item_name"], "Banner");

    let filtered = app
        .get(format!("{SALES}?status=completed&payment_method=qris&limit=5"))
        .token(&token)
        .await;
    filtered.assert_ok();
    assert_eq!(filtered.json()["sales"].as_array().unwrap().len(), 1);
    assert_eq!(filtered.json()["sales"][0]["id"], s2);
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn void_pos_sale_refunds_account_voids_tx_and_restores_stock(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_pos().await?;

    let created = app
        .post(SALES)
        .token(&token)
        .json(json!({
            "account_id": ACC_ACTIVE,
            "payment_method": "cash",
            "items": [{ "inventory_item_id": ITEM_ACTIVE, "item_name": "Kertas F4 Rim", "qty": 3, "unit_price": 50000 }]
        }))
        .await;
    created.assert_created();
    let sale_id = created.json()["sale"]["id"].as_str().unwrap().to_owned();
    let tx_id = created.json()["sale"]["finance_transaction_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Balance is now 250000, stock in WH_DEFAULT is 5.
    app.post(format!("{SALES}/{sale_id}/void")).await.assert_unauthorized();
    app.post(format!("{SALES}/{sale_id}/void"))
        .token(&nop_token)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.post(format!("{SALES}/bad-id/void"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request();
    app.post(format!("{SALES}/{MISSING_ID}/void"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_not_found();

    // Insufficient balance check
    db::query!("UPDATE finance_accounts SET balance = 50000 WHERE id = {ACC_ACTIVE}::uuid")
        .update()
        .await?;
    app.post(format!("{SALES}/{sale_id}/void"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Saldo akun Kasir Laci tidak mencukupi untuk refund/void POS ini." }));
    app.assert_database_has("pos_sales", json!({ "id": sale_id, "status": "completed" }))
        .await;

    db::query!("UPDATE finance_accounts SET balance = 250000 WHERE id = {ACC_ACTIVE}::uuid")
        .update()
        .await?;
    let voided = app.post(format!("{SALES}/{sale_id}/void")).token(&token).await;
    voided.assert_ok().assert_json(json!({
        "sale": {
            "id": sale_id,
            "status": "void",
            "void_reason": "Dibatalkan / Retur Kasir",
            "receipt_pdf_object_key": null
        }
    }));

    app.assert_database_has("finance_accounts", json!({ "id": ACC_ACTIVE, "balance": 100000 }))
        .await;
    app.assert_database_has("finance_transactions", json!({ "id": tx_id, "status": "void" }))
        .await;
    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": ITEM_ACTIVE, "warehouse_id": WH_DEFAULT, "qty": 8 }),
    )
    .await;
    app.assert_database_has(
        "stock_movements",
        json!({ "item_id": ITEM_ACTIVE, "warehouse_id": WH_DEFAULT, "movement_type": "in", "qty_delta": 3 }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "finance", "action": "pos_sale_voided", "entity_id": sale_id }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:finance", "event_type": "pos_sale_voided" }),
    )
    .await;

    app.post(format!("{SALES}/{sale_id}/void"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Transaksi POS ini sudah dibatalkan (void)." }));
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn pos_receipt_pdf_uploads_updates_sale_and_returns_signed_url(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_pos().await?;
    seed_cashless_accounts().await?;

    let created = app
        .post(SALES)
        .token(&token)
        .json(json!({
            "account_id": ACC_BANK,
            "customer_name": "Pelanggan Struk",
            "payment_method": "transfer",
            "items": [{ "item_name": "Banner 2x1", "unit": "pcs", "qty": 1, "unit_price": 75000 }]
        }))
        .await;
    created.assert_created();
    let sale_id = created.json()["sale"]["id"].as_str().unwrap().to_owned();

    app.get(format!("{SALES}/{sale_id}/receipt-pdf"))
        .await
        .assert_unauthorized();
    app.get(format!("{SALES}/{sale_id}/receipt-pdf"))
        .token(&nop_token)
        .await
        .assert_forbidden();
    app.get(format!("{SALES}/bad-id/receipt-pdf"))
        .token(&token)
        .await
        .assert_bad_request();
    app.get(format!("{SALES}/{MISSING_ID}/receipt-pdf"))
        .token(&token)
        .await
        .assert_not_found();

    let http = client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/sign/assets/receipt/*",
            |request: &client::Request| {
                let path = request
                    .url()
                    .split("/storage/v1")
                    .nth(1)
                    .expect("storage path")
                    .to_owned();
                client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token=rcpt1") }))
            },
        )
        .with(
            "supabase.internal.test/storage/v1/object/assets/receipt/*",
            json!({ "Key": "assets/receipt/ok.pdf" }),
        );

    let key = format!("receipt/pos-{sale_id}-completed.pdf");
    let res = app.get(format!("{SALES}/{sale_id}/receipt-pdf")).token(&token).await;
    res.assert_ok().assert_exact_json(json!({
        "object_key": key,
        "download_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/{key}?token=rcpt1")
    }));

    app.assert_database_has("pos_sales", json!({ "id": sale_id, "receipt_pdf_object_key": key }))
        .await;

    http.assert_sent(|request| {
        request.url().contains(&format!("/storage/v1/object/assets/{key}"))
            && request.has_header("x-upsert", "true")
            && request.has_header("content-type", "application/pdf")
            && request.has_header("apikey", "service-role-secret")
            && request.body().starts_with(b"%PDF-1.4")
            && request.body().windows(5).any(|w| w == b"%%EOF")
            && request.body().windows(21).any(|w| w == b"STRUK PENJUALAN KASIR")
    });
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn pos_enforces_catalog_sell_price_and_blocks_double_void_via_finance_transactions(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?);
    let (token, _nop_token) = seed_pos().await?;

    // Separate kasir role WITHOUT `finance:approve`: unit_price tampering is overridden to catalog sell_price (50000).
    let role_kasir = "00000000-0000-4000-8000-00000000ea09";
    let emp_kasir = "00000000-0000-4000-8000-00000000ea19";
    db::query!("INSERT INTO roles (id, code, name) VALUES ({role_kasir}::uuid, 'kasir_basic', 'Kasir')")
        .insert()
        .await?;
    for action in ["view", "create"] {
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {role_kasir}::uuid, id FROM permissions WHERE module = 'finance' AND action = {action}"
        )
        .insert()
        .await?;
    }
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
         VALUES ({emp_kasir}::uuid, {role_kasir}::uuid, 'pos-kasir', 'EK-PS9', 'Kasir Biasa', 'kasir@example.test')"
    )
    .insert()
    .await?;
    let kasir_token = support::session_token("pos-kasir").await;

    let created = app
        .post(SALES)
        .token(&kasir_token)
        .json(json!({
            "account_id": ACC_ACTIVE,
            "payment_method": "cash",
            "items": [{ "inventory_item_id": ITEM_ACTIVE, "item_name": "Kertas F4 Rim", "qty": 1, "unit_price": 1 }]
        }))
        .await;
    created.assert_created();
    let sale = created.json()["sale"].clone();
    let sale_id = sale["id"].as_str().expect("sale_id").to_owned();
    let fin_tx_id = sale["finance_transaction_id"].as_str().expect("fin_tx_id").to_owned();
    assert_eq!(sale["total_amount"], "50000");

    // Voiding linked pos_sale transaction directly via finance/transactions/{id}/void must be rejected 400.
    app.post(format!("/api/finance/transactions/{fin_tx_id}/void"))
        .token(&token)
        .await
        .assert_bad_request();

    // POS void succeeds once and second void fails cleanly without double deduction.
    app.post(format!("{SALES}/{sale_id}/void"))
        .token(&token)
        .json(json!({ "reason": "Tes void tunggal" }))
        .await
        .assert_ok();
    app.post(format!("{SALES}/{sale_id}/void"))
        .token(&token)
        .json(json!({ "reason": "Tes void ganda" }))
        .await
        .assert_bad_request();

    app.assert_database_has("finance_accounts", json!({ "id": ACC_ACTIVE, "balance": 100000 }))
        .await;
    Ok(())
}

const CATALOG_ITEMS: &str = "/api/finance/pos/catalog/items";
const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000ea0a";
const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000ea1a";

async fn seed_owner() -> laravel::Result<String> {
    db::query!("INSERT INTO roles (id, code, name) VALUES ({ROLE_OWNER}::uuid, 'owner', 'Owner')")
        .insert()
        .await?;
    for action in ["view", "create", "approve"] {
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {ROLE_OWNER}::uuid, id FROM permissions WHERE module = 'finance' AND action = {action}"
        )
        .insert()
        .await?;
    }
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
         VALUES ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'pos-owner', 'EK-OWN', 'Owner Toko', 'owner@example.test')"
    )
    .insert()
    .await?;
    Ok(support::session_token("pos-owner").await)
}

#[laravel::test(app = support::with_sessions)]
async fn owner_pos_catalog_service_crud_custom_addon_and_non_owner_guard(app: Application) -> laravel::Result<()> {
    let (finance_token, nop_token) = seed_pos().await?;
    let owner_token = seed_owner().await?;

    // Kasir role without finance:approve, for verifying floor enforcement on allow_custom_price services.
    let role_kasir = "00000000-0000-4000-8000-00000000ea0b";
    let emp_kasir = "00000000-0000-4000-8000-00000000ea1b";
    db::query!("INSERT INTO roles (id, code, name) VALUES ({role_kasir}::uuid, 'cashier_floor', 'Kasir Floor')")
        .insert()
        .await?;
    for action in ["view", "create"] {
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {role_kasir}::uuid, id FROM permissions WHERE module = 'finance' AND action = {action}"
        )
        .insert()
        .await?;
    }
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
         VALUES ({emp_kasir}::uuid, {role_kasir}::uuid, 'pos-floor', 'EK-FLR', 'Kasir Floor', 'floor@example.test')"
    )
    .insert()
    .await?;
    let kasir_token = support::session_token("pos-floor").await;

    // 1. Unauthenticated, non-finance, and finance (non-owner) are rejected from POS catalog CRUD.
    app.post(CATALOG_ITEMS)
        .json(json!({ "name": "Jasa Service HP", "item_type": "service", "sell_price": 75000 }))
        .await
        .assert_unauthorized();
    app.post(CATALOG_ITEMS)
        .token(&nop_token)
        .json(json!({ "name": "Jasa Service HP", "item_type": "service", "sell_price": 75000 }))
        .await
        .assert_forbidden();
    app.post(CATALOG_ITEMS)
        .token(&finance_token)
        .json(json!({ "name": "Jasa Service HP", "item_type": "service", "sell_price": 75000 }))
        .await
        .assert_forbidden();
    app.patch(format!("{CATALOG_ITEMS}/{ITEM_ACTIVE}"))
        .token(&finance_token)
        .json(json!({ "sell_price": 60000 }))
        .await
        .assert_forbidden();
    app.delete(format!("{CATALOG_ITEMS}/{ITEM_ACTIVE}"))
        .token(&finance_token)
        .await
        .assert_forbidden();

    // 2. Owner creates a service with fixed base price 75000, omitting sku (auto SVC-...) and unit (defaults to "jasa").
    let created = app
        .post(CATALOG_ITEMS)
        .token(&owner_token)
        .json(json!({
            "name": "Jasa Service HP",
            "item_type": "service",
            "sell_price": 75000
        }))
        .await;
    created.assert_created();
    let created_json = created.json();
    let service_id = created_json["item"]["id"].as_str().expect("service id").to_owned();
    let generated_sku = created_json["item"]["sku"].as_str().expect("sku");
    assert!(
        generated_sku.starts_with("SVC-"),
        "expected SVC- sku, got {generated_sku}"
    );
    assert_eq!(created_json["item"]["item_type"], "service");
    assert_eq!(created_json["item"]["unit"], "jasa");
    assert_eq!(created_json["item"]["sell_price"], "75000");
    assert_eq!(created_json["item"]["allow_custom_price"], true);

    // 3. Owner updates fixed base price from 75000 to 80000.
    let patched = app
        .patch(format!("{CATALOG_ITEMS}/{service_id}"))
        .token(&owner_token)
        .json(json!({ "sell_price": 80000 }))
        .await;
    patched.assert_ok();
    assert_eq!(patched.json()["item"]["sell_price"], "80000");

    // 4. GET catalog reflects item_type and allow_custom_price.
    let catalog = app.get(CATALOG).token(&kasir_token).await;
    catalog.assert_ok();
    let svc_in_catalog = catalog.json()["products"]
        .as_array()
        .expect("products")
        .iter()
        .find(|p| p["id"] == service_id)
        .expect("service listed in catalog")
        .clone();
    assert_eq!(svc_in_catalog["item_type"], "service");
    assert_eq!(svc_in_catalog["allow_custom_price"], true);
    assert_eq!(svc_in_catalog["sell_price"], "80000");

    // 5. Kasir without finance:approve CANNOT go below fixed patokan (50000 < 80000).
    let below_floor = app
        .post(SALES)
        .token(&kasir_token)
        .json(json!({
            "account_id": ACC_ACTIVE,
            "payment_method": "cash",
            "items": [{
                "inventory_item_id": service_id,
                "item_name": "Jasa Service HP",
                "qty": 1,
                "unit_price": 50000
            }]
        }))
        .await;
    below_floor.assert_bad_request();
    let err_msg = below_floor.json()["error"].as_str().unwrap_or_default().to_owned();
    assert!(
        err_msg.contains("tidak boleh di bawah harga patokan"),
        "unexpected floor error: {err_msg}"
    );

    // 6. Kasir without finance:approve CAN sell service with patokan + custom battery add-on (80000 + 150000 = 230000).
    // Even without warehouse_id and with zero stock, checkout succeeds and records zero stock movements.
    let sale_res = app
        .post(SALES)
        .token(&kasir_token)
        .json(json!({
            "account_id": ACC_ACTIVE,
            "payment_method": "cash",
            "paid_amount": 250000,
            "items": [{
                "inventory_item_id": service_id,
                "item_name": "Jasa Service HP (+ Baterai ori)",
                "unit": "jasa",
                "qty": 1,
                "unit_price": 230000
            }]
        }))
        .await;
    sale_res.assert_created();
    let sale = sale_res.json()["sale"].clone();
    let sale_id = sale["id"].as_str().unwrap().to_owned();
    assert_eq!(sale["total_amount"], "230000");
    assert_eq!(sale["change_amount"], "20000");
    assert_eq!(sale["items"][0]["item_name"], "Jasa Service HP (+ Baterai ori)");
    assert_eq!(sale["items"][0]["unit_price"], "230000");
    app.assert_database_count("stock_movements", 0).await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_ACTIVE, "balance": 330000 }))
        .await;

    // 7. Voiding a service sale refunds balance and does NOT create stock restoration movements.
    app.post(format!("{SALES}/{sale_id}/void"))
        .token(&finance_token)
        .json(json!({ "reason": "Batal service" }))
        .await
        .assert_ok();
    app.assert_database_has("finance_accounts", json!({ "id": ACC_ACTIVE, "balance": 100000 }))
        .await;
    app.assert_database_count("stock_movements", 0).await;

    // 8. Owner creates a physical product with initial_stock=5, updates stock_qty=8, and unreferenced vs referenced delete.
    let prod_res = app
        .post(CATALOG_ITEMS)
        .token(&owner_token)
        .json(json!({
            "name": "Kabel Data Type-C",
            "item_type": "product",
            "sell_price": 45000,
            "cost_price": 20000,
            "min_stock": 2,
            "initial_stock": 5
        }))
        .await;
    prod_res.assert_created();
    let prod_id = prod_res.json()["item"]["id"].as_str().unwrap().to_owned();
    assert_eq!(prod_res.json()["item"]["item_type"], "product");
    assert_eq!(prod_res.json()["item"]["allow_custom_price"], false);
    assert_eq!(prod_res.json()["total_stock"], 5);
    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": prod_id, "warehouse_id": WH_DEFAULT, "qty": 5 }),
    )
    .await;

    app.patch(format!("{CATALOG_ITEMS}/{prod_id}"))
        .token(&owner_token)
        .json(json!({ "stock_qty": 8, "warehouse_id": WH_DEFAULT }))
        .await
        .assert_ok();
    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": prod_id, "warehouse_id": WH_DEFAULT, "qty": 8 }),
    )
    .await;

    // Unreferenced second service hard-deletes cleanly.
    let unref_svc = app
        .post(CATALOG_ITEMS)
        .token(&owner_token)
        .json(json!({ "name": "Jasa Bersih Debu", "item_type": "service", "sell_price": 25000 }))
        .await;
    unref_svc.assert_created();
    let unref_id = unref_svc.json()["item"]["id"].as_str().unwrap().to_owned();
    let del_hard = app
        .delete(format!("{CATALOG_ITEMS}/{unref_id}"))
        .token(&owner_token)
        .await;
    del_hard.assert_ok();
    assert_eq!(del_hard.json()["deleted"], true);
    assert_eq!(del_hard.json()["mode"], "hard");
    app.assert_database_missing("inventory_items", json!({ "id": unref_id }))
        .await;

    // Referenced service (was sold above) soft-archives cleanly and disappears from active catalog.
    let del_arch = app
        .delete(format!("{CATALOG_ITEMS}/{service_id}"))
        .token(&owner_token)
        .await;
    del_arch.assert_ok();
    assert_eq!(del_arch.json()["deleted"], true);
    assert_eq!(del_arch.json()["mode"], "archived");
    app.assert_database_has("inventory_items", json!({ "id": service_id, "is_active": false }))
        .await;
    let catalog_after = app.get(CATALOG).token(&kasir_token).await;
    catalog_after.assert_ok();
    assert!(
        !catalog_after.json()["products"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == service_id),
        "archived service should not remain in active POS catalog"
    );

    Ok(())
}

/// Splits a TLV string the way a wallet app reads it.
fn qris_tags(payload: &str) -> Vec<(String, String)> {
    let mut tags = Vec::new();
    let mut rest = payload;
    while !rest.is_empty() {
        let len: usize = rest[2..4].parse().unwrap();
        tags.push((rest[..2].to_owned(), rest[4..4 + len].to_owned()));
        rest = &rest[4 + len..];
    }
    tags
}

#[laravel::test(app = with_qris)]
async fn pos_qris_turns_the_shop_qris_into_one_for_the_exact_total(app: Application) -> laravel::Result<()> {
    let (token, nop) = seed_pos().await?;

    let res = app.get(format!("{QRIS}?amount=199000")).token(&token).await;
    res.assert_ok();
    let body = res.json();
    assert_eq!(body["amount"], 199000);
    assert_eq!(body["merchant_name"], "Ekalliptus Digital");
    assert_eq!(body["merchant_city"], "Kota Tegal");
    let qris = body["qris"].as_str().unwrap();
    let tags = qris_tags(qris);
    let value = |tag: &str| tags.iter().find(|(t, _)| t == tag).map(|(_, v)| v.as_str());
    assert_eq!(value("01"), Some("12"), "a dynamic QRIS");
    assert_eq!(value("54"), Some("199000"), "the wallet app fills in this amount");
    // The merchant account is the shop's, untouched.
    assert_eq!(
        value("26"),
        qris_tags(STATIC_QRIS)
            .iter()
            .find(|(t, _)| t == "26")
            .map(|(_, v)| v.as_str())
    );
    assert_eq!(
        &qris[qris.len() - 4..],
        app::actions::qris::crc16(&qris[..qris.len() - 4])
    );

    // Only someone who can take a payment asks for one.
    app.get(format!("{QRIS}?amount=199000"))
        .token(&nop)
        .await
        .assert_forbidden();
    app.get(format!("{QRIS}?amount=199000")).await.assert_unauthorized();

    for bad in ["0", "-5", "abc", "1.5", "", "10000000001"] {
        app.get(format!("{QRIS}?amount={bad}"))
            .token(&token)
            .await
            .assert_bad_request();
    }
    app.get(QRIS).token(&token).await.assert_bad_request();
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn pos_qris_says_so_when_the_shop_qris_is_not_set(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    let res = app.get(format!("{QRIS}?amount=50000")).token(&token).await;
    res.assert_status(503);
    assert_eq!(res.json()["error"], "QRIS toko belum diatur. Hubungi Owner.");
    Ok(())
}
