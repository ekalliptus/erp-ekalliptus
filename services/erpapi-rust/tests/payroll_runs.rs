mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

const RUNS: &str = "/api/payroll/runs";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000d101";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000d102";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000d103";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000d104";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000d111";
const EMP_HR: &str = "00000000-0000-4000-8000-00000000d112";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000d113";
const EMP_INACTIVE: &str = "00000000-0000-4000-8000-00000000d114";
const EMP_NOP: &str = "00000000-0000-4000-8000-00000000d115";

const ACC_DUMMY: &str = "00000000-0000-4000-8000-00000000d121";
const MISSING_ID: &str = "00000000-0000-4000-8000-00000000d1ff";

struct Tokens {
    owner: String,
    hr: String,
    staff: String,
    nop: String,
}

async fn seed_payroll() -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_HR}::uuid, 'hr', 'HR'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff'),
         ({ROLE_NOP}::uuid, 'guest', 'Guest')"
    )
    .insert()
    .await?;

    for (role, actions) in [
        (ROLE_OWNER, &["view", "create", "update", "approve"][..]),
        (ROLE_HR, &["view", "create", "update"][..]),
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
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'pr-owner', 'EK-P01', 'Owner Satu', 'powner@example.test', 5000000, true),
         ({EMP_HR}::uuid, {ROLE_HR}::uuid, 'pr-hr', 'EK-P02', 'HR Dua', 'phr@example.test', 3000000, true),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'pr-staff', 'EK-P03', 'Staf Tiga', 'pstaff@example.test', 100000, true),
         ({EMP_INACTIVE}::uuid, {ROLE_STAFF}::uuid, 'pr-inactive', 'EK-P99', 'Non Aktif', 'pinactive@example.test', 9000000, false),
         ({EMP_NOP}::uuid, {ROLE_NOP}::uuid, 'pr-nop', 'EK-P98', 'Tanpa Izin', 'pnop@example.test', 0, false)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance) VALUES ({ACC_DUMMY}::uuid, 'Kas Payroll', 'bank', 50000000)"
    )
    .insert()
    .await?;

    Ok(Tokens {
        owner: support::session_token("pr-owner").await,
        hr: support::session_token("pr-hr").await,
        staff: support::session_token("pr-staff").await,
        nop: support::session_token("pr-nop").await,
    })
}

