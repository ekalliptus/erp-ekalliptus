use super::*;
use ring::hmac;
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

const PAYMENTS: &str = "/api/finance/pos/qris-payments";
const WEBHOOK: &str = "/api/public/qris/webhook";
const RELAY_SECRET: &str = "relay-secret-for-tests";

/// The cashier's QRIS and the secret the merchant's phone signs its notifications with.
pub fn with_relay() -> Application {
    support::with_sessions_env(&[("POS_STATIC_QRIS", STATIC_QRIS), ("QRIS_WEBHOOK_SECRET", RELAY_SECRET)])
}

fn now() -> i64 {
    i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap()
}

/// What pay-relay posts for money it saw arrive: the contract EL-Saver's server already takes.
fn signal(gross: i64, nonce: &str, timestamp: i64, secret: &str) -> Value {
    let status = "settlement";
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, format!("|{gross}|{status}|{timestamp}|{nonce}").as_bytes());
    let signature: String = tag.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    json!({ "gross_amount": gross.to_string(), "status": status, "timestamp": timestamp, "nonce": nonce, "signature": signature })
}

/// What the relay's test button sends: signed, but with no amount behind it.
fn probe(nonce: &str, timestamp: i64, secret: &str) -> Value {
    let mut body = signal(0, nonce, timestamp, secret);
    body["status"] = json!("probe");
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, format!("|0|probe|{timestamp}|{nonce}").as_bytes());
    body["signature"] = json!(tag.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>());
    body
}

fn sale_for(payment: &Value, qty: i64) -> Value {
    json!({
        "account_id": ACC_QRIS,
        "payment_method": "qris",
        "paid_amount": 50000 * qty,
        "qris_payment_id": payment["id"],
        "items": [{ "inventory_item_id": ITEM_ACTIVE, "item_name": "Kertas F4 Rim", "unit_price": 50000, "qty": qty }],
    })
}

#[laravel::test(app = with_relay)]
async fn the_phone_confirms_the_exact_qris_total_once(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    seed_cashless_accounts().await?;

    let opened = app.post(PAYMENTS).token(&token).json(json!({ "amount": 50000 })).await;
    opened.assert_created();
    let payment = opened.json();
    let gross = 50000;
    assert_eq!(payment["gross_amount"], gross);
    assert_eq!(payment["auto_match"], true);
    assert!(payment["qris"].as_str().unwrap().contains("5405500005802ID"));
    app.post(WEBHOOK)
        .json(signal(gross, "nonce-before-0001", now() - 60, RELAY_SECRET))
        .await
        .assert_not_found();
    let path = format!("{PAYMENTS}/{}", payment["id"].as_str().unwrap());
    app.get(&path)
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({ "status": "pending" }));

    // Only the phone that knows the secret can say money arrived, and only once, and only now.
    app.post(WEBHOOK)
        .json(signal(gross, "nonce-forged-0001", now(), "wrong"))
        .await
        .assert_forbidden();
    app.post(WEBHOOK)
        .json(signal(gross, "nonce-stale-00001", now() - 1000, RELAY_SECRET))
        .await
        .assert_forbidden();
    app.post(WEBHOOK)
        .json(signal(12345, "nonce-unknown-001", now(), RELAY_SECRET))
        .await
        .assert_not_found();
    app.assert_database_has(
        "qris_payment_signals",
        json!({ "nonce": "nonce-unknown-001", "gross_amount": 12345 }),
    )
    .await;

    // The relay's test button proves the secret works and can never pay anything.
    app.post(WEBHOOK)
        .json(probe("nonce-probe-bad01", now(), "wrong"))
        .await
        .assert_forbidden();
    app.post(WEBHOOK)
        .json(probe("nonce-probe-00001", now(), RELAY_SECRET))
        .await
        .assert_ok()
        .assert_json(json!({ "status": "ok", "probe": true }));
    app.assert_database_count("qris_payment_signals", 2).await;

    let paid = app
        .post(WEBHOOK)
        .json(signal(gross, "nonce-paid-000001", now(), RELAY_SECRET))
        .await;
    paid.assert_ok().assert_json(json!({ "paid": true }));
    app.post(WEBHOOK)
        .json(signal(gross, "nonce-paid-000001", now(), RELAY_SECRET))
        .await
        .assert_conflict();
    app.get(&path)
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({ "status": "paid", "confirmed_via": "relay" }));

    let sold = app.post(SALES).token(&token).json(sale_for(&payment, 1)).await;
    sold.assert_created();
    let sale = sold.json()["sale"].clone();
    assert_eq!(sale["total_amount"], gross.to_string());
    assert_eq!(sale["discount_amount"], "0");
    assert_eq!(sale["paid_amount"], gross.to_string());
    assert_eq!(sale["change_amount"], "0");
    app.assert_database_has("finance_accounts", json!({ "id": ACC_QRIS, "balance": 100000 + gross }))
        .await;
    app.assert_database_has("qris_payments", json!({ "id": payment["id"], "sale_id": sale["id"] }))
        .await;

    // One payment pays one sale.
    app.post(SALES)
        .token(&token)
        .json(sale_for(&payment, 1))
        .await
        .assert_conflict();
    Ok(())
}

