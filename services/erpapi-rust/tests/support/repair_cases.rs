use super::*;
use laravel::db::sqlx;
use serde_json::Value;

const WO: &str = "/api/finance/pos/work-orders";
const GROUPS: &str = "/api/finance/pos/modifier-groups";

async fn import_catalog() -> laravel::Result<()> {
    let seed = include_str!("../../../../packages/db/seeds/laptop-service-catalog.json");
    let sql = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packages/db/seeds/import-laptop-services.sql"
    ))?;
    let sql = sql.replace("__CATALOG_JSON__", &format!("'{}'::jsonb", seed.replace('\'', "''")));
    db::default_connection()?
        .query(sqlx::AssertSqlSafe(sql))
        .unprepared()
        .await?;
    Ok(())
}

fn product<'a>(catalog: &'a Value, sku: &str) -> &'a Value {
    catalog["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|product| product["sku"] == sku)
        .unwrap()
}

/// An order for one service. Each group takes the option named in `picks`, or its default.
fn job(item: &Value, picks: &[&str]) -> Value {
    let mut ids = vec![];
    for group in item["modifier_groups"].as_array().unwrap() {
        let options = group["options"].as_array().unwrap();
        let chosen = options
            .iter()
            .find(|option| picks.contains(&option["code"].as_str().unwrap()));
        if let Some(option) = chosen.or_else(|| options.iter().find(|option| option["is_default"] == true)) {
            ids.push(option["id"].clone());
        }
    }
    json!({
        "customer_name": "Budi",
        "device_label": "Laptop 14",
        "complaint": "Perbaikan laptop",
        "status": "in_progress",
        "request_id": "00000000-0000-4000-8000-00000000baba",
        "lines": [{
            "service_id": item["id"],
            "option_ids": ids,
            "technician_note": "Periksa kabel",
        }],
    })
}

fn checkout(total: i64) -> Value {
    json!({
        "payment_method": "cash",
        "paid_amount": 500000,
        "account_id": ACC_ACTIVE,
        "expected_total": total,
    })
}

