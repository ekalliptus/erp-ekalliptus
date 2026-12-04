mod support;

use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

const TXS: &str = "/api/finance/transactions";

const ROLE_FINANCE: &str = "00000000-0000-4000-8000-00000000fc01";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000fc02";
const ACTOR: &str = "00000000-0000-4000-8000-00000000fc11";
const PEER: &str = "00000000-0000-4000-8000-00000000fc12";
const NOP_USER: &str = "00000000-0000-4000-8000-00000000fc13";

const ACC_SRC: &str = "00000000-0000-4000-8000-00000000fc21";
const ACC_DST: &str = "00000000-0000-4000-8000-00000000fc22";
const CAT_INC: &str = "00000000-0000-4000-8000-00000000fc31";
const MISSING_ID: &str = "00000000-0000-4000-8000-00000000fcff";

async fn seed_finance() -> laravel::Result<(String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_FINANCE}::uuid, 'finance', 'Finance'),
         ({ROLE_NOP}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for action in ["view", "create", "approve", "export"] {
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

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({ACTOR}::uuid, {ROLE_FINANCE}::uuid, 'ftx-actor', 'EK-TX1', 'Sari Finance', 'ftx1@example.test'),
         ({PEER}::uuid, {ROLE_FINANCE}::uuid, 'ftx-peer', 'EK-TX2', 'Budi Peer', 'ftx2@example.test'),
         ({NOP_USER}::uuid, {ROLE_NOP}::uuid, 'ftx-nop', 'EK-TX3', 'Staff Polos', 'ftx3@example.test')"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance) VALUES
         ({ACC_SRC}::uuid, 'Kas Utama', 'cash', 100000),
         ({ACC_DST}::uuid, 'Bank BCA', 'bank', 50000)"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO finance_categories (id, name, kind) VALUES ({CAT_INC}::uuid, 'Penjualan', 'income')")
        .insert()
        .await?;

    Ok((
        support::session_token("ftx-actor").await,
        support::session_token("ftx-nop").await,
    ))
}

