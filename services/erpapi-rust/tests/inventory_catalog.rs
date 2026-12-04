mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};

const WAREHOUSES: &str = "/api/inventory/warehouses";
const ITEMS: &str = "/api/inventory/items";
const STOCKS: &str = "/api/inventory/stocks";

const ROLE_INV: &str = "00000000-0000-4000-8000-000000007101";
const ROLE_NOP: &str = "00000000-0000-4000-8000-000000007102";
const ACTOR: &str = "00000000-0000-4000-8000-000000007111";
const NOP_USER: &str = "00000000-0000-4000-8000-000000007112";
const MISSING_ID: &str = "00000000-0000-4000-8000-0000000071ff";

async fn seed_catalog() -> laravel::Result<(String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_INV}::uuid, 'warehouse', 'Warehouse'),
         ({ROLE_NOP}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for action in ["view", "create", "update"] {
        db::query!("INSERT INTO permissions (module, action) VALUES ('inventory', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {ROLE_INV}::uuid, id FROM permissions WHERE module = 'inventory' AND action = {action}"
        )
        .insert()
        .await?;
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({ACTOR}::uuid, {ROLE_INV}::uuid, 'inv-cat-actor', 'EK-IC1', 'Gudang Satu', 'ic1@example.test'),
         ({NOP_USER}::uuid, {ROLE_NOP}::uuid, 'inv-cat-nop', 'EK-IC2', 'Staff Polos', 'ic2@example.test')"
    )
    .insert()
    .await?;

    Ok((
        support::session_token("inv-cat-actor").await,
        support::session_token("inv-cat-nop").await,
    ))
}

