mod support;

use laravel::db;
use laravel::testing::prelude::*;
use serde_json::json;

const OWNER: &str = "00000000-0000-4000-8000-00000000aa01";
const STAFF: &str = "00000000-0000-4000-8000-00000000aa02";
const HR: &str = "00000000-0000-4000-8000-00000000aa03";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000bb02";
const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000bb01";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000bb03";
const VIEW: &str = "00000000-0000-4000-8000-00000000cc01";
const ROLE_UPDATE: &str = "00000000-0000-4000-8000-00000000cc02";

async fn seed() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO roles (id, code, name, description) VALUES
        ({ROLE_OWNER}::uuid, 'owner', 'Owner', 'Pemilik'),
        ({ROLE_STAFF}::uuid, 'staff', 'Staff', ''),
        ({ROLE_HR}::uuid, 'hr', 'HR', 'SDM')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO permissions (id, module, action) VALUES
        ({VIEW}::uuid, 'rbac', 'view'), ({ROLE_UPDATE}::uuid, 'rbac', 'update'),
        ('00000000-0000-4000-8000-00000000cc03'::uuid, 'finance', 'view')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
        SELECT r.id, p.id FROM roles r CROSS JOIN permissions p WHERE r.code = 'owner'"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({ROLE_STAFF}::uuid, {VIEW}::uuid), ({ROLE_STAFF}::uuid, '00000000-0000-4000-8000-00000000cc03'::uuid)")
    .insert()
    .await?;
    db::query!("INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, username, phone, base_salary, claim_code_hash, face_enrolled_at) VALUES
        ({OWNER}::uuid, {ROLE_OWNER}::uuid, 'owner-rbac', 'EK-001', 'Pemilik', 'owner-rbac@example.test', 'pemilik', NULL, 5000000, NULL, NULL),
        ({STAFF}::uuid, {ROLE_STAFF}::uuid, 'staff-rbac', 'EK-002', 'Staf', 'STAFF-RBAC@EXAMPLE.TEST', 'staf', '0812', 3000000, 'abc', '2026-11-01T00:00:00Z'),
        ({HR}::uuid, {ROLE_HR}::uuid, NULL, 'EK-003', 'SDM', 'hr-rbac@example.test', NULL, NULL, 0, NULL, NULL)")
    .insert()
    .await?;
    Ok(())
}

async fn staff_token() -> laravel::Result<String> {
    seed().await?;
    Ok(support::session_token("staff-rbac").await)
}

#[laravel::test(app = support::with_sessions)]
async fn roles_and_permissions_require_rbac_view_and_list_in_order(app: Application) -> laravel::Result<()> {
    app.get("/api/rbac/roles").await.assert_unauthorized();
    let token = staff_token().await?;
    app.get("/api/rbac/roles")
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({ "roles": [
            { "id": ROLE_HR, "code": "hr", "name": "HR", "permissions": [] },
            { "id": ROLE_OWNER, "code": "owner", "permissions": [
                { "id": "00000000-0000-4000-8000-00000000cc03", "module": "finance", "action": "view" },
                { "id": "00000000-0000-4000-8000-00000000cc09", "module": "printer", "action": "maintain" },
                { "id": ROLE_UPDATE, "module": "rbac", "action": "update" },
                { "id": VIEW, "module": "rbac", "action": "view" }
            ]},
            { "id": ROLE_STAFF, "code": "staff", "permissions": [
                { "id": "00000000-0000-4000-8000-00000000cc03" },
                { "id": VIEW }
            ]}
        ]}));
    app.get("/api/rbac/permissions")
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({ "permissions": [
            { "module": "finance", "action": "view" }, { "module": "printer", "action": "maintain" },
            { "module": "rbac", "action": "update" }, { "module": "rbac", "action": "view" }
        ]}));

    db::query!("DELETE FROM role_permissions WHERE permission_id = {VIEW}::uuid")
        .delete()
        .await?;
    app.get("/api/rbac/roles")
        .token(&token)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.", "required": "rbac:view", "role": "staff"
        }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn employees_list_hides_secret_hashes_and_flags_enrollment(app: Application) -> laravel::Result<()> {
    let token = staff_token().await?;
    app.get("/api/rbac/employees").token(&token).await.assert_ok().assert_json(json!({ "employees": [
        { "id": OWNER, "role_code": "owner", "role_name": "Owner", "employee_code": "EK-001", "full_name": "Pemilik",
          "email": "owner-rbac@example.test", "username": "pemilik", "phone": null, "base_salary": "5000000",
          "is_active": true, "has_claim_code": false, "face_enrolled": false, "face_enrolled_at": null, "avatar_object_key": null },
        { "id": STAFF, "role_code": "staff", "employee_code": "EK-002", "email": "STAFF-RBAC@EXAMPLE.TEST", "phone": "0812",
          "base_salary": "3000000", "has_claim_code": true, "face_enrolled": true },
        { "id": HR, "role_code": "hr", "employee_code": "EK-003", "username": null, "base_salary": "0" }
    ]}));
    let response = app.get("/api/rbac/employees").token(&token).await;
    response
        .assert_json_missing_path("employees.0.claim_code_hash")
        .assert_json_missing_path("employees.1.claim_code_hash")
        .assert_json_missing_path("employees.0.face_descriptors")
        .assert_json_missing_path("employees.0.role_id");
    assert!(response.json()["employees"][1]["face_enrolled_at"].is_string());
    assert!(response.json()["employees"][0]["created_at"].is_string());
    Ok(())
}
