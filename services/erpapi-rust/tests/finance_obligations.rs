mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

const OBLIGATIONS: &str = "/api/finance/obligations";

const ROLE_FINANCE: &str = "00000000-0000-4000-8000-00000000aa01";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000aa02";
const ACTOR: &str = "00000000-0000-4000-8000-00000000aa11";
const PEER: &str = "00000000-0000-4000-8000-00000000aa12";
const NOP_USER: &str = "00000000-0000-4000-8000-00000000aa13";
const ACC_CASH: &str = "00000000-0000-4000-8000-00000000aa21";
const MISSING_ID: &str = "00000000-0000-4000-8000-00000000aaff";

async fn seed_obligations() -> laravel::Result<(String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_FINANCE}::uuid, 'finance', 'Finance'),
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

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({ACTOR}::uuid, {ROLE_FINANCE}::uuid, 'fob-actor', 'EK-OB1', 'Actor Ob', 'fob1@example.test'),
         ({PEER}::uuid, {ROLE_FINANCE}::uuid, 'fob-peer', 'EK-OB2', 'Peer Ob', 'fob2@example.test'),
         ({NOP_USER}::uuid, {ROLE_NOP}::uuid, 'fob-nop', 'EK-OB3', 'No Perm', 'fob3@example.test')"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance) VALUES ({ACC_CASH}::uuid, 'Kas Ob', 'cash', 100000)"
    )
    .insert()
    .await?;

    Ok((
        support::session_token("fob-actor").await,
        support::session_token("fob-nop").await,
    ))
}