#[laravel::test(app = support::with_sessions)]
async fn create_run_computes_attendance_overtime_late_clamps_negative_net_and_audits(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_payroll().await?;

    db::query!(
        "INSERT INTO attendances (employee_id, attendance_date, status, overtime_minutes, late_minutes) VALUES
         ({EMP_OWNER}::uuid, '2026-11-01'::date, 'present', 60, 10),
         ({EMP_OWNER}::uuid, '2026-11-30'::date, 'late', 30, 5),
         ({EMP_OWNER}::uuid, '2026-10-31'::date, 'present', 999, 0),
         ({EMP_STAFF}::uuid, '2026-11-15'::date, 'late', 0, 150)"
    )
    .insert()
    .await?;

    app.post(RUNS)
        .json(json!({ "period_start": "2026-11-01", "period_end": "2026-11-30" }))
        .await
        .assert_unauthorized();
    app.post(RUNS)
        .token(&tokens.staff)
        .json(json!({ "period_start": "2026-11-01", "period_end": "2026-11-30" }))
        .await
        .assert_forbidden();

    let non_object = app.post(RUNS).token(&tokens.hr).json(json!(["bad"])).await;
    non_object.assert_bad_request();
    assert!(non_object.json()["error"]["formErrors"][0].is_string());

    for (body, field) in [
        (
            json!({ "period_start": "2026-99-99", "period_end": "2026-11-30" }),
            "period_start",
        ),
        (
            json!({ "period_start": "01-11-2026", "period_end": "2026-11-30" }),
            "period_start",
        ),
        (json!({ "period_start": "2026-11-01" }), "period_end"),
    ] {
        let res = app.post(RUNS).token(&tokens.hr).json(body).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }
    app.assert_database_count("audit_logs", 0).await;

    let created = app
        .post(RUNS)
        .token(&tokens.hr)
        .header("x-platform", "flutter")
        .json(json!({ "period_start": "2026-11-01", "period_end": "2026-11-30" }))
        .await;
    created.assert_created();
    let payload = created.json();
    let run = &payload["run"];
    let run_id = run["id"].as_str().expect("run id").to_owned();

    assert_eq!(run["period_start"], "2026-11-01");
    assert_eq!(run["period_end"], "2026-11-30");
    assert_eq!(run["status"], "draft");
    assert_eq!(run["total_disbursed"], "8030000");
    assert_eq!(run["finance_account_id"], json!(null));
    assert_eq!(run["approved_by"], json!(null));
    assert_eq!(run["paid_at"], json!(null));
    assert_eq!(run["created_by"], EMP_HR);
    assert!(run["created_at"].is_string());

    let items = payload["items"].as_array().expect("items");
    assert_eq!(items.len(), 3);

    assert_eq!(items[0]["employee_id"], EMP_OWNER);
    assert_eq!(items[0]["base_salary"], "5000000");
    assert_eq!(items[0]["allowances"], "0");
    assert_eq!(items[0]["overtime_pay"], "45000");
    assert_eq!(items[0]["deductions"], "15000");
    assert_eq!(items[0]["net_salary"], "5030000");

    assert_eq!(items[1]["employee_id"], EMP_HR);
    assert_eq!(items[1]["base_salary"], "3000000");
    assert_eq!(items[1]["overtime_pay"], "0");
    assert_eq!(items[1]["deductions"], "0");
    assert_eq!(items[1]["net_salary"], "3000000");

    assert_eq!(items[2]["employee_id"], EMP_STAFF);
    assert_eq!(items[2]["base_salary"], "100000");
    assert_eq!(items[2]["deductions"], "150000");
    assert_eq!(items[2]["net_salary"], "-50000");

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": EMP_HR,
            "platform": "flutter",
            "module": "payroll",
            "action": "create_payroll_run",
            "entity_id": run_id
        }),
    )
    .await;
    let item_count = db::query!(
        "SELECT after_data->>'item_count' FROM audit_logs WHERE module = 'payroll' AND action = 'create_payroll_run' AND entity_id = {run_id}"
    )
    .scalar::<String>()
    .await?;
    assert_eq!(item_count.as_deref(), Some("3"));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn list_and_show_runs_enforce_role_sanitization_and_item_scoping(app: Application) -> laravel::Result<()> {
    let tokens = seed_payroll().await?;

    app.get(RUNS).await.assert_unauthorized();
    app.get(RUNS).token(&tokens.nop).await.assert_forbidden();
    app.get(format!("{RUNS}/{MISSING_ID}")).await.assert_unauthorized();
    app.get(format!("{RUNS}/{MISSING_ID}"))
        .token(&tokens.nop)
        .await
        .assert_forbidden();

    app.get(format!("{RUNS}/bukan-uuid"))
        .token(&tokens.hr)
        .await
        .assert_bad_request();
    app.get(format!("{RUNS}/{MISSING_ID}"))
        .token(&tokens.hr)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Payroll run not found." }));

    let run1 = app
        .post(RUNS)
        .token(&tokens.hr)
        .json(json!({ "period_start": "2026-10-01", "period_end": "2026-10-31" }))
        .await;
    run1.assert_created();
    let run1_id = run1.json()["run"]["id"].as_str().unwrap().to_owned();

    db::query!("UPDATE payroll_runs SET finance_account_id = {ACC_DUMMY}::uuid WHERE id = {run1_id}::uuid")
        .update()
        .await?;

    app.travel(5.seconds());
    let run2 = app
        .post(RUNS)
        .token(&tokens.hr)
        .json(json!({ "period_start": "2026-11-01", "period_end": "2026-11-30" }))
        .await;
    run2.assert_created();
    let run2_id = run2.json()["run"]["id"].as_str().unwrap().to_owned();

    let hr_list = app.get(RUNS).token(&tokens.hr).await;
    hr_list.assert_ok();
    let hr_runs = hr_list.json()["runs"].as_array().unwrap().clone();
    assert_eq!(hr_runs.len(), 2);
    assert_eq!(hr_runs[0]["id"], run2_id);
    assert_eq!(hr_runs[0]["total_disbursed"], "8100000");
    assert_eq!(hr_runs[1]["id"], run1_id);
    assert_eq!(hr_runs[1]["finance_account_id"], ACC_DUMMY);

    let staff_list = app.get(RUNS).token(&tokens.staff).await;
    staff_list.assert_ok();
    let staff_runs = staff_list.json()["runs"].as_array().unwrap().clone();
    assert_eq!(staff_runs.len(), 2);
    for r in &staff_runs {
        assert_eq!(r["total_disbursed"], "0");
        assert_eq!(r["finance_account_id"], json!(null));
    }

    let hr_show = app.get(format!("{RUNS}/{run1_id}")).token(&tokens.hr).await;
    hr_show.assert_ok();
    let hr_show_json = hr_show.json();
    assert_eq!(hr_show_json["run"]["total_disbursed"], "8100000");
    assert_eq!(hr_show_json["run"]["finance_account_id"], ACC_DUMMY);
    let hr_items = hr_show_json["items"].as_array().expect("hr items");
    assert_eq!(hr_items.len(), 3);
    assert_eq!(hr_items[0]["employee_code"], "EK-P01");
    assert_eq!(hr_items[0]["full_name"], "Owner Satu");
    assert_eq!(hr_items[0]["email"], "powner@example.test");
    assert_eq!(hr_items[1]["employee_code"], "EK-P02");
    assert_eq!(hr_items[2]["employee_code"], "EK-P03");

    let staff_show = app.get(format!("{RUNS}/{run1_id}")).token(&tokens.staff).await;
    staff_show.assert_ok();
    let staff_show_json = staff_show.json();
    assert_eq!(staff_show_json["run"]["total_disbursed"], "0");
    assert_eq!(staff_show_json["run"]["finance_account_id"], json!(null));
    let staff_items = staff_show_json["items"].as_array().expect("staff items");
    assert_eq!(staff_items.len(), 1);
    assert_eq!(staff_items[0]["employee_id"], EMP_STAFF);
    assert_eq!(staff_items[0]["employee_code"], "EK-P03");
    assert_eq!(staff_items[0]["base_salary"], "100000");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn update_payroll_item_recalculates_net_and_run_total_in_draft_only(app: Application) -> laravel::Result<()> {
    let tokens = seed_payroll().await?;

    db::query!(
        "INSERT INTO attendances (employee_id, attendance_date, status, overtime_minutes, late_minutes) VALUES
         ({EMP_STAFF}::uuid, '2026-11-15'::date, 'late', 0, 150)"
    )
    .insert()
    .await?;

    let created = app
        .post(RUNS)
        .token(&tokens.hr)
        .json(json!({ "period_start": "2026-11-01", "period_end": "2026-11-30" }))
        .await;
    created.assert_created();
    let run_id = created.json()["run"]["id"].as_str().unwrap().to_owned();
    let items = created.json()["items"].as_array().unwrap().clone();
    let hr_item_id = items[1]["id"].as_str().unwrap().to_owned();

    // Seed an audit log baseline to isolate item update audit assertions.
    let other_run_id = "00000000-0000-4000-8000-00000000d155";
    db::query!(
        "INSERT INTO payroll_runs (id, period_start, period_end, status, total_disbursed, created_by)
         VALUES ({other_run_id}::uuid, '2026-09-01'::date, '2026-09-30'::date, 'draft', 0, {EMP_HR}::uuid)"
    )
    .insert()
    .await?;

    app.patch(format!("{RUNS}/{run_id}/items/{hr_item_id}"))
        .json(json!({ "allowances": 250000 }))
        .await
        .assert_unauthorized();
    app.patch(format!("{RUNS}/{run_id}/items/{hr_item_id}"))
        .token(&tokens.staff)
        .json(json!({ "allowances": 250000 }))
        .await
        .assert_forbidden();

    app.patch(format!("{RUNS}/bukan-uuid/items/{hr_item_id}"))
        .token(&tokens.hr)
        .json(json!({ "allowances": 100 }))
        .await
        .assert_bad_request();
    app.patch(format!("{RUNS}/{run_id}/items/bukan-uuid"))
        .token(&tokens.hr)
        .json(json!({ "allowances": 100 }))
        .await
        .assert_bad_request();
    app.patch(format!("{RUNS}/{MISSING_ID}/items/{hr_item_id}"))
        .token(&tokens.hr)
        .json(json!({ "allowances": 100 }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Payroll run not found." }));
    app.patch(format!("{RUNS}/{other_run_id}/items/{hr_item_id}"))
        .token(&tokens.hr)
        .json(json!({ "allowances": 100 }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Payroll item not found." }));

    for (body, field) in [
        (json!({ "allowances": -1 }), "allowances"),
        (json!({ "overtime_pay": "abc" }), "overtime_pay"),
        (json!({ "deductions": null }), "deductions"),
    ] {
        let res = app
            .patch(format!("{RUNS}/{run_id}/items/{hr_item_id}"))
            .token(&tokens.hr)
            .json(body)
            .await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    let updated = app
        .patch(format!("{RUNS}/{run_id}/items/{hr_item_id}"))
        .token(&tokens.hr)
        .json(json!({ "allowances": 250000, "deductions": "50000" }))
        .await;
    updated.assert_ok().assert_json(json!({
        "item": {
            "id": hr_item_id,
            "payroll_run_id": run_id,
            "employee_id": EMP_HR,
            "base_salary": "3000000",
            "allowances": "250000",
            "overtime_pay": "0",
            "deductions": "50000",
            "net_salary": "3200000"
        }
    }));

    // Node recalculates total_disbursed as SQL SUM(net_salary), including EK-P03's -50,000.
    // 5,000,000 + 3,200,000 - 50,000 = 8,150,000.
    app.assert_database_has("payroll_runs", json!({ "id": run_id, "total_disbursed": 8_150_000 }))
        .await;

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": EMP_HR,
            "module": "payroll",
            "action": "update_payroll_item",
            "entity_id": hr_item_id
        }),
    )
    .await;
    let has_snapshots = db::query!(
        "SELECT (before_data IS NOT NULL AND after_data IS NOT NULL) FROM audit_logs WHERE module = 'payroll' AND action = 'update_payroll_item' AND entity_id = {hr_item_id}"
    )
    .scalar::<bool>()
    .await?;
    assert_eq!(has_snapshots, Some(true));

    // Lock run to approved and verify item mutation is rejected without side effects.
    db::query!("UPDATE payroll_runs SET status = 'approved' WHERE id = {run_id}::uuid")
        .update()
        .await?;
    let count_before = db::query!("SELECT count(*)::bigint FROM audit_logs")
        .scalar::<i64>()
        .await?
        .unwrap_or(0);

    app.patch(format!("{RUNS}/{run_id}/items/{hr_item_id}"))
        .token(&tokens.hr)
        .json(json!({ "allowances": 999999 }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Can only modify items while payroll run is draft." }));

    app.assert_database_has("payroll_items", json!({ "id": hr_item_id, "allowances": 250000 }))
        .await;
    app.assert_database_count("audit_logs", count_before as u64).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn approve_run_transitions_draft_to_approved_audits_and_emits_event(app: Application) -> laravel::Result<()> {
    let tokens = seed_payroll().await?;

    let created = app
        .post(RUNS)
        .token(&tokens.hr)
        .json(json!({ "period_start": "2026-11-01", "period_end": "2026-11-30" }))
        .await;
    created.assert_created();
    let run_id = created.json()["run"]["id"].as_str().unwrap().to_owned();

    app.post(format!("{RUNS}/{run_id}/approve")).await.assert_unauthorized();
    app.post(format!("{RUNS}/{run_id}/approve"))
        .token(&tokens.hr)
        .await
        .assert_forbidden();

    app.post(format!("{RUNS}/bad-uuid/approve"))
        .token(&tokens.owner)
        .await
        .assert_bad_request();
    app.post(format!("{RUNS}/{MISSING_ID}/approve"))
        .token(&tokens.owner)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Payroll run not found." }));

    let approved = app.post(format!("{RUNS}/{run_id}/approve")).token(&tokens.owner).await;
    approved.assert_ok().assert_json(json!({
        "run": {
            "id": run_id,
            "status": "approved",
            "approved_by": EMP_OWNER,
            "total_disbursed": "8100000"
        }
    }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": EMP_OWNER,
            "module": "payroll",
            "action": "approve_payroll_run",
            "entity_id": run_id
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:finance",
            "event_type": "payroll_approved",
            "payload": {
                "payroll_run_id": run_id,
                "total_disbursed": "8100000"
            }
        }),
    )
    .await;

    app.post(format!("{RUNS}/{run_id}/approve"))
        .token(&tokens.owner)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Cannot approve payroll run in status approved." }));

    Ok(())
}
