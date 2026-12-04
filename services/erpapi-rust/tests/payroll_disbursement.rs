mod support;

use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::json;

const RUNS: &str = "/api/payroll/runs";
const ITEMS: &str = "/api/payroll/items";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000d201";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000d202";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000d203";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000d211";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000d212";
const EMP_UNLINKED: &str = "00000000-0000-4000-8000-00000000d213";
const EMP_NOP: &str = "00000000-0000-4000-8000-00000000d214";

const ACC_PAY: &str = "00000000-0000-4000-8000-00000000d221";
const CAT_PAYROLL: &str = "00000000-0000-4000-8000-00000000d231";
const MISSING_ID: &str = "00000000-0000-4000-8000-00000000d2ff";

struct Tokens {
    owner: String,
    staff: String,
    nop: String,
}

async fn seed_disbursement(account_balance: i64) -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff'),
         ({ROLE_NOP}::uuid, 'guest', 'Guest')"
    )
    .insert()
    .await?;

    for (role, actions) in [
        (ROLE_OWNER, &["view", "create", "update", "approve"][..]),
        (ROLE_STAFF, &["view"][..]),
    ] {
        for &action in actions {
            db::query!("INSERT INTO permissions (module, action) VALUES ('payroll', {action}) ON CONFLICT DO NOTHING")
                .insert()
                .await?;
            db::query!(
                "INSERT INTO role_permissions (role_id, permission_id)
                 SELECT {role}::uuid, id FROM permissions WHERE module = 'payroll' AND action = {action}"
            )
            .insert()
            .await?;
        }
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, base_salary, is_active) VALUES
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'pay-owner', 'EK-D01', 'Owner Bayar', 'downer@example.test', 3000000, true),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'pay-staff', 'EK-D02', 'Staf Bayar', 'dstaff@example.test', 2500000, true),
         ({EMP_UNLINKED}::uuid, {ROLE_STAFF}::uuid, null, 'EK-D03', 'Tanpa Auth', 'dunlinked@example.test', 1000000, true),
         ({EMP_NOP}::uuid, {ROLE_NOP}::uuid, 'pay-nop', 'EK-D99', 'Tanpa Izin', 'dnop@example.test', 0, false)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance) VALUES ({ACC_PAY}::uuid, 'Kas Gaji', 'bank', {account_balance})"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO finance_categories (id, name, kind) VALUES ({CAT_PAYROLL}::uuid, 'Penggajian Karyawan', 'expense')"
    )
    .insert()
    .await?;

    Ok(Tokens {
        owner: support::session_token("pay-owner").await,
        staff: support::session_token("pay-staff").await,
        nop: support::session_token("pay-nop").await,
    })
}