#[laravel::test(app = support::with_sessions)]
async fn list_transactions_filters_by_status_type_account_and_limit(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_finance().await?;

    app.get(TXS).await.assert_unauthorized();
    app.get(TXS).token(&nop_token).await.assert_forbidden();
    app.get(format!("{TXS}?account_id=bukan-uuid"))
        .token(&token)
        .await
        .assert_bad_request();

    let t1 = "2026-12-01T10:00:00Z".parse::<Timestamp>()?;
    let t2 = "2026-12-02T10:00:00Z".parse::<Timestamp>()?;
    let t3 = "2026-12-03T10:00:00Z".parse::<Timestamp>()?;
    db::query!(
        "INSERT INTO finance_transactions (id, account_id, target_account_id, category_id, type, amount, description, status, created_by, transacted_at) VALUES
         ('00000000-0000-4000-8000-00000000fd01'::uuid, {ACC_SRC}::uuid, null, {CAT_INC}::uuid, 'income', 9007199254740993, 'Pemasukan Besar', 'posted', {ACTOR}::uuid, {t1}),
         ('00000000-0000-4000-8000-00000000fd02'::uuid, {ACC_SRC}::uuid, {ACC_DST}::uuid, null, 'transfer', 20000, 'Setor Bank', 'pending', {ACTOR}::uuid, {t2}),
         ('00000000-0000-4000-8000-00000000fd03'::uuid, {ACC_DST}::uuid, null, null, 'expense', 15000, 'Biaya Admin', 'void', {ACTOR}::uuid, {t3})"
    )
    .insert()
    .await?;

    let all = app.get(TXS).token(&token).await;
    all.assert_ok();
    let all_json = all.json();
    let rows = all_json["transactions"].as_array().expect("transactions");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["description"], "Biaya Admin");
    assert_eq!(rows[0]["account_name"], "Bank BCA");
    assert_eq!(rows[0]["category_name"], serde_json::Value::Null);
    assert_eq!(rows[2]["amount"], "9007199254740993");
    assert_eq!(rows[2]["account_name"], "Kas Utama");
    assert_eq!(rows[2]["category_name"], "Penjualan");

    let filtered = app
        .get(format!(
            "{TXS}?status=pending&type=transfer&account_id={ACC_SRC}&limit=5"
        ))
        .token(&token)
        .await;
    filtered.assert_ok();
    let filtered_json = filtered.json();
    let frows = filtered_json["transactions"].as_array().expect("filtered");
    assert_eq!(frows.len(), 1);
    assert_eq!(frows[0]["id"], "00000000-0000-4000-8000-00000000fd02");

    let limited = app.get(format!("{TXS}?limit=2")).token(&token).await;
    limited.assert_ok();
    assert_eq!(limited.json()["transactions"].as_array().unwrap().len(), 2);
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn create_transaction_validates_updates_balances_audits_events_and_notifies(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_finance().await?;

    app.post(TXS)
        .json(json!({ "account_id": ACC_SRC, "type": "income", "amount": 1000, "description": "Tes" }))
        .await
        .assert_unauthorized();
    app.post(TXS)
        .token(&nop_token)
        .json(json!({ "account_id": ACC_SRC, "type": "income", "amount": 1000, "description": "Tes" }))
        .await
        .assert_forbidden();

    for (mut body, field) in [
        (
            json!({ "account_id": ACC_SRC, "type": "income", "amount": 0, "description": "A" }),
            "amount",
        ),
        (
            json!({ "account_id": ACC_SRC, "type": "income", "amount": "010", "description": "A" }),
            "amount",
        ),
        (
            json!({ "account_id": ACC_SRC, "type": "income", "amount": 100, "description": "" }),
            "description",
        ),
        (
            json!({ "account_id": ACC_SRC, "type": "refund", "amount": 100, "description": "A" }),
            "type",
        ),
    ] {
        let res = app.post(TXS).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let bad_transfer = app
        .post(TXS)
        .token(&token)
        .json(json!({
            "account_id": ACC_SRC,
            "target_account_id": ACC_SRC,
            "type": "transfer",
            "amount": 1000,
            "description": "Transfer sama"
        }))
        .await;
    bad_transfer.assert_bad_request().assert_exact_json(json!({
        "error": {
            "formErrors": ["Transfer requires a different target_account_id."],
            "fieldErrors": {}
        }
    }));

    app.post(TXS)
        .token(&token)
        .json(json!({ "account_id": MISSING_ID, "type": "income", "amount": 1000, "description": "Missing" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": format!("Finance account {MISSING_ID} not found.") }));

    app.post(TXS)
        .token(&token)
        .json(json!({ "account_id": ACC_SRC, "type": "expense", "amount": 250000, "description": "Over" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Insufficient balance in Kas Utama (100000 < 250000)." }));

    app.assert_database_count("finance_transactions", 0).await;
    app.assert_database_count("audit_logs", 0).await;

    // 1. Posted income
    let inc = app
        .post(TXS)
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({
            "account_id": ACC_SRC,
            "category_id": CAT_INC,
            "type": "income",
            "amount": 50000,
            "description": "Order Web"
        }))
        .await;
    inc.assert_created().assert_json(json!({
        "transaction": {
            "account_id": ACC_SRC,
            "target_account_id": null,
            "category_id": CAT_INC,
            "type": "income",
            "amount": "50000",
            "status": "posted"
        }
    }));
    assert!(inc.json()["txid"].is_string());
    let inc_id = inc.json()["transaction"]["id"].as_str().unwrap().to_owned();
    app.assert_database_has("finance_accounts", json!({ "id": ACC_SRC, "balance": 150000 }))
        .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "platform": "flutter", "module": "finance", "action": "create_income", "entity_id": inc_id }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:finance",
            "event_type": "transaction_recorded",
            "payload": {
                "transaction_id": inc_id,
                "type": "income",
                "amount": "50000",
                "status": "posted",
                "account_id": ACC_SRC,
                "balances": { ACC_SRC: "150000" }
            }
        }),
    )
    .await;
    app.assert_database_count("notifications", 1).await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "ftx-peer", "module": "finance", "event_type": "transaction_recorded", "entity_id": inc_id }),
    )
    .await;

    // 2. Posted transfer (Kas Utama 150k -> Bank BCA 50k, move 40k => 110k & 90k)
    app.post(TXS)
        .token(&token)
        .json(json!({
            "account_id": ACC_SRC,
            "target_account_id": ACC_DST,
            "type": "transfer",
            "amount": 40000,
            "description": "Pindah Dana"
        }))
        .await
        .assert_created();
    app.assert_database_has("finance_accounts", json!({ "id": ACC_SRC, "balance": 110000 }))
        .await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_DST, "balance": 90000 }))
        .await;

    // 3. Pending expense does not modify balance
    let pending = app
        .post(TXS)
        .token(&token)
        .json(json!({
            "account_id": ACC_SRC,
            "type": "expense",
            "amount": 30000,
            "description": "Beli Kertas",
            "status": "pending"
        }))
        .await;
    pending.assert_created().assert_json(json!({
        "transaction": { "status": "pending", "amount": "30000" }
    }));
    app.assert_database_has("finance_accounts", json!({ "id": ACC_SRC, "balance": 110000 }))
        .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn approve_transaction_posts_pending_updates_balance_and_rolls_back_on_error(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_finance().await?;

    let tx_posted = "00000000-0000-4000-8000-00000000fe01";
    let tx_over = "00000000-0000-4000-8000-00000000fe02";
    let tx_inc = "00000000-0000-4000-8000-00000000fe03";
    let tx_exp = "00000000-0000-4000-8000-00000000fe04";
    let tx_trf = "00000000-0000-4000-8000-00000000fe05";

    db::query!(
        "INSERT INTO finance_transactions (id, account_id, target_account_id, type, amount, description, status, created_by) VALUES
         ({tx_posted}::uuid, {ACC_SRC}::uuid, null, 'income', 1000, 'Sudah posted', 'posted', {ACTOR}::uuid),
         ({tx_over}::uuid, {ACC_SRC}::uuid, null, 'expense', 999999, 'Terlalu besar', 'pending', {ACTOR}::uuid),
         ({tx_inc}::uuid, {ACC_SRC}::uuid, null, 'income', 25000, 'Pending masuk', 'pending', {ACTOR}::uuid),
         ({tx_exp}::uuid, {ACC_SRC}::uuid, null, 'expense', 15000, 'Pending keluar', 'pending', {ACTOR}::uuid),
         ({tx_trf}::uuid, {ACC_SRC}::uuid, {ACC_DST}::uuid, 'transfer', 20000, 'Pending pindah', 'pending', {ACTOR}::uuid)"
    )
    .insert()
    .await?;

    app.post(format!("{TXS}/{tx_inc}/approve")).await.assert_unauthorized();
    app.post(format!("{TXS}/{tx_inc}/approve"))
        .token(&nop_token)
        .await
        .assert_forbidden();
    app.post(format!("{TXS}/not-a-uuid/approve"))
        .token(&token)
        .await
        .assert_bad_request();
    app.post(format!("{TXS}/{MISSING_ID}/approve"))
        .token(&token)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Transaction not found." }));
    app.post(format!("{TXS}/{tx_posted}/approve"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Cannot approve transaction in status posted." }));

    app.post(format!("{TXS}/{tx_over}/approve"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Insufficient balance in Kas Utama." }));
    app.assert_database_has("finance_transactions", json!({ "id": tx_over, "status": "pending" }))
        .await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_SRC, "balance": 100000 }))
        .await;

    let app_inc = app.post(format!("{TXS}/{tx_inc}/approve")).token(&token).await;
    app_inc.assert_ok().assert_json(json!({
        "transaction": { "id": tx_inc, "status": "posted" }
    }));
    assert!(app_inc.json()["transaction"]["txid"].is_string());

    app.post(format!("{TXS}/{tx_exp}/approve"))
        .token(&token)
        .await
        .assert_ok();
    app.post(format!("{TXS}/{tx_trf}/approve"))
        .token(&token)
        .await
        .assert_ok();

    // ACC_SRC: 100000 + 25000 - 15000 - 20000 = 90000; ACC_DST: 50000 + 20000 = 70000
    app.assert_database_has("finance_accounts", json!({ "id": ACC_SRC, "balance": 90000 }))
        .await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_DST, "balance": 70000 }))
        .await;
    app.assert_database_has(
        "finance_transactions",
        json!({ "id": tx_inc, "status": "posted", "approved_by": ACTOR }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "finance", "action": "approve_transaction", "entity_id": tx_inc }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:finance", "event_type": "transaction_approved", "payload": { "transaction_id": tx_inc, "amount": "25000" } }),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn void_transaction_reverses_posted_leaves_pending_unchanged_and_guards_balances(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_finance().await?;

    let tx_void = "00000000-0000-4000-8000-00000000ff01";
    let tx_pend = "00000000-0000-4000-8000-00000000ff02";
    let tx_inc_big = "00000000-0000-4000-8000-00000000ff03";
    let tx_trf_big = "00000000-0000-4000-8000-00000000ff04";
    let tx_inc = "00000000-0000-4000-8000-00000000ff05";
    let tx_exp = "00000000-0000-4000-8000-00000000ff06";
    let tx_trf = "00000000-0000-4000-8000-00000000ff07";

    db::query!(
        "INSERT INTO finance_transactions (id, account_id, target_account_id, type, amount, description, status, created_by) VALUES
         ({tx_void}::uuid, {ACC_SRC}::uuid, null, 'income', 1000, 'Void', 'void', {ACTOR}::uuid),
         ({tx_pend}::uuid, {ACC_SRC}::uuid, null, 'expense', 5000, 'Pending', 'pending', {ACTOR}::uuid),
         ({tx_inc_big}::uuid, {ACC_SRC}::uuid, null, 'income', 500000, 'Terlalu besar', 'posted', {ACTOR}::uuid),
         ({tx_trf_big}::uuid, {ACC_SRC}::uuid, {ACC_DST}::uuid, 'transfer', 90000, 'Tujuan kurang', 'posted', {ACTOR}::uuid),
         ({tx_inc}::uuid, {ACC_SRC}::uuid, null, 'income', 30000, 'Masuk', 'posted', {ACTOR}::uuid),
         ({tx_exp}::uuid, {ACC_SRC}::uuid, null, 'expense', 10000, 'Keluar', 'posted', {ACTOR}::uuid),
         ({tx_trf}::uuid, {ACC_SRC}::uuid, {ACC_DST}::uuid, 'transfer', 20000, 'Pindah', 'posted', {ACTOR}::uuid)"
    )
    .insert()
    .await?;

    app.post(format!("{TXS}/{tx_pend}/void")).await.assert_unauthorized();
    app.post(format!("{TXS}/{tx_pend}/void"))
        .token(&nop_token)
        .await
        .assert_forbidden();
    app.post(format!("{TXS}/bad-id/void"))
        .token(&token)
        .await
        .assert_bad_request();
    app.post(format!("{TXS}/{MISSING_ID}/void"))
        .token(&token)
        .await
        .assert_not_found();

    app.post(format!("{TXS}/{tx_void}/void"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Transaction is already void." }));

    app.post(format!("{TXS}/{tx_inc_big}/void"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Cannot void income: Kas Utama balance is lower than amount." }));

    app.post(format!("{TXS}/{tx_trf_big}/void"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Cannot void transfer: Bank BCA balance is lower than amount." }));

    app.post(format!("{TXS}/{tx_pend}/void"))
        .token(&token)
        .await
        .assert_ok();
    app.assert_database_has("finance_accounts", json!({ "id": ACC_SRC, "balance": 100000 }))
        .await;

    // Reverse income (-30k => 70k), reverse expense (+10k => 80k), reverse transfer (+20k src => 100k, -20k dst => 30k)
    app.post(format!("{TXS}/{tx_inc}/void")).token(&token).await.assert_ok();
    app.post(format!("{TXS}/{tx_exp}/void")).token(&token).await.assert_ok();
    app.post(format!("{TXS}/{tx_trf}/void")).token(&token).await.assert_ok();

    app.assert_database_has("finance_accounts", json!({ "id": ACC_SRC, "balance": 100000 }))
        .await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_DST, "balance": 30000 }))
        .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "finance", "action": "void_transaction", "entity_id": tx_inc }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:finance", "event_type": "transaction_voided", "payload": { "transaction_id": tx_inc } }),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn invoice_pdf_generates_valid_pdf_uploads_and_returns_signed_url(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_finance().await?;

    let tx_id = "00000000-0000-4000-8000-00000000fe99";
    db::query!(
        "INSERT INTO finance_transactions (id, account_id, category_id, type, amount, description, status, created_by)
         VALUES ({tx_id}::uuid, {ACC_SRC}::uuid, {CAT_INC}::uuid, 'income', 1250000, 'Invoice Cetak', 'posted', {ACTOR}::uuid)"
    )
    .insert()
    .await?;

    app.get(format!("{TXS}/{tx_id}/invoice-pdf"))
        .await
        .assert_unauthorized();
    app.get(format!("{TXS}/{tx_id}/invoice-pdf"))
        .token(&nop_token)
        .await
        .assert_forbidden();
    app.get(format!("{TXS}/bad-id/invoice-pdf"))
        .token(&token)
        .await
        .assert_bad_request();
    app.get(format!("{TXS}/{MISSING_ID}/invoice-pdf"))
        .token(&token)
        .await
        .assert_not_found();

    let http = client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/sign/assets/invoices/*",
            |request: &client::Request| {
                let path = request
                    .url()
                    .split("/storage/v1")
                    .nth(1)
                    .expect("storage path")
                    .to_owned();
                client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token=inv1") }))
            },
        )
        .with(
            "supabase.internal.test/storage/v1/object/assets/invoices/*",
            json!({ "Key": "assets/invoices/ok.pdf" }),
        );

    let res = app.get(format!("{TXS}/{tx_id}/invoice-pdf")).token(&token).await;
    res.assert_ok().assert_exact_json(json!({
        "object_key": format!("invoices/{tx_id}.pdf"),
        "download_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/invoices/{tx_id}.pdf?token=inv1")
    }));

    http.assert_sent(|request| {
        request
            .url()
            .contains(&format!("/storage/v1/object/assets/invoices/{tx_id}.pdf"))
            && request.has_header("x-upsert", "true")
            && request.has_header("content-type", "application/pdf")
            && request.has_header("apikey", "service-role-secret")
            && request.body().starts_with(b"%PDF-1.4")
            && request.body().windows(5).any(|w| w == b"%%EOF")
            && request.body().windows(18).any(|w| w == b"EKALLIPTUS DIGITAL")
    });
    Ok(())
}