#[laravel::test(app = support::with_storage_sessions)]
async fn repair_checkout_prices_parts_once_and_freezes_the_receipt(app: Application) -> laravel::Result<()> {
    let (cashier, denied) = seed_pos().await?;
    let owner = seed_owner().await?;
    app.get(WO).await.assert_unauthorized();
    app.get(WO).token(&denied).await.assert_forbidden();
    app.get(GROUPS).token(&cashier).await.assert_forbidden();

    import_catalog().await?;
    import_catalog().await?;
    app.assert_database_count("modifier_groups", 24).await;
    app.assert_database_count("modifier_options", 63).await;
    app.assert_database_count("inventory_items", 20).await;
    let groups = app.get(GROUPS).token(&owner).await;
    groups.assert_ok();
    assert_eq!(groups.json()["groups"].as_array().unwrap().len(), 24);

    let catalog = app.get(CATALOG).token(&cashier).await;
    catalog.assert_ok();
    let data = catalog.json();
    assert_eq!(data["percent_basis"], "base");
    let kb = product(&data, "SVC-GANTI-KEYBOARD");

    let mut form = job(kb, &["screwed", "backlight", "macbook"]);
    form["lines"][0]["parts"] = json!([{ "inventory_item_id": ITEM_ACTIVE, "qty": 2 }]);

    // The page's total no longer matches the catalog: nothing is written.
    form["checkout"] = checkout(1);
    app.post(WO).token(&cashier).json(form.clone()).await.assert_conflict();

    let mut own_part = form.clone();
    own_part["lines"][0]["customer_supplied_part"] = json!(true);
    app.post(WO).token(&cashier).json(own_part).await.assert_bad_request();

    // A job with options cannot be sold by its base price on the plain sale route.
    app.post(SALES)
        .token(&cashier)
        .json(json!({
            "account_id": ACC_ACTIVE,
            "payment_method": "cash",
            "items": [{ "inventory_item_id": kb["id"], "item_name": "Keyboard", "unit_price": 1, "qty": 1 }],
        }))
        .await
        .assert_bad_request();
    app.assert_database_count("work_orders", 0).await;

    // Keyboard 100000 + screwed 100000 + backlight 50000 + MacBook 50% = 300000, plus two parts at 50000.
    form["checkout"] = checkout(400000);
    let res = app.post(WO).token(&cashier).json(form.clone()).await;
    res.assert_created();
    let result = res.json();
    let wo = &result["work_order"];
    assert_eq!(wo["status"], "invoiced");
    assert_eq!(wo["total_amount"], "400000");
    assert_eq!(wo["items"][0]["unit_price"], "300000");
    assert_eq!(wo["items"][1]["labor_item_id"], wo["items"][0]["id"]);
    assert_eq!(wo["total_minutes"], 185);
    assert_eq!(wo["difficulty_points"], 7);
    assert_eq!(result["sale"]["change_amount"], "100000");
    assert_eq!(result["sale"]["items"][0]["modifiers"][0]["price_delta"], "100000");

    // Sent again: the same order, not a second one and not a second charge.
    let retry = app.post(WO).token(&cashier).json(form.clone()).await;
    retry.assert_ok();
    assert_eq!(retry.json()["work_order"]["id"], wo["id"]);
    form["customer_name"] = json!("Lain");
    app.post(WO).token(&cashier).json(form).await.assert_conflict();
    app.assert_database_count("pos_sales", 1).await;
    app.assert_database_count("finance_transactions", 1).await;
    app.assert_database_has(
        "inventory_stocks",
        json!({ "warehouse_id": WH_DEFAULT, "item_id": ITEM_ACTIVE, "qty": 6 }),
    )
    .await;

    // A price change in the catalog reaches jobs to come, never the order already taken.
    let option = wo["items"][0]["modifiers"][0]["modifier_option_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let url = format!("/api/finance/pos/modifier-options/{option}");
    app.patch(&url)
        .token(&cashier)
        .json(json!({ "amount": 120000 }))
        .await
        .assert_forbidden();
    app.patch(&url)
        .token(&owner)
        .json(json!({ "amount": 120000 }))
        .await
        .assert_ok();
    import_catalog().await?;
    app.assert_database_has("modifier_options", json!({ "id": option, "amount": 120000 }))
        .await;

    let history = app.get(SALES).token(&cashier).await;
    history.assert_ok();
    let rows = history.json()["sales"][0]["items"].clone();
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .any(|row| row["modifiers"][0]["price_delta"] == "100000")
    );

    let id = wo["sale_id"].as_str().unwrap();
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
                client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token=wo1") }))
            },
        )
        .with(
            "supabase.internal.test/storage/v1/object/assets/receipt/*",
            json!({ "Key": "assets/receipt/wo.pdf" }),
        );
    let receipt = app.get(format!("{SALES}/{id}/receipt-pdf")).token(&cashier).await;
    receipt.assert_ok();
    http.assert_sent(|request| {
        request.body().windows(10).any(|w| w == b"Tanam Baut") && request.body().windows(10).any(|w| w == b"Jasa dasar")
    });

    // Voiding the sale gives the money and the parts back, and the job goes back to the board.
    app.post(format!("{SALES}/{id}/void"))
        .token(&cashier)
        .json(json!({}))
        .await
        .assert_ok();
    app.assert_database_has(
        "inventory_stocks",
        json!({ "warehouse_id": WH_DEFAULT, "item_id": ITEM_ACTIVE, "qty": 8 }),
    )
    .await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_ACTIVE, "balance": 100000 }))
        .await;
    let reopened = app
        .get(format!("{WO}/{}", wo["id"].as_str().unwrap()))
        .token(&cashier)
        .await;
    assert_eq!(reopened.json()["work_order"]["status"], "ready");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn a_job_waits_for_diagnosis_before_it_is_charged(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    import_catalog().await?;
    let catalog = app.get(CATALOG).token(&token).await.json();

    let mut form = job(product(&catalog, "SVC-MATI-TOTAL"), &[]);
    form["status"] = json!("pending_diagnosis");
    form["checkout"] = checkout(199000);
    app.post(WO).token(&token).json(form.clone()).await.assert_bad_request();

    // Nothing is charged until the job is known: the customer is told a range instead.
    form["checkout"] = Value::Null;
    let created = app.post(WO).token(&token).json(form.clone()).await;
    created.assert_created();
    let wo = created.json()["work_order"].clone();
    assert_eq!(wo["status"], "pending_diagnosis");
    assert_eq!(wo["estimate_min"], "199000");
    assert_eq!(wo["estimate_max"], "1048500");
    let path = format!("{WO}/{}", wo["id"].as_str().unwrap());
    app.get(format!("{WO}?status=open"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({ "work_orders": [{ "id": wo["id"] }] }));
    app.get(format!("{WO}?status=bogus"))
        .token(&token)
        .await
        .assert_bad_request();

    let status = format!("{path}/status");
    app.post(&status)
        .token(&token)
        .json(json!({ "status": "cancelled" }))
        .await
        .assert_bad_request();
    app.post(&status)
        .token(&token)
        .json(json!({ "status": "in_progress" }))
        .await
        .assert_ok();
    app.post(&status)
        .token(&token)
        .json(json!({ "status": "ready" }))
        .await
        .assert_ok();

    // The technician found a damaged trace: 199000 + 150000.
    let invoice = format!("{path}/invoice");
    let mut found_job = job(product(&catalog, "SVC-MATI-TOTAL"), &["trace_bios"]);
    found_job["checkout"] = checkout(349000);
    found_job["checkout"]["paid_amount"] = json!(100);
    app.post(&invoice)
        .token(&token)
        .json(found_job.clone())
        .await
        .assert_bad_request();
    let mut stale = found_job.clone();
    stale["checkout"] = checkout(199000);
    app.post(&invoice).token(&token).json(stale).await.assert_conflict();
    let mut unpaid = found_job.clone();
    unpaid.as_object_mut().unwrap().remove("checkout");
    app.post(&invoice).token(&token).json(unpaid).await.assert_bad_request();
    app.assert_database_count("finance_transactions", 0).await;
    app.get(&path)
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({ "work_order": { "total_amount": "199000" } }));

    found_job["checkout"] = checkout(349000);
    let paid = app.post(&invoice).token(&token).json(found_job).await;
    paid.assert_ok()
        .assert_json(json!({ "work_order": { "status": "invoiced", "total_amount": "349000" } }));
    app.assert_database_count("finance_transactions", 1).await;
    app.post(&status)
        .token(&token)
        .json(json!({ "status": "ready" }))
        .await
        .assert_conflict();
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn a_free_job_with_the_customers_part_is_closed_without_a_sale(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    let owner = seed_owner().await?;
    import_catalog().await?;
    // The price list starts every job at its list price, so the Owner makes this option free first.
    let catalog = app.get(CATALOG).token(&token).await.json();
    let battery = product(&catalog, "SVC-GANTI-BATERAI");
    let external = battery["modifier_groups"][0]["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["code"] == "external")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    app.patch(format!("/api/finance/pos/modifier-options/{external}"))
        .token(&owner)
        .json(json!({ "amount": -50000 }))
        .await
        .assert_ok();
    let catalog = app.get(CATALOG).token(&token).await.json();

    let mut form = job(product(&catalog, "SVC-GANTI-BATERAI"), &["external"]);
    form["lines"][0]["customer_supplied_part"] = json!(true);
    let res = app.post(WO).token(&token).json(form).await;
    res.assert_created().assert_json(json!({
        "work_order": { "status": "invoiced", "total_amount": "0" },
        "sale": null,
    }));
    app.assert_database_count("pos_sales", 0).await;
    app.assert_database_count("finance_transactions", 0).await;
    Ok(())
}

#[laravel::test(app = crate::qris_cases::with_relay)]
async fn a_work_order_paid_by_qris_takes_the_code_off_the_sale_not_the_job(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    seed_cashless_accounts().await?;
    import_catalog().await?;
    let catalog = app.get(CATALOG).token(&token).await.json();

    let payment = app
        .post("/api/finance/pos/qris-payments")
        .token(&token)
        .json(json!({ "amount": 50000 }))
        .await
        .json();
    let mut form = job(product(&catalog, "SVC-GANTI-BATERAI"), &[]);
    form["checkout"] = json!({
        "payment_method": "qris",
        "account_id": ACC_QRIS,
        "expected_total": 50000,
        "qris_payment_id": payment["id"],
    });
    let res = app.post(WO).token(&token).json(form).await;
    res.assert_created();
    let body = res.json();
    assert_eq!(body["work_order"]["status"], "invoiced");
    // The job keeps its list price; only the money taken is short of the code.
    assert_eq!(body["work_order"]["total_amount"], "50000");
    assert_eq!(
        body["sale"]["total_amount"],
        payment["gross_amount"].as_i64().unwrap().to_string()
    );
    app.assert_database_has(
        "qris_payments",
        json!({ "id": payment["id"], "status": "paid", "confirmed_via": "cashier" }),
    )
    .await;
    Ok(())
}
