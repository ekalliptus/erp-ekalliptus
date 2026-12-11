mod support;

use laravel::db;
use laravel::testing::prelude::*;
use serde_json::json;

const OWNER_ROLE: &str = "00000000-0000-4000-8000-0000000000a1";
const STAFF_ROLE: &str = "00000000-0000-4000-8000-0000000000a2";
const FINANCE_VIEW: &str = "00000000-0000-4000-8000-0000000000b1";
const ATTENDANCE_APPROVE: &str = "00000000-0000-4000-8000-0000000000b2";
const EMPLOYEE: &str = "00000000-0000-4000-8000-0000000000c1";
const ACCOUNT: &str = "11111111-1111-4111-8111-111111111111";

/// Links the auth account `auth_user_id` to an employee who has `role_code` with `permissions`.
async fn given_an_employee(
    auth_user_id: Option<&str>,
    role_code: &str,
    permissions: &[(&str, &str, &str)],
    is_active: bool,
) -> laravel::Result<()> {
    let (role_id, role_name) = match role_code {
        "owner" => (OWNER_ROLE, "Owner"),
        _ => (STAFF_ROLE, "Staff"),
    };

    db::query!("INSERT INTO roles (id, code, name) VALUES ({role_id}::uuid, {role_code}, {role_name}) ON CONFLICT (id) DO NOTHING")
        .insert()
        .await?;

    for &(permission_id, module, action) in permissions {
        db::query!("INSERT INTO permissions (id, module, action) VALUES ({permission_id}::uuid, {module}, {action}) ON CONFLICT (id) DO NOTHING")
            .insert()
            .await?;
        db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({role_id}::uuid, {permission_id}::uuid) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
    }

    db::query!(
        "INSERT INTO employees (id, auth_user_id, role_id, employee_code, full_name, email, username, base_salary, is_active)
         VALUES ({EMPLOYEE}::uuid, {auth_user_id}, {role_id}::uuid, 'EK-TST-1', 'Pengujiconto Uji', 'pengujiconto@example.test', 'pengujiconto', 5000000, {is_active})"
    )
    .insert()
    .await?;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn a_request_without_a_session_token_is_unauthorized(app: Application) {
    app.get("/api/me").await.assert_unauthorized();
}

#[laravel::test(app = support::with_sessions)]
async fn a_session_token_signed_with_another_secret_is_unauthorized(app: Application) {
    let token = support::signed(
        "wrong-secret-000000000000000000000000",
        support::session_claims(ACCOUNT).await,
    );

    app.get("/api/me").token(&token).await.assert_unauthorized();
}

#[laravel::test(app = support::with_sessions)]
async fn a_session_token_for_an_account_no_employee_is_linked_to_is_forbidden(app: Application) -> laravel::Result<()> {
    app.get("/api/me")
        .token(&support::session_token(ACCOUNT).await)
        .await
        .assert_forbidden()
        .assert_json(json!({
            "message": "Forbidden: belum ada karyawan yang terklaim untuk akun ini. Gunakan kode aktivasi."
        }));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn a_deactivated_employee_is_forbidden(app: Application) -> laravel::Result<()> {
    given_an_employee(Some(ACCOUNT), "staff", &[], false).await?;

    app.get("/api/me")
        .token(&support::session_token(ACCOUNT).await)
        .await
        .assert_forbidden()
        .assert_json(json!({ "message": "Forbidden: employee account is deactivated." }));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn an_owner_sees_their_employee_record_and_every_owner_permission(app: Application) -> laravel::Result<()> {
    given_an_employee(Some(ACCOUNT), "owner", &[], true).await?;

    app.get("/api/me")
        .token(&support::session_token(ACCOUNT).await)
        .header("x-platform", "flutter")
        .await
        .assert_ok()
        .assert_json(json!({
            "employee": {
                "id": EMPLOYEE,
                "auth_user_id": ACCOUNT,
                "role_id": OWNER_ROLE,
                "employee_code": "EK-TST-1",
                "full_name": "Pengujiconto Uji",
                "email": "pengujiconto@example.test",
                "username": "pengujiconto",
                "phone": null,
                "base_salary": "5000000",
                "is_active": true,
                "avatar_object_key": null,
                "avatar_url": null,
            },
            "role": "owner",
            "role_name": "Owner",
            "role_description": "",
            "permissions": [
                "ai:approve",
                "ai:create",
                "ai:delete",
                "ai:export",
                "ai:update",
                "ai:view",
                "blog:approve",
                "blog:create",
                "blog:delete",
                "blog:export",
                "blog:update",
                "blog:view",
                "portfolio:approve",
                "portfolio:create",
                "portfolio:delete",
                "portfolio:export",
                "portfolio:update",
                "portfolio:view",
                "printer:approve",
                "printer:create",
                "printer:delete",
                "printer:export",
                "printer:maintain",
                "printer:update",
                "printer:view",
            ],
            "platform": "flutter",
        }));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn dashboard_kpis_show_a_role_only_what_its_permissions_allow(app: Application) -> laravel::Result<()> {
    given_an_employee(
        Some(ACCOUNT),
        "staff",
        &[
            (FINANCE_VIEW, "finance", "view"),
            (ATTENDANCE_APPROVE, "attendance", "approve"),
        ],
        true,
    )
    .await?;
    db::query!("INSERT INTO finance_accounts (name, type, balance) VALUES ('Kas Uji', 'cash', 150000)")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO finance_accounts (name, type, balance, is_active) VALUES ('Kas Nonaktif', 'cash', 999999, false)"
    )
    .insert()
    .await?;

    for date in ["2026-12-01", "2026-12-02"] {
        db::query!("INSERT INTO attendances (employee_id, attendance_date, approval_status) VALUES ({EMPLOYEE}::uuid, {date}::date, 'pending')")
            .insert()
            .await?;
    }

    db::query!("INSERT INTO payroll_runs (period_start, period_end, created_by) VALUES ('2026-11-01', '2026-11-30', {EMPLOYEE}::uuid)")
        .insert()
        .await?;

    app.get("/api/me")
        .token(&support::session_token(ACCOUNT).await)
        .await
        .assert_ok()
        .assert_json(json!({
            "role": "staff",
            "permissions": ["attendance:approve", "finance:view"],
            "platform": "web",
            "kpis": {
                "total_cash_balance": "150000",
                "low_stock_alerts": 0,
                "pending_attendance_approvals": 2,
                "draft_payroll_runs": 0,
            }
        }));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn dashboard_kpis_count_draft_payroll_runs_for_an_owner(app: Application) -> laravel::Result<()> {
    given_an_employee(Some(ACCOUNT), "owner", &[], true).await?;
    db::query!("INSERT INTO payroll_runs (period_start, period_end, created_by) VALUES ('2026-11-01', '2026-11-30', {EMPLOYEE}::uuid)")
        .insert()
        .await?;

    app.get("/api/me")
        .token(&support::session_token(ACCOUNT).await)
        .await
        .assert_ok()
        .assert_json_path("kpis.draft_payroll_runs", 1);

    Ok(())
}