#[laravel::test(app = with_relay)]
async fn a_cashier_can_confirm_by_hand_but_not_for_another_total_or_method(app: Application) -> laravel::Result<()> {
    let (token, nop) = seed_pos().await?;
    seed_cashless_accounts().await?;
    app.post(PAYMENTS)
        .token(&nop)
        .json(json!({ "amount": 50000 }))
        .await
        .assert_forbidden();
    for bad in [json!({ "amount": 999 }), json!({ "amount": "abc" }), json!({})] {
        app.post(PAYMENTS).token(&token).json(bad).await.assert_bad_request();
    }

    let payment = app
        .post(PAYMENTS)
        .token(&token)
        .json(json!({ "amount": 50000 }))
        .await
        .json();
    // The QR was made for 50000; a cart of 100000 must get its own QR.
    app.post(SALES)
        .token(&token)
        .json(sale_for(&payment, 2))
        .await
        .assert_conflict();
    let mut cash = sale_for(&payment, 1);
    cash["payment_method"] = json!("cash");
    cash["account_id"] = json!(ACC_ACTIVE);
    app.post(SALES).token(&token).json(cash).await.assert_bad_request();
    app.assert_database_count("pos_sales", 0).await;

    // The phone missed it, the cashier saw the money: recorded as confirmed by hand.
    app.post(SALES)
        .token(&token)
        .json(sale_for(&payment, 1))
        .await
        .assert_created();
    app.assert_database_has(
        "qris_payments",
        json!({ "id": payment["id"], "status": "paid", "confirmed_via": "cashier" }),
    )
    .await;

    // A payment given up on is cancelled, and money for it later does not book anything.
    let dropped = app
        .post(PAYMENTS)
        .token(&token)
        .json(json!({ "amount": 75000 }))
        .await
        .json();
    let cancel = format!("{PAYMENTS}/{}/cancel", dropped["id"].as_str().unwrap());
    app.post(&cancel).token(&token).await.assert_ok();
    app.post(&cancel).token(&token).await.assert_ok();
    let late = signal(
        dropped["gross_amount"].as_i64().unwrap(),
        "nonce-late-000001",
        now(),
        RELAY_SECRET,
    );
    app.post(WEBHOOK).json(late).await.assert_not_found();

    // Money that already arrived cannot be cancelled away.
    let arrived = app
        .post(PAYMENTS)
        .token(&token)
        .json(json!({ "amount": 80000 }))
        .await
        .json();
    let signal_body = signal(
        arrived["gross_amount"].as_i64().unwrap(),
        "nonce-arrived-001",
        now(),
        RELAY_SECRET,
    );
    app.post(WEBHOOK).json(signal_body).await.assert_ok();
    app.post(format!("{PAYMENTS}/{}/cancel", arrived["id"].as_str().unwrap()))
        .token(&token)
        .await
        .assert_conflict();
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn without_a_shop_qris_or_a_relay_secret_nothing_is_opened_or_accepted(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    app.post(PAYMENTS)
        .token(&token)
        .json(json!({ "amount": 50000 }))
        .await
        .assert_status(503);
    app.post(WEBHOOK)
        .json(signal(49963, "nonce-nosecret-01", now(), ""))
        .await
        .assert_status(503);
    app.assert_database_count("qris_payment_signals", 0).await;
    Ok(())
}

#[laravel::test(app = with_relay)]
async fn repeated_amounts_stay_manual_even_after_cancellation(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    seed_cashless_accounts().await?;
    let other = support::session_token("pos-fin-peer").await;
    let open = |amount| app.post(PAYMENTS).token(&token).json(json!({ "amount": amount }));
    let first = open(50000).await.json();
    let second = open(50000).await.json();
    assert_eq!(second["gross_amount"], 50000);
    assert_eq!(second["auto_match"], false);
    let path = format!("{PAYMENTS}/{}", first["id"].as_str().unwrap());
    app.get(&path).token(&other).await.assert_not_found();
    app.post(format!("{path}/cancel"))
        .token(&other)
        .await
        .assert_not_found();
    app.post(SALES)
        .token(&other)
        .json(sale_for(&first, 1))
        .await
        .assert_not_found();
    app.get(&path)
        .token(&token)
        .await
        .assert_json(json!({"status":"pending", "auto_match":false}));
    app.post(format!("{path}/cancel")).token(&token).await.assert_ok();
    app.post(WEBHOOK)
        .json(signal(50000, "same-total-01", now(), RELAY_SECRET))
        .await
        .assert_not_found();
    app.assert_database_has("qris_payments", json!({"id": second["id"], "status":"pending"}))
        .await;
    app.post(SALES)
        .token(&token)
        .json(sale_for(&second, 1))
        .await
        .assert_created();
    let odd = open(20037).await.json();
    assert_eq!(odd["gross_amount"], 20037);
    assert_eq!(odd["auto_match"], false);
    app.assert_database_count("pos_sales", 1).await;
    Ok(())
}

#[laravel::test(app = with_relay)]
async fn expired_qris_and_wrong_paid_amount_never_move_money(app: Application) -> laravel::Result<()> {
    let (token, _) = seed_pos().await?;
    seed_cashless_accounts().await?;
    let payment = app
        .post(PAYMENTS)
        .token(&token)
        .json(json!({"amount":50000}))
        .await
        .json();
    let mut wrong = sale_for(&payment, 1);
    wrong["paid_amount"] = json!(49999);
    app.post(SALES).token(&token).json(wrong).await.assert_conflict();
    db::query!("UPDATE qris_payments SET created_at=now()-interval '31 minutes'")
        .update()
        .await?;
    app.post(SALES)
        .token(&token)
        .json(sale_for(&payment, 1))
        .await
        .assert_conflict();
    app.assert_database_count("finance_transactions", 0).await;
    Ok(())
}
