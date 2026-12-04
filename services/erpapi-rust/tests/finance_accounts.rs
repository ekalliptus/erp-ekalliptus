mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};

const ACCOUNTS: &str = "/api/finance/accounts";
const CATEGORIES: &str = "/api/finance/categories";
const SUMMARY: &str = "/api/finance/summary";

const ROLE_FINANCE: &str = "00000000-0000-4000-8000-00000000fa01";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000fa02";
const ACTOR: &str = "00000000-0000-4000-8000-00000000fa11";
const NO_PERM: &str = "00000000-0000-4000-8000-00000000fa12";

async fn seed_actor_and_no_perm() -> laravel::Result<(String, String)> {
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
         ({ACTOR}::uuid, {ROLE_FINANCE}::uuid, 'fin-actor', 'EK-FA1', 'Finance Actor', 'fa@example.test'),
         ({NO_PERM}::uuid, {ROLE_NOP}::uuid, 'fin-noperm', 'EK-FA2', 'No Perm', 'np@example.test')"
    )
    .insert()
    .await?;

    Ok((
        support::session_token("fin-actor").await,
        support::session_token("fin-noperm").await,
    ))
}

#[laravel::test(app = support::with_sessions)]
async fn accounts_require_permissions_validate_create_list_audit_and_emit_event(
    app: Application,
) -> laravel::Result<()> {
    let (token, nop_token) = seed_actor_and_no_perm().await?;

    app.get(ACCOUNTS).await.assert_unauthorized();
    app.post(ACCOUNTS)
        .json(json!({ "name": "Kas", "type": "cash" }))
        .await
        .assert_unauthorized();

    app.get(ACCOUNTS)
        .token(&nop_token)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "finance:view",
            "role": "staff"
        }));
    app.post(ACCOUNTS)
        .token(&nop_token)
        .json(json!({ "name": "Kas", "type": "cash" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "finance:create",
            "role": "staff"
        }));

    let non_obj = app.post(ACCOUNTS).token(&token).json(json!([])).await;
    non_obj.assert_bad_request();
    assert!(non_obj.json()["error"]["formErrors"][0].is_string());

    for (mut body, field) in [
        (json!({ "name": "A", "type": "cash" }), "name"),
        (json!({ "name": "Kas", "type": "crypto" }), "type"),
        (
            json!({ "name": "Kas", "type": "cash", "initial_balance": -1 }),
            "initial_balance",
        ),
        (
            json!({ "name": "Kas", "type": "cash", "initial_balance": "abc" }),
            "initial_balance",
        ),
        (
            json!({ "name": "Kas", "type": "cash", "account_number": "x".repeat(65) }),
            "account_number",
        ),
    ] {
        let res = app.post(ACCOUNTS).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let created1 = app
        .post(ACCOUNTS)
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({
            "name": "Kas Tunai",
            "type": "cash",
            "account_number": "001",
            "initial_balance": "9007199254740993"
        }))
        .await;
    created1.assert_created().assert_json(json!({
        "account": {
            "name": "Kas Tunai",
            "type": "cash",
            "account_number": "001",
            "balance": "9007199254740993",
            "is_active": true
        }
    }));
    let acc1_id = created1.json()["account"]["id"].as_str().expect("id").to_owned();

    let created2 = app
        .post(ACCOUNTS)
        .token(&token)
        .json(json!({ "name": "Bank BCA", "type": "bank", "account_number": Value::Null }))
        .await;
    created2.assert_created().assert_json(json!({
        "account": {
            "name": "Bank BCA",
            "type": "bank",
            "account_number": null,
            "balance": "0",
            "is_active": true
        }
    }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "flutter",
            "module": "finance",
            "action": "create_account",
            "entity_id": acc1_id
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:finance",
            "event_type": "account_created",
            "payload": { "account_id": acc1_id, "name": "Kas Tunai" }
        }),
    )
    .await;

    app.post(ACCOUNTS)
        .token(&token)
        .json(json!({ "name": "Kas Tunai", "type": "qris" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Nama akun kas sudah digunakan." }));
    app.assert_database_count("audit_logs", 2).await;
    app.assert_database_count("erp_events", 2).await;

    let list = app.get(ACCOUNTS).token(&token).await;
    list.assert_ok();
    let list_json = list.json();
    let accounts = list_json["accounts"].as_array().expect("accounts");
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0]["name"], "Bank BCA");
    assert_eq!(accounts[1]["name"], "Kas Tunai");
    assert_eq!(accounts[1]["balance"], "9007199254740993");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn categories_require_permissions_validate_create_and_list_ordered(app: Application) -> laravel::Result<()> {
    let (token, nop_token) = seed_actor_and_no_perm().await?;

    app.get(CATEGORIES).await.assert_unauthorized();
    app.get(CATEGORIES).token(&nop_token).await.assert_forbidden();
    app.post(CATEGORIES)
        .token(&nop_token)
        .json(json!({ "name": "Operasional", "kind": "expense" }))
        .await
        .assert_forbidden();

    for (mut body, field) in [
        (json!({ "name": "X", "kind": "income" }), "name"),
        (json!({ "name": "x".repeat(81), "kind": "income" }), "name"),
        (json!({ "name": "Valid", "kind": "transfer" }), "kind"),
    ] {
        let res = app.post(CATEGORIES).token(&token).json(body.take()).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let c1 = app
        .post(CATEGORIES)
        .token(&token)
        .json(json!({ "name": "Sewa Kantor", "kind": "expense" }))
        .await;
    c1.assert_created().assert_json(json!({
        "category": { "name": "Sewa Kantor", "kind": "expense" }
    }));
    let c1_id = c1.json()["category"]["id"].as_str().expect("id").to_owned();

    app.post(CATEGORIES)
        .token(&token)
        .json(json!({ "name": "Jasa Cetak & Print", "kind": "income" }))
        .await
        .assert_created();

    app.post(CATEGORIES)
        .token(&token)
        .json(json!({ "name": "Listrik", "kind": "expense" }))
        .await
        .assert_created();

    app.post(CATEGORIES)
        .token(&token)
        .json(json!({ "name": "Sewa Kantor", "kind": "expense" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Kategori keuangan sudah ada." }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "module": "finance",
            "action": "create_category",
            "entity_id": c1_id
        }),
    )
    .await;

    let listed = app.get(CATEGORIES).token(&token).await;
    listed.assert_ok();
    let listed_json = listed.json();
    let cats = listed_json["categories"].as_array().expect("categories");
    assert_eq!(cats.len(), 3);
    // Ordered by kind ASC, name ASC -> expense/Listrik, expense/Sewa Kantor, income/Jasa Cetak & Print
    assert_eq!(cats[0]["kind"], "expense");
    assert_eq!(cats[0]["name"], "Listrik");
    assert_eq!(cats[1]["kind"], "expense");
    assert_eq!(cats[1]["name"], "Sewa Kantor");
    assert_eq!(cats[2]["kind"], "income");
    assert_eq!(cats[2]["name"], "Jasa Cetak & Print");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn summary_aggregates_cash_pnl_obligations_and_jakarta_30d_daily_cashflow(
    app: Application,
) -> laravel::Result<()> {
    // 2026-12-03T18:00:00Z == 2026-12-04 01:00:00 Asia/Jakarta
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?);
    let (token, nop_token) = seed_actor_and_no_perm().await?;

    app.get(SUMMARY).await.assert_unauthorized();
    app.get(SUMMARY).token(&nop_token).await.assert_forbidden();

    let acc1 = "00000000-0000-4000-8000-00000000fb01";
    let acc2 = "00000000-0000-4000-8000-00000000fb02";
    let acc_off = "00000000-0000-4000-8000-00000000fb03";
    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance, is_active) VALUES
         ({acc1}::uuid, 'Kas 1', 'cash', 9007199254740993, true),
         ({acc2}::uuid, 'Bank 2', 'bank', 100000, true),
         ({acc_off}::uuid, 'Arsip', 'cash', 5000000, false)"
    )
    .insert()
    .await?;

    let wib_dec03 = "2026-12-03T16:30:00Z".parse::<Timestamp>()?; // 2026-12-03 23:30 WIB
    let wib_dec04 = "2026-12-03T17:30:00Z".parse::<Timestamp>()?; // 2026-12-04 00:30 WIB
    let older_30d = "2026-10-15T10:00:00Z".parse::<Timestamp>()?;

    db::query!(
        "INSERT INTO finance_transactions (account_id, target_account_id, type, amount, status, created_by, transacted_at) VALUES
         ({acc1}::uuid, null, 'income', 500000, 'posted', {ACTOR}::uuid, {wib_dec03}),
         ({acc1}::uuid, null, 'expense', 200000, 'posted', {ACTOR}::uuid, {wib_dec03}),
         ({acc1}::uuid, null, 'income', 300000, 'posted', {ACTOR}::uuid, {wib_dec04}),
         ({acc1}::uuid, null, 'income', 100000, 'posted', {ACTOR}::uuid, {older_30d}),
         ({acc1}::uuid, null, 'expense', 50000, 'pending', {ACTOR}::uuid, {wib_dec04}),
         ({acc1}::uuid, null, 'expense', 75000, 'void', {ACTOR}::uuid, {wib_dec04}),
         ({acc1}::uuid, {acc2}::uuid, 'transfer', 90000, 'posted', {ACTOR}::uuid, {wib_dec04})"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO finance_obligations (kind, counterparty_name, amount, paid_amount, status, created_by) VALUES
         ('receivable', 'Klien A', 1000, 300, 'partial', {ACTOR}::uuid),
         ('receivable', 'Klien B', 500, 0, 'open', {ACTOR}::uuid),
         ('receivable', 'Klien C', 800, 800, 'paid', {ACTOR}::uuid),
         ('payable', 'Vendor X', 2000, 400, 'partial', {ACTOR}::uuid),
         ('payable', 'Vendor Y', 300, 0, 'void', {ACTOR}::uuid)"
    )
    .insert()
    .await?;

    let res = app.get(SUMMARY).token(&token).await;
    res.assert_ok().assert_exact_json(json!({
        "total_balance": "9007199254840993",
        "total_income": "900000",
        "total_expense": "200000",
        "net_profit": "700000",
        "open_receivable": "1200",
        "open_payable": "1600",
        "daily_cashflow": [
            { "day": "2026-12-03", "income": "500000", "expense": "200000" },
            { "day": "2026-12-04", "income": "300000", "expense": "0" }
        ]
    }));
    Ok(())
}