#[laravel::test(app = support::with_sessions)]
async fn obligations_create_and_list_with_validation_and_audit(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_obligations().await?;

    app.get(OBLIGATIONS).await.assert_unauthorized();
    app.get(OBLIGATIONS).token(&nop_token).await.assert_forbidden();
    app.post(OBLIGATIONS)
        .token(&nop_token)
        .json(json!({ "kind": "receivable", "counterparty_name": "PT Maju", "amount": 50000 }))
        .await
        .assert_forbidden();

    for (mut body, field) in [
        (
            json!({ "kind": "loan", "counterparty_name": "PT Maju", "amount": 50000 }),
            "kind",
        ),
        (
            json!({ "kind": "receivable", "counterparty_name": "A", "amount": 50000 }),
            "counterparty_name",
        ),
        (
            json!({ "kind": "receivable", "counterparty_name": "PT Maju", "amount": 0 }),
            "amount",
        ),
        (
            json!({ "kind": "payable", "counterparty_name": "PT Maju", "amount": 50000, "due_date": "2026-99-99" }),
            "due_date",
        ),
    ] {
        let res = app.post(OBLIGATIONS).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let rec = app
        .post(OBLIGATIONS)
        .token(&token)
        .json(json!({
            "kind": "receivable",
            "counterparty_name": "PT Maju Jaya",
            "amount": "9007199254740993",
            "due_date": "2026-12-31",
            "note": "Termin 1"
        }))
        .await;
    rec.assert_created().assert_json(json!({
        "obligation": {
            "kind": "receivable",
            "counterparty_name": "PT Maju Jaya",
            "amount": "9007199254740993",
            "paid_amount": "0",
            "due_date": "2026-12-31",
            "status": "open",
            "note": "Termin 1"
        }
    }));
    let rec_id = rec.json()["obligation"]["id"].as_str().unwrap().to_owned();

    app.travel(5.seconds());
    let pay = app
        .post(OBLIGATIONS)
        .token(&token)
        .json(json!({
            "kind": "payable",
            "counterparty_name": "Vendor Kertas",
            "amount": 250000
        }))
        .await;
    pay.assert_created().assert_json(json!({
        "obligation": {
            "kind": "payable",
            "due_date": null,
            "status": "open"
        }
    }));

    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "finance", "action": "create_obligation", "entity_id": rec_id }),
    )
    .await;

    let listed = app.get(OBLIGATIONS).token(&token).await;
    listed.assert_ok();
    let listed_json = listed.json();
    let rows = listed_json["obligations"].as_array().expect("obligations");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["counterparty_name"], "Vendor Kertas");
    assert_eq!(rows[1]["amount"], "9007199254740993");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn pay_obligation_handles_partial_and_full_receivable_and_payable(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_obligations().await?;

    let rec = app
        .post(OBLIGATIONS)
        .token(&token)
        .json(json!({ "kind": "receivable", "counterparty_name": "PT Klien", "amount": 100000 }))
        .await
        .json()["obligation"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let payable = app
        .post(OBLIGATIONS)
        .token(&token)
        .json(json!({ "kind": "payable", "counterparty_name": "CV Vendor", "amount": 40000 }))
        .await
        .json()["obligation"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    app.post(format!("{OBLIGATIONS}/{rec}/pay"))
        .json(json!({ "account_id": ACC_CASH, "amount": 40000 }))
        .await
        .assert_unauthorized();
    app.post(format!("{OBLIGATIONS}/{rec}/pay"))
        .token(&nop_token)
        .json(json!({ "account_id": ACC_CASH, "amount": 40000 }))
        .await
        .assert_forbidden();

    let p1 = app
        .post(format!("{OBLIGATIONS}/{rec}/pay"))
        .token(&token)
        .json(json!({ "account_id": ACC_CASH, "amount": 40000 }))
        .await;
    p1.assert_ok().assert_json(json!({
        "obligation": { "id": rec, "paid_amount": "40000", "status": "partial" },
        "transaction": {
            "account_id": ACC_CASH,
            "type": "income",
            "amount": "40000",
            "description": "Pelunasan Piutang: PT Klien",
            "reference_type": "obligation",
            "reference_id": rec,
            "status": "posted"
        }
    }));
    let tx1_id = p1.json()["transaction"]["id"].as_str().unwrap().to_owned();
    app.assert_database_has("finance_accounts", json!({ "id": ACC_CASH, "balance": 140000 }))
        .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": ACTOR, "module": "finance", "action": "pay_obligation", "entity_id": rec }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:finance", "event_type": "obligation_paid", "payload": { "obligation_id": rec, "transaction_id": tx1_id, "amount": "40000" } }),
    )
    .await;
    app.assert_database_count("notifications", 1).await;
    app.assert_database_has(
        "notifications",
        json!({ "recipient_auth_user_id": "fob-peer", "module": "finance", "event_type": "obligation_paid", "entity_id": rec }),
    )
    .await;

    // Complete receivable
    app.post(format!("{OBLIGATIONS}/{rec}/pay"))
        .token(&token)
        .json(json!({ "account_id": ACC_CASH, "amount": 60000 }))
        .await
        .assert_ok()
        .assert_json(json!({
            "obligation": { "id": rec, "paid_amount": "100000", "status": "paid" }
        }));
    app.assert_database_has("finance_accounts", json!({ "id": ACC_CASH, "balance": 200000 }))
        .await;

    // Pay payable with custom note
    app.post(format!("{OBLIGATIONS}/{payable}/pay"))
        .token(&token)
        .json(json!({
            "account_id": ACC_CASH,
            "amount": 40000,
            "note": "Bayar lunas vendor",
            "receipt_object_key": "receipt/ob1.jpg"
        }))
        .await
        .assert_ok()
        .assert_json(json!({
            "obligation": { "id": payable, "paid_amount": "40000", "status": "paid" },
            "transaction": { "type": "expense", "description": "Bayar lunas vendor", "receipt_object_key": "receipt/ob1.jpg" }
        }));
    app.assert_database_has("finance_accounts", json!({ "id": ACC_CASH, "balance": 160000 }))
        .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn pay_obligation_guards_overpayment_status_and_insufficient_balance(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_obligations().await?;

    let ob_void = "00000000-0000-4000-8000-00000000ab01";
    let ob_big_pay = "00000000-0000-4000-8000-00000000ab02";
    db::query!(
        "INSERT INTO finance_obligations (id, kind, counterparty_name, amount, paid_amount, status, created_by) VALUES
         ({ob_void}::uuid, 'receivable', 'Void Co', 50000, 0, 'void', {ACTOR}::uuid),
         ({ob_big_pay}::uuid, 'payable', 'Big Vendor', 250000, 50000, 'partial', {ACTOR}::uuid)"
    )
    .insert()
    .await?;

    app.post(format!("{OBLIGATIONS}/bad-id/pay"))
        .token(&token)
        .json(json!({ "account_id": ACC_CASH, "amount": 1000 }))
        .await
        .assert_bad_request();
    app.post(format!("{OBLIGATIONS}/{MISSING_ID}/pay"))
        .token(&token)
        .json(json!({ "account_id": ACC_CASH, "amount": 1000 }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Obligation not found." }));
    app.post(format!("{OBLIGATIONS}/{ob_void}/pay"))
        .token(&token)
        .json(json!({ "account_id": ACC_CASH, "amount": 1000 }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Obligation is already void." }));
    app.post(format!("{OBLIGATIONS}/{ob_big_pay}/pay"))
        .token(&token)
        .json(json!({ "account_id": ACC_CASH, "amount": 200001 }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Payment exceeds remaining obligation (200000)." }));
    app.post(format!("{OBLIGATIONS}/{ob_big_pay}/pay"))
        .token(&token)
        .json(json!({ "account_id": MISSING_ID, "amount": 1000 }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Finance account not found." }));
    app.post(format!("{OBLIGATIONS}/{ob_big_pay}/pay"))
        .token(&token)
        .json(json!({ "account_id": ACC_CASH, "amount": 150000 }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Insufficient balance in Kas Ob." }));

    app.assert_database_has("finance_accounts", json!({ "id": ACC_CASH, "balance": 100000 }))
        .await;
    app.assert_database_has(
        "finance_obligations",
        json!({ "id": ob_big_pay, "paid_amount": 50000, "status": "partial" }),
    )
    .await;
    app.assert_database_count("finance_transactions", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    Ok(())
}