#[laravel::test(app = support::with_sessions)]
async fn warehouses_require_permissions_validate_create_list_and_audit(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_catalog().await?;

    app.get(WAREHOUSES).await.assert_unauthorized();
    app.get(WAREHOUSES)
        .token(&nop_token)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "inventory:view",
            "role": "staff"
        }));
    app.post(WAREHOUSES)
        .token(&nop_token)
        .json(json!({ "name": "Gudang A" }))
        .await
        .assert_forbidden();

    let non_obj = app.post(WAREHOUSES).token(&token).json(json!([])).await;
    non_obj.assert_bad_request();
    assert!(non_obj.json()["error"]["formErrors"][0].is_string());

    for (mut body, field) in [
        (json!({ "name": "A" }), "name"),
        (json!({ "name": "Gudang", "address": "x".repeat(251) }), "address"),
        (json!({ "name": "Gudang", "is_default": "yes" }), "is_default"),
    ] {
        let res = app.post(WAREHOUSES).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let w1 = app
        .post(WAREHOUSES)
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({ "name": "Gudang Utama", "address": "Jl Merdeka 1", "is_default": true }))
        .await;
    w1.assert_created().assert_json(json!({
        "warehouse": { "name": "Gudang Utama", "address": "Jl Merdeka 1", "is_default": true }
    }));
    let w1_id = w1.json()["warehouse"]["id"].as_str().unwrap().to_owned();

    app.post(WAREHOUSES)
        .token(&token)
        .json(json!({ "name": "Gudang Cabang" }))
        .await
        .assert_created()
        .assert_json(json!({
            "warehouse": { "name": "Gudang Cabang", "address": null, "is_default": false }
        }));

    app.post(WAREHOUSES)
        .token(&token)
        .json(json!({ "name": "Gudang Utama" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Nama gudang sudah digunakan." }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "flutter",
            "module": "inventory",
            "action": "create_warehouse",
            "entity_id": w1_id
        }),
    )
    .await;
    app.assert_database_count("audit_logs", 2).await;

    let listed = app.get(WAREHOUSES).token(&token).await;
    listed.assert_ok();
    let list_json = listed.json();
    let rows = list_json["warehouses"].as_array().expect("warehouses");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "Gudang Cabang");
    assert_eq!(rows[1]["name"], "Gudang Utama");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn items_create_validates_lists_newest_first_and_rejects_duplicate_sku_or_barcode(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_catalog().await?;

    app.get(ITEMS).await.assert_unauthorized();
    app.get(ITEMS).token(&nop_token).await.assert_forbidden();
    app.post(ITEMS)
        .token(&nop_token)
        .json(json!({ "sku": "SK-1", "name": "Item 1", "cost_price": 100, "sell_price": 200 }))
        .await
        .assert_forbidden();

    for (mut body, field) in [
        (
            json!({ "sku": "S", "name": "Item", "cost_price": 100, "sell_price": 200 }),
            "sku",
        ),
        (
            json!({ "sku": "SK-1", "name": "I", "cost_price": 100, "sell_price": 200 }),
            "name",
        ),
        (
            json!({ "sku": "SK-1", "name": "Item", "cost_price": -1, "sell_price": 200 }),
            "cost_price",
        ),
        (
            json!({ "sku": "SK-1", "name": "Item", "cost_price": 100, "sell_price": -1 }),
            "sell_price",
        ),
        (
            json!({ "sku": "SK-1", "name": "Item", "cost_price": 100, "sell_price": 200, "min_stock": -1 }),
            "min_stock",
        ),
    ] {
        let res = app.post(ITEMS).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let i1 = app
        .post(ITEMS)
        .token(&token)
        .json(json!({
            "sku": "SKU-001",
            "barcode": "BAR-001",
            "name": "Kertas A4",
            "cost_price": "9007199254740993",
            "sell_price": 50000
        }))
        .await;
    i1.assert_created().assert_json(json!({
        "item": {
            "sku": "SKU-001",
            "barcode": "BAR-001",
            "name": "Kertas A4",
            "unit": "pcs",
            "cost_price": "9007199254740993",
            "sell_price": "50000",
            "min_stock": 0,
            "is_active": true
        }
    }));
    let i1_id = i1.json()["item"]["id"].as_str().unwrap().to_owned();

    app.travel(5.seconds());
    app.post(ITEMS)
        .token(&token)
        .json(json!({
            "sku": "SKU-002",
            "name": "Tinta Hitam",
            "unit": "botol",
            "cost_price": 45000,
            "sell_price": 65000,
            "min_stock": 3
        }))
        .await
        .assert_created();

    app.post(ITEMS)
        .token(&token)
        .json(json!({ "sku": "SKU-001", "name": "Duplikat SKU", "cost_price": 100, "sell_price": 200 }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "SKU sudah digunakan." }));

    app.post(ITEMS)
        .token(&token)
        .json(json!({ "sku": "SKU-003", "barcode": "BAR-001", "name": "Duplikat Barcode", "cost_price": 100, "sell_price": 200 }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Barcode sudah digunakan." }));

    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "inventory", "action": "create_item", "entity_id": i1_id }),
    )
    .await;
    app.assert_database_count("audit_logs", 2).await;

    let listed = app.get(ITEMS).token(&token).await;
    listed.assert_ok();
    let list_json = listed.json();
    let items = list_json["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["sku"], "SKU-002");
    assert_eq!(items[1]["sku"], "SKU-001");
    assert_eq!(items[1]["cost_price"], "9007199254740993");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn items_patch_updates_partial_fields_clears_nullable_columns_and_audits(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_catalog().await?;

    let item1 = "00000000-0000-4000-8000-000000007201";
    let item2 = "00000000-0000-4000-8000-000000007202";
    db::query!(
        "INSERT INTO inventory_items (id, sku, barcode, name, unit, cost_price, sell_price, min_stock, image_object_key) VALUES
         ({item1}::uuid, 'SKU-P1', 'BAR-P1', 'Produk Satu', 'pcs', 10000, 15000, 2, 'product/p1.png'),
         ({item2}::uuid, 'SKU-P2', 'BAR-P2', 'Produk Dua', 'pcs', 20000, 30000, 5, null)"
    )
    .insert()
    .await?;

    app.patch(format!("{ITEMS}/{item1}"))
        .json(json!({ "name": "Baru" }))
        .await
        .assert_unauthorized();
    app.patch(format!("{ITEMS}/{item1}"))
        .token(&nop_token)
        .json(json!({ "name": "Baru" }))
        .await
        .assert_forbidden();
    app.patch(format!("{ITEMS}/bad-uuid"))
        .token(&token)
        .json(json!({ "name": "Baru" }))
        .await
        .assert_bad_request();
    app.patch(format!("{ITEMS}/{MISSING_ID}"))
        .token(&token)
        .json(json!({ "name": "Baru" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Item not found." }));

    for (mut body, field) in [
        (json!({ "name": "A" }), "name"),
        (json!({ "is_active": "ya" }), "is_active"),
        (json!({ "min_stock": -3 }), "min_stock"),
    ] {
        let res = app
            .patch(format!("{ITEMS}/{item1}"))
            .token(&token)
            .json(body.take())
            .await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let updated = app
        .patch(format!("{ITEMS}/{item1}"))
        .token(&token)
        .json(json!({
            "name": "Produk Satu Baru",
            "sell_price": 18000,
            "min_stock": 4,
            "is_active": false
        }))
        .await;
    updated.assert_ok().assert_json(json!({
        "item": {
            "id": item1,
            "barcode": "BAR-P1",
            "name": "Produk Satu Baru",
            "sell_price": "18000",
            "min_stock": 4,
            "image_object_key": "product/p1.png",
            "is_active": false
        }
    }));

    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "inventory", "action": "update_item", "entity_id": item1 }),
    )
    .await;

    // Clear nullable columns
    app.patch(format!("{ITEMS}/{item1}"))
        .token(&token)
        .json(json!({ "barcode": Value::Null, "image_object_key": Value::Null }))
        .await
        .assert_ok()
        .assert_json(json!({
            "item": { "id": item1, "barcode": null, "image_object_key": null, "name": "Produk Satu Baru" }
        }));

    app.patch(format!("{ITEMS}/{item1}"))
        .token(&token)
        .json(json!({ "barcode": "BAR-P2" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Barcode sudah digunakan." }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn stocks_lists_joined_item_warehouse_quantities_and_low_stock_flag(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_catalog().await?;

    app.get(STOCKS).await.assert_unauthorized();
    app.get(STOCKS).token(&nop_token).await.assert_forbidden();

    let w1 = "00000000-0000-4000-8000-000000007301";
    let w2 = "00000000-0000-4000-8000-000000007302";
    let i1 = "00000000-0000-4000-8000-000000007311";
    let i2 = "00000000-0000-4000-8000-000000007312";
    db::query!("INSERT INTO warehouses (id, name) VALUES ({w1}::uuid, 'Gudang A'), ({w2}::uuid, 'Gudang B')")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO inventory_items (id, sku, name, cost_price, sell_price, min_stock) VALUES
         ({i1}::uuid, 'SKU-A', 'Alpha', 1000, 2000, 5),
         ({i2}::uuid, 'SKU-Z', 'Zeta', 3000, 5000, 5)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO inventory_stocks (item_id, warehouse_id, qty) VALUES
         ({i1}::uuid, {w1}::uuid, 5),
         ({i1}::uuid, {w2}::uuid, 10),
         ({i2}::uuid, {w1}::uuid, 2)"
    )
    .insert()
    .await?;

    let res = app.get(STOCKS).token(&token).await;
    res.assert_ok();
    let json = res.json();
    let stocks = json["stocks"].as_array().expect("stocks");
    assert_eq!(stocks.len(), 3);
    assert_eq!(stocks[0]["name"], "Alpha");
    assert_eq!(stocks[0]["cost_price"], "1000");
    assert_eq!(stocks[0]["sell_price"], "2000");
    assert_eq!(stocks[2]["name"], "Zeta");
    assert_eq!(stocks[2]["qty"], 2);
    assert_eq!(stocks[2]["is_low_stock"], true);

    let alpha_low: Vec<&Value> = stocks.iter().filter(|r| r["item_id"] == i1).collect();
    assert_eq!(alpha_low.len(), 2);
    assert!(alpha_low.iter().any(|r| r["qty"] == 5 && r["is_low_stock"] == true));
    assert!(alpha_low.iter().any(|r| r["qty"] == 10 && r["is_low_stock"] == false));
    Ok(())
}