#[laravel::test(app = support::with_storage_sessions)]
async fn pay_run_guards_status_account_and_insufficient_balance_with_rollback(app: Application) -> laravel::Result<()> {
    let tokens = seed_disbursement(100_000).await?;

    let run_draft = "00000000-0000-4000-8000-00000000d301";
    let run_approved = "00000000-0000-4000-8000-00000000d302";
    let item_id = "00000000-0000-4000-8000-00000000d311";

    db::query!(
        "INSERT INTO payroll_runs (id, period_start, period_end, status, total_disbursed, created_by) VALUES
         ({run_draft}::uuid, '2026-11-01'::date, '2026-11-30'::date, 'draft', 500000, {EMP_OWNER}::uuid),
         ({run_approved}::uuid, '2026-11-01'::date, '2026-11-30'::date, 'approved', 500000, {EMP_OWNER}::uuid)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO payroll_items (id, payroll_run_id, employee_id, base_salary)
         VALUES ({item_id}::uuid, {run_approved}::uuid, {EMP_STAFF}::uuid, 500000)"
    )
    .insert()
    .await?;

    app.post(format!("{RUNS}/{run_approved}/pay"))
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await
        .assert_unauthorized();
    app.post(format!("{RUNS}/{run_approved}/pay"))
        .token(&tokens.staff)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await
        .assert_forbidden();

    app.post(format!("{RUNS}/bukan-uuid/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await
        .assert_bad_request();

    for body in [json!({}), json!({ "finance_account_id": "bukan-uuid" })] {
        let bad_body = app
            .post(format!("{RUNS}/{run_approved}/pay"))
            .token(&tokens.owner)
            .json(body)
            .await;
        bad_body.assert_bad_request();
        assert!(bad_body.json()["error"]["fieldErrors"]["finance_account_id"][0].is_string());
    }

    app.post(format!("{RUNS}/{MISSING_ID}/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Payroll run not found." }));

    app.post(format!("{RUNS}/{run_draft}/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Payroll run must be approved before payment (current: draft)." }));

    app.post(format!("{RUNS}/{run_approved}/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": MISSING_ID }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Finance account not found." }));

    app.post(format!("{RUNS}/{run_approved}/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Insufficient balance in Kas Gaji (100000 < 500000)." }));

    app.assert_database_has("payroll_runs", json!({ "id": run_approved, "status": "approved" }))
        .await;
    app.assert_database_has("finance_accounts", json!({ "id": ACC_PAY, "balance": 100000 }))
        .await;
    app.assert_database_count("finance_transactions", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    app.assert_database_count("erp_events", 0).await;
    app.assert_database_count("notifications", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn pay_run_disburses_posts_expense_uploads_slips_audits_events_and_notifies(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_disbursement(10_000_000).await?;

    let run_id = "00000000-0000-4000-8000-00000000d401";
    let item_owner = "00000000-0000-4000-8000-00000000d411";
    let item_staff = "00000000-0000-4000-8000-00000000d412";
    let item_unlinked = "00000000-0000-4000-8000-00000000d413";

    db::query!(
        "INSERT INTO payroll_runs (id, period_start, period_end, status, total_disbursed, approved_by, created_by)
         VALUES ({run_id}::uuid, '2026-11-01'::date, '2026-11-30'::date, 'approved', 6500000, {EMP_OWNER}::uuid, {EMP_OWNER}::uuid)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO payroll_items (id, payroll_run_id, employee_id, base_salary) VALUES
         ({item_owner}::uuid, {run_id}::uuid, {EMP_OWNER}::uuid, 3000000),
         ({item_staff}::uuid, {run_id}::uuid, {EMP_STAFF}::uuid, 2500000),
         ({item_unlinked}::uuid, {run_id}::uuid, {EMP_UNLINKED}::uuid, 1000000)"
    )
    .insert()
    .await?;

    let http = client::fake().with(
        "supabase.internal.test/storage/v1/object/assets/slips/*",
        json!({ "Key": "assets/slips/ok.pdf" }),
    );

    let paid = app
        .post(format!("{RUNS}/{run_id}/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await;
    paid.assert_ok();
    let paid_json = paid.json();
    assert_eq!(paid_json["run"]["id"], run_id);
    assert_eq!(paid_json["run"]["status"], "paid");
    assert_eq!(paid_json["run"]["total_disbursed"], "6500000");
    assert_eq!(paid_json["run"]["finance_account_id"], ACC_PAY);
    assert!(paid_json["run"]["paid_at"].is_string());
    let fin_tx_id = paid_json["finance_transaction_id"]
        .as_str()
        .expect("finance_transaction_id")
        .to_owned();
    assert!(!paid_json["txid"].as_str().unwrap_or("").is_empty());

    app.assert_database_has("finance_accounts", json!({ "id": ACC_PAY, "balance": 3_500_000 }))
        .await;
    app.assert_database_has(
        "finance_transactions",
        json!({
            "id": fin_tx_id,
            "account_id": ACC_PAY,
            "category_id": CAT_PAYROLL,
            "type": "expense",
            "amount": 6_500_000,
            "description": "Pembayaran Payroll Periode 2026-11-01 s/d 2026-11-30",
            "reference_type": "payroll_run",
            "reference_id": run_id,
            "status": "posted",
            "created_by": EMP_OWNER,
            "approved_by": EMP_OWNER
        }),
    )
    .await;

    for (item_id, code) in [
        (item_owner, "EK-D01"),
        (item_staff, "EK-D02"),
        (item_unlinked, "EK-D03"),
    ] {
        let slip_key = format!("slips/{run_id}/{code}.pdf");
        app.assert_database_has(
            "payroll_items",
            json!({
                "id": item_id,
                "slip_pdf_object_key": slip_key,
                "finance_transaction_id": fin_tx_id
            }),
        )
        .await;
        http.assert_sent(move |req| {
            req.url().contains(&format!("/storage/v1/object/assets/{slip_key}"))
                && req.has_header("x-upsert", "true")
                && req.has_header("content-type", "application/pdf")
                && req.body().starts_with(b"%PDF-1.4")
                && req.body().windows(5).any(|w| w == b"%%EOF")
                && req.body().windows(18).any(|w| w == b"SLIP GAJI KARYAWAN")
        });
    }

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": EMP_OWNER,
            "module": "payroll",
            "action": "pay_payroll_run",
            "entity_id": run_id
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:finance",
            "event_type": "payroll_disbursed",
            "payload": {
                "payroll_run_id": run_id,
                "finance_transaction_id": fin_tx_id,
                "amount": "6500000"
            }
        }),
    )
    .await;

    app.assert_database_count("notifications", 1).await;
    app.assert_database_has(
        "notifications",
        json!({
            "recipient_auth_user_id": "pay-staff",
            "actor_employee_id": EMP_OWNER,
            "module": "payroll",
            "event_type": "payroll_paid",
            "title": "Gaji dibayarkan",
            "body": "Slip gaji periode 2026-11-01 s/d 2026-11-30: Rp2.500.000 (slip PDF tersedia).",
            "entity_id": item_staff
        }),
    )
    .await;

    app.post(format!("{RUNS}/{run_id}/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Payroll run must be approved before payment (current: paid)." }));
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn pay_run_with_zero_total_net_skips_finance_transaction(app: Application) -> laravel::Result<()> {
    let tokens = seed_disbursement(500_000).await?;

    let run_id = "00000000-0000-4000-8000-00000000d501";
    let item_id = "00000000-0000-4000-8000-00000000d511";

    db::query!(
        "INSERT INTO payroll_runs (id, period_start, period_end, status, total_disbursed, approved_by, created_by)
         VALUES ({run_id}::uuid, '2026-11-01'::date, '2026-11-30'::date, 'approved', 0, {EMP_OWNER}::uuid, {EMP_OWNER}::uuid)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO payroll_items (id, payroll_run_id, employee_id, base_salary, deductions)
         VALUES ({item_id}::uuid, {run_id}::uuid, {EMP_STAFF}::uuid, 100000, 150000)"
    )
    .insert()
    .await?;

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/assets/slips/*",
        json!({ "Key": "assets/slips/zero.pdf" }),
    );

    let paid = app
        .post(format!("{RUNS}/{run_id}/pay"))
        .token(&tokens.owner)
        .json(json!({ "finance_account_id": ACC_PAY }))
        .await;
    paid.assert_ok().assert_json(json!({
        "run": {
            "id": run_id,
            "status": "paid",
            "total_disbursed": "0",
            "finance_account_id": ACC_PAY
        },
        "finance_transaction_id": null,
        "txid": ""
    }));

    app.assert_database_has("finance_accounts", json!({ "id": ACC_PAY, "balance": 500_000 }))
        .await;
    app.assert_database_count("finance_transactions", 0).await;

    let slip_key = format!("slips/{run_id}/EK-D02.pdf");
    app.assert_database_has(
        "payroll_items",
        json!({
            "id": item_id,
            "slip_pdf_object_key": slip_key,
            "finance_transaction_id": null
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:finance",
            "event_type": "payroll_disbursed",
            "payload": {
                "payroll_run_id": run_id,
                "finance_transaction_id": null,
                "amount": "0"
            }
        }),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn slip_url_enforces_access_signs_existing_and_generates_missing_pdf(app: Application) -> laravel::Result<()> {
    let tokens = seed_disbursement(500_000).await?;

    let run_id = "00000000-0000-4000-8000-00000000d601";
    let item_owner = "00000000-0000-4000-8000-00000000d611";
    let item_staff = "00000000-0000-4000-8000-00000000d612";
    let existing_key = format!("slips/{run_id}/EK-D02.pdf");
    let generated_key = format!("slips/{run_id}/EK-D01.pdf");

    db::query!(
        "INSERT INTO payroll_runs (id, period_start, period_end, status, total_disbursed, approved_by, paid_at, created_by)
         VALUES ({run_id}::uuid, '2026-11-01'::date, '2026-11-30'::date, 'paid', 5500000, {EMP_OWNER}::uuid, '2026-11-30T10:00:00Z'::timestamptz, {EMP_OWNER}::uuid)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO payroll_items (id, payroll_run_id, employee_id, base_salary, slip_pdf_object_key) VALUES
         ({item_owner}::uuid, {run_id}::uuid, {EMP_OWNER}::uuid, 3000000, null),
         ({item_staff}::uuid, {run_id}::uuid, {EMP_STAFF}::uuid, 2500000, {existing_key})"
    )
    .insert()
    .await?;

    app.get(format!("{ITEMS}/{item_staff}/slip-url"))
        .await
        .assert_unauthorized();
    app.get(format!("{ITEMS}/{item_staff}/slip-url"))
        .token(&tokens.nop)
        .await
        .assert_forbidden();
    app.get(format!("{ITEMS}/bukan-uuid/slip-url"))
        .token(&tokens.owner)
        .await
        .assert_bad_request();
    app.get(format!("{ITEMS}/{MISSING_ID}/slip-url"))
        .token(&tokens.owner)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Payroll item not found." }));

    app.get(format!("{ITEMS}/{item_owner}/slip-url"))
        .token(&tokens.staff)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: cannot access another employee payroll slip." }));

    let http = client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/sign/assets/slips/*",
            |request: &client::Request| {
                let path = request
                    .url()
                    .split("/storage/v1")
                    .nth(1)
                    .expect("storage path")
                    .to_owned();
                client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token=slip1") }))
            },
        )
        .with(
            "supabase.internal.test/storage/v1/object/assets/slips/*",
            json!({ "Key": "assets/slips/generated.pdf" }),
        );

    // Case A: existing slip_pdf_object_key only signs, never uploads.
    let staff_own = app
        .get(format!("{ITEMS}/{item_staff}/slip-url"))
        .token(&tokens.staff)
        .await;
    staff_own.assert_ok().assert_exact_json(json!({
        "object_key": existing_key,
        "download_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/{existing_key}?token=slip1")
    }));
    app.get(format!("{ITEMS}/{item_staff}/slip-url"))
        .token(&tokens.owner)
        .await
        .assert_ok();
    http.assert_not_sent(|req| req.url().contains(&format!("/object/assets/{existing_key}")));

    // Case B: missing slip_pdf_object_key generates, uploads PDF, and signs without mutating DB key.
    let owner_gen = app
        .get(format!("{ITEMS}/{item_owner}/slip-url"))
        .token(&tokens.owner)
        .await;
    owner_gen.assert_ok().assert_exact_json(json!({
        "object_key": generated_key,
        "download_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/{generated_key}?token=slip1")
    }));
    http.assert_sent(|req| {
        req.url()
            .contains(&format!("/storage/v1/object/assets/{generated_key}"))
            && req.has_header("x-upsert", "true")
            && req.has_header("content-type", "application/pdf")
            && req.body().starts_with(b"%PDF-1.4")
            && req.body().windows(5).any(|w| w == b"%%EOF")
            && req.body().windows(18).any(|w| w == b"SLIP GAJI KARYAWAN")
    });
    app.assert_database_has(
        "payroll_items",
        json!({ "id": item_owner, "slip_pdf_object_key": null }),
    )
    .await;
    Ok(())
}
