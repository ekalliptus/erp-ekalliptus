mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};

const MOVEMENTS: &str = "/api/inventory/movements";
const SUPPLIERS: &str = "/api/inventory/suppliers";
const POS_PATH: &str = "/api/inventory/purchase-orders";

const ROLE_INV: &str = "00000000-0000-4000-8000-000000007501";
const ROLE_NOP: &str = "00000000-0000-4000-8000-000000007502";
const ACTOR: &str = "00000000-0000-4000-8000-000000007511";
const PEER: &str = "00000000-0000-4000-8000-000000007512";
const NOP_USER: &str = "00000000-0000-4000-8000-000000007513";

const WH1: &str = "00000000-0000-4000-8000-000000007521";
const WH2: &str = "00000000-0000-4000-8000-000000007522";
const ITEM1: &str = "00000000-0000-4000-8000-000000007531";
const ITEM2: &str = "00000000-0000-4000-8000-000000007532";
const SUP1: &str = "00000000-0000-4000-8000-000000007541";
const MISSING_ID: &str = "00000000-0000-4000-8000-0000000075ff";

async fn seed_operations() -> laravel::Result<(String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_INV}::uuid, 'warehouse', 'Warehouse'),
         ({ROLE_NOP}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for action in ["view", "create", "approve"] {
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
         ({ACTOR}::uuid, {ROLE_INV}::uuid, 'inv-op-actor', 'EK-IO1', 'Op Actor', 'io1@example.test'),
         ({PEER}::uuid, {ROLE_INV}::uuid, 'inv-op-peer', 'EK-IO2', 'Op Peer', 'io2@example.test'),
         ({NOP_USER}::uuid, {ROLE_NOP}::uuid, 'inv-op-nop', 'EK-IO3', 'Staff Polos', 'io3@example.test')"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO warehouses (id, name) VALUES ({WH1}::uuid, 'Gudang Pusat'), ({WH2}::uuid, 'Gudang Cabang')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO inventory_items (id, sku, name, unit, cost_price, sell_price, min_stock) VALUES
         ({ITEM1}::uuid, 'SKU-IO1', 'Kertas A4', 'rim', 30000, 45000, 5),
         ({ITEM2}::uuid, 'SKU-IO2', 'Tinta Cyan', 'btl', 40000, 60000, 3)"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO suppliers (id, name) VALUES ({SUP1}::uuid, 'PT Kertas Indo')")
        .insert()
        .await?;

    Ok((
        support::session_token("inv-op-actor").await,
        support::session_token("inv-op-nop").await,
    ))
}

#[laravel::test(app = support::with_sessions)]
async fn movements_list_orders_newest_first_and_respects_limit(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_operations().await?;

    app.get(MOVEMENTS).await.assert_unauthorized();
    app.get(MOVEMENTS).token(&nop_token).await.assert_forbidden();

    let t1 = "2026-12-01T10:00:00Z".parse::<Timestamp>()?;
    let t2 = "2026-12-02T10:00:00Z".parse::<Timestamp>()?;
    let t3 = "2026-12-03T10:00:00Z".parse::<Timestamp>()?;
    db::query!(
        "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at) VALUES
         ({ITEM1}::uuid, {WH1}::uuid, 'in', 10, 30000, 'Awal', {ACTOR}::uuid, {t1}),
         ({ITEM1}::uuid, {WH1}::uuid, 'out', -2, 30000, 'Tengah', {ACTOR}::uuid, {t2}),
         ({ITEM2}::uuid, {WH2}::uuid, 'in', 5, 40000, 'Terbaru', {ACTOR}::uuid, {t3})"
    )
    .insert()
    .await?;

    let all = app.get(MOVEMENTS).token(&token).await;
    all.assert_ok();
    let all_json = all.json();
    let rows = all_json["movements"].as_array().expect("movements");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["note"], "Terbaru");
    assert_eq!(rows[0]["item_name"], "Tinta Cyan");
    assert_eq!(rows[0]["warehouse_name"], "Gudang Cabang");
    assert_eq!(rows[0]["unit_cost"], "40000");

    let limited = app.get(format!("{MOVEMENTS}?limit=2")).token(&token).await;
    limited.assert_ok();
    assert_eq!(limited.json()["movements"].as_array().unwrap().len(), 2);
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn movements_create_handles_in_out_adjustment_low_stock_and_insufficient_guard(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_operations().await?;

    app.post(MOVEMENTS)
        .json(json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "in", "qty": 5 }))
        .await
        .assert_unauthorized();
    app.post(MOVEMENTS)
        .token(&nop_token)
        .json(json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "in", "qty": 5 }))
        .await
        .assert_forbidden();

    let bad_type = app
        .post(MOVEMENTS)
        .token(&token)
        .json(json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "burn", "qty": 5 }))
        .await;
    bad_type.assert_bad_request();
    assert!(bad_type.json()["error"]["fieldErrors"]["movement_type"][0].is_string());

    for invalid_body in [
        json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "in", "qty": 0 }),
        json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "out", "qty": -1 }),
        json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "adjustment", "qty": 0 }),
    ] {
        app.post(MOVEMENTS)
            .token(&token)
            .json(invalid_body)
            .await
            .assert_bad_request()
            .assert_exact_json(json!({
                "error": {
                    "formErrors": ["Invalid movement quantity or target warehouse."],
                    "fieldErrors": {}
                }
            }));
    }

    app.post(MOVEMENTS)
        .token(&token)
        .json(json!({ "item_id": MISSING_ID, "warehouse_id": WH1, "movement_type": "in", "qty": 5 }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Inventory item not found." }));
    app.post(MOVEMENTS)
        .token(&token)
        .json(json!({ "item_id": ITEM1, "warehouse_id": MISSING_ID, "movement_type": "in", "qty": 5 }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Warehouse not found." }));

    // Stock in 10 (min_stock is 5)
    let m_in = app
        .post(MOVEMENTS)
        .token(&token)
        .json(json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "in", "qty": 10, "note": "Restok awal" }))
        .await;
    m_in.assert_created().assert_json(json!({
        "movement": { "movement_type": "in", "qty_delta": 10, "unit_cost": "30000" },
        "qty": 10,
        "low_stock_alert": false
    }));
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "inventory", "action": "stock_in" }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:inventory", "event_type": "stock_updated" }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "inv-op-peer", "event_type": "stock_updated" }),
    )
    .await;

    // Out exceeding stock -> 400 & untouched
    app.post(MOVEMENTS)
        .token(&token)
        .json(json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "out", "qty": 15 }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Insufficient stock in Gudang Pusat (10 + -15 < 0)." }));
    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": ITEM1, "warehouse_id": WH1, "qty": 10 }),
    )
    .await;

    // Out triggering low_stock_alert (10 - 6 = 4 <= 5)
    let m_out = app
        .post(MOVEMENTS)
        .token(&token)
        .json(json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "out", "qty": 6 }))
        .await;
    m_out.assert_created().assert_json(json!({
        "movement": { "movement_type": "out", "qty_delta": -6 },
        "qty": 4,
        "low_stock_alert": true
    }));
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:inventory", "event_type": "low_stock_alert" }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "inv-op-peer", "event_type": "low_stock_alert" }),
    )
    .await;

    // Negative adjustment (4 - 2 = 2)
    let m_adj = app
        .post(MOVEMENTS)
        .token(&token)
        .json(json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "adjustment", "qty": -2, "note": "Opname" }))
        .await;
    m_adj.assert_created().assert_json(json!({
        "movement": { "movement_type": "adjustment", "qty_delta": -2 },
        "qty": 2,
        "low_stock_alert": true
    }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn movements_transfer_updates_both_warehouses_creates_paired_rows_and_guards_stock(
    app: Application,
) -> laravel::Result<()> {
    let (token, _) = seed_operations().await?;

    db::query!(
        "INSERT INTO inventory_stocks (item_id, warehouse_id, qty) VALUES
         ({ITEM2}::uuid, {WH1}::uuid, 5),
         ({ITEM2}::uuid, {WH2}::uuid, 1)"
    )
    .insert()
    .await?;

    for bad_transfer in [
        json!({ "item_id": ITEM2, "warehouse_id": WH1, "movement_type": "transfer", "qty": 2 }),
        json!({ "item_id": ITEM2, "warehouse_id": WH1, "target_warehouse_id": WH1, "movement_type": "transfer", "qty": 2 }),
        json!({ "item_id": ITEM2, "warehouse_id": WH1, "target_warehouse_id": WH2, "movement_type": "transfer", "qty": 0 }),
    ] {
        app.post(MOVEMENTS)
            .token(&token)
            .json(bad_transfer)
            .await
            .assert_bad_request()
            .assert_exact_json(json!({
                "error": {
                    "formErrors": ["Invalid movement quantity or target warehouse."],
                    "fieldErrors": {}
                }
            }));
    }

    app.post(MOVEMENTS)
        .token(&token)
        .json(json!({
            "item_id": ITEM2,
            "warehouse_id": WH1,
            "target_warehouse_id": MISSING_ID,
            "movement_type": "transfer",
            "qty": 2
        }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Target warehouse not found." }));

    app.post(MOVEMENTS)
        .token(&token)
        .json(json!({
            "item_id": ITEM2,
            "warehouse_id": WH1,
            "target_warehouse_id": WH2,
            "movement_type": "transfer",
            "qty": 8
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Insufficient stock in Gudang Pusat (5 < 8)." }));

    // Transfer 3 from WH1 (5 -> 2 <= min_stock 3) to WH2 (1 -> 4)
    let trf = app
        .post(MOVEMENTS)
        .token(&token)
        .json(json!({
            "item_id": ITEM2,
            "warehouse_id": WH1,
            "target_warehouse_id": WH2,
            "movement_type": "transfer",
            "qty": 3
        }))
        .await;
    trf.assert_created().assert_json(json!({
        "movement": { "movement_type": "transfer", "warehouse_id": WH1, "qty_delta": -3, "note": "Transfer ke Gudang Cabang" },
        "paired": { "movement_type": "transfer", "warehouse_id": WH2, "qty_delta": 3, "note": "Transfer dari Gudang Pusat" },
        "qty": 2,
        "low_stock_alert": true
    }));

    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": ITEM2, "warehouse_id": WH1, "qty": 2 }),
    )
    .await;
    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": ITEM2, "warehouse_id": WH2, "qty": 4 }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "inventory", "action": "transfer_stock" }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:inventory", "event_type": "low_stock_alert" }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "inv-op-peer", "event_type": "stock_transferred" }),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn suppliers_validate_create_list_and_audit(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_operations().await?;

    app.get(SUPPLIERS).await.assert_unauthorized();
    app.get(SUPPLIERS).token(&nop_token).await.assert_forbidden();
    app.post(SUPPLIERS)
        .token(&nop_token)
        .json(json!({ "name": "Supplier Baru" }))
        .await
        .assert_forbidden();

    for (mut body, field) in [
        (json!({ "name": "A" }), "name"),
        (json!({ "name": "CV Tes", "email": "bukan-email" }), "email"),
        (json!({ "name": "CV Tes", "phone": "x".repeat(33) }), "phone"),
    ] {
        let res = app.post(SUPPLIERS).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let sup = app
        .post(SUPPLIERS)
        .token(&token)
        .json(json!({
            "name": "CV Alpha Supplier",
            "email": "Sales@Alpha.Test",
            "phone": "081234",
            "address": "Bandung"
        }))
        .await;
    sup.assert_created().assert_json(json!({
        "supplier": { "name": "CV Alpha Supplier", "email": "sales@alpha.test", "is_active": true }
    }));
    let sup_id = sup.json()["supplier"]["id"].as_str().unwrap().to_owned();

    app.post(SUPPLIERS)
        .token(&token)
        .json(json!({ "name": "UD Beta", "email": Value::Null }))
        .await
        .assert_created()
        .assert_json(json!({ "supplier": { "name": "UD Beta", "email": null } }));

    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "inventory", "action": "create_supplier", "entity_id": sup_id }),
    )
    .await;

    let listed = app.get(SUPPLIERS).token(&token).await;
    listed.assert_ok();
    let list_json = listed.json();
    let rows = list_json["suppliers"].as_array().expect("suppliers");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["name"], "CV Alpha Supplier");
    assert_eq!(rows[1]["name"], "PT Kertas Indo");
    assert_eq!(rows[2]["name"], "UD Beta");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn purchase_orders_create_list_and_receive_updating_stocks_and_guarding_status(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?);
    let (token, nop_token) = seed_operations().await?;

    app.get(POS_PATH).await.assert_unauthorized();
    app.get(POS_PATH).token(&nop_token).await.assert_forbidden();
    app.post(POS_PATH)
        .token(&nop_token)
        .json(json!({ "supplier_id": SUP1, "warehouse_id": WH1, "total_amount": 100000 }))
        .await
        .assert_forbidden();

    for (mut body, field) in [
        (
            json!({ "supplier_id": SUP1, "warehouse_id": WH1, "total_amount": 0 }),
            "total_amount",
        ),
        (
            json!({ "supplier_id": "bad", "warehouse_id": WH1, "total_amount": 1000 }),
            "supplier_id",
        ),
        (
            json!({ "po_number": "PO", "supplier_id": SUP1, "warehouse_id": WH1, "total_amount": 1000 }),
            "po_number",
        ),
    ] {
        let res = app.post(POS_PATH).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let po1 = app
        .post(POS_PATH)
        .token(&token)
        .json(json!({
            "supplier_id": SUP1,
            "warehouse_id": WH1,
            "total_amount": "9007199254740993",
            "note": "Order rutin"
        }))
        .await;
    po1.assert_created().assert_json(json!({
        "purchase_order": {
            "supplier_id": SUP1,
            "warehouse_id": WH1,
            "status": "ordered",
            "total_amount": "9007199254740993",
            "note": "Order rutin"
        }
    }));
    let po1_id = po1.json()["purchase_order"]["id"].as_str().unwrap().to_owned();
    let po1_num = po1.json()["purchase_order"]["po_number"].as_str().unwrap().to_owned();
    assert!(po1_num.starts_with("PO-2026120"), "{po1_num}");

    let po2 = app
        .post(POS_PATH)
        .token(&token)
        .json(json!({
            "po_number": "PO-CUSTOM-002",
            "supplier_id": SUP1,
            "warehouse_id": WH2,
            "total_amount": 250000
        }))
        .await;
    po2.assert_created();
    let po2_id = po2.json()["purchase_order"]["id"].as_str().unwrap().to_owned();

    app.post(POS_PATH)
        .token(&token)
        .json(json!({ "po_number": "PO-CUSTOM-002", "supplier_id": SUP1, "warehouse_id": WH2, "total_amount": 1000 }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Nomor PO sudah digunakan." }));

    let listed = app.get(POS_PATH).token(&token).await;
    listed.assert_ok();
    let list_json = listed.json();
    let pos = list_json["purchase_orders"].as_array().expect("purchase_orders");
    assert_eq!(pos.len(), 2);
    assert_eq!(pos[0]["supplier_name"], "PT Kertas Indo");

    // Receive guards
    app.post(format!("{POS_PATH}/{po1_id}/receive"))
        .token(&nop_token)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.post(format!("{POS_PATH}/bad-id/receive"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request();
    app.post(format!("{POS_PATH}/{MISSING_ID}/receive"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Purchase order not found." }));

    // Missing item inside items rolls back
    app.post(format!("{POS_PATH}/{po1_id}/receive"))
        .token(&token)
        .json(json!({ "items": [{ "item_id": MISSING_ID, "qty": 5 }] }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": format!("Item {MISSING_ID} not found.") }));
    app.assert_database_has("purchase_orders", json!({ "id": po1_id, "status": "ordered" }))
        .await;

    // Receive PO1 with 2 items
    let rec1 = app
        .post(format!("{POS_PATH}/{po1_id}/receive"))
        .token(&token)
        .json(json!({
            "items": [
                { "item_id": ITEM1, "qty": 12, "unit_cost": 28000 },
                { "item_id": ITEM2, "qty": 6 }
            ]
        }))
        .await;
    rec1.assert_ok().assert_json(json!({
        "purchase_order": { "id": po1_id, "status": "received" }
    }));

    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": ITEM1, "warehouse_id": WH1, "qty": 12 }),
    )
    .await;
    app.assert_database_has(
        "inventory_stocks",
        json!({ "item_id": ITEM2, "warehouse_id": WH1, "qty": 6 }),
    )
    .await;
    app.assert_database_has(
        "stock_movements",
        json!({ "item_id": ITEM1, "warehouse_id": WH1, "movement_type": "in", "qty_delta": 12, "unit_cost": 28000 }),
    )
    .await;
    app.assert_database_has(
        "stock_movements",
        json!({ "item_id": ITEM2, "warehouse_id": WH1, "movement_type": "in", "qty_delta": 6, "unit_cost": 40000 }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "inventory", "action": "receive_purchase_order", "entity_id": po1_id }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:inventory", "event_type": "po_received", "payload": { "po_id": po1_id, "po_number": po1_num, "items_count": 2 } }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "inv-op-peer", "event_type": "po_received", "entity_id": po1_id }),
    )
    .await;

    // Re-receive rejected
    app.post(format!("{POS_PATH}/{po1_id}/receive"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Purchase order is already received." }));

    // Empty body receive succeeds with 0 items
    app.post(format!("{POS_PATH}/{po2_id}/receive"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({
            "purchase_order": { "id": po2_id, "status": "received" }
        }));
    Ok(())
}
