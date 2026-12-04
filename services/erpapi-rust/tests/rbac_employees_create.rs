mod support;

use laravel::db;
use laravel::testing::prelude::*;
use serde_json::json;

const OWNER: &str = "00000000-0000-4000-8000-00000000aa11";
const STAFF: &str = "00000000-0000-4000-8000-00000000aa12";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000bb12";
const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000bb11";
const EMPLOYEES: &str = "/api/rbac/employees";

async fn seed_with_role(role_code: &str, actions: &[&str]) -> laravel::Result<String> {
    db::query!("INSERT INTO roles (id, code, name) VALUES ({ROLE_OWNER}::uuid, 'owner', 'Owner'), ({ROLE_STAFF}::uuid, 'staff', 'Staff') ON CONFLICT (code) DO NOTHING")
        .insert()
        .await?;
    // The caller signs in as this account; its role is the one that receives `actions`, as production seeds them.
    let caller_role = if role_code == "owner" { ROLE_OWNER } else { ROLE_STAFF };
    db::query!("INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES ({OWNER}::uuid, {caller_role}::uuid, 'creator', 'EK-100', 'Pembuat', 'creator@example.test') ON CONFLICT (id) DO NOTHING")
        .insert()
        .await?;
    db::query!("INSERT INTO employees (id, role_id, employee_code, full_name, email) VALUES ({STAFF}::uuid, {ROLE_STAFF}::uuid, 'EK-101', 'Belum Login', 'belum@example.test') ON CONFLICT (id) DO NOTHING")
        .insert()
        .await?;

    for &action in actions {
        db::query!("INSERT INTO permissions (module, action) VALUES ('rbac', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!("INSERT INTO role_permissions (role_id, permission_id) SELECT r.id, p.id FROM roles r CROSS JOIN permissions p WHERE r.code = {role_code} AND p.module = 'rbac' AND p.action = {action} ON CONFLICT DO NOTHING").insert().await?;
    }
    Ok(support::session_token("creator").await)
}

fn new_employee(code: &str) -> serde_json::Value {
    json!({ "employee_code": code, "full_name": "  Rina  ", "email": "Rina@Example.TEST", "username": "rina",
        "phone": " 0813 ", "role_id": ROLE_STAFF, "base_salary": "9007199254740993", "issue_claim_code": true })
}

#[laravel::test(app = support::with_sessions)]
async fn create_employee_returns_the_claim_code_once_and_audits(app: Application) -> laravel::Result<()> {
    app.post(EMPLOYEES)
        .json(new_employee("EK-200"))
        .await
        .assert_unauthorized();
    let viewer = seed_with_role("staff", &["view"]).await?;
    app.post(EMPLOYEES)
        .token(&viewer)
        .json(new_employee("EK-200"))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.", "required": "rbac:create", "role": "staff"
        }));
    app.assert_database_count("employees", 2).await;

    let creator = seed_with_role("staff", &["create"]).await?;
    let created = app.post(EMPLOYEES).token(&creator).json(new_employee("EK-200")).await;
    created.assert_created().assert_json(json!({ "employee": {
        "employee_code": "EK-200", "full_name": "Rina", "email": "rina@example.test", "username": "rina", "phone": "0813",
        "role_id": ROLE_STAFF, "base_salary": "9007199254740993", "is_active": true, "auth_user_id": null
    }}));
    let created = created.json();
    let code = created["claim_code"].as_str().expect("claim code");
    assert!(code.starts_with("EK-") && code.len() == 13, "{code}");

    let id = created["employee"]["id"].as_str().expect("id").to_owned();
    let stored: String = db::query!("SELECT claim_code_hash FROM employees WHERE id = {id}::uuid")
        .scalar()
        .await?
        .expect("hash stored");
    assert_eq!(stored, app::models::print_device::hash_agent_token(code));
    app.assert_database_has("audit_logs", json!({ "actor_id": OWNER, "platform": "web", "module": "rbac", "action": "create_employee", "entity_id": id,
        "after_data": { "id": id, "employee_code": "EK-200", "full_name": "Rina", "email": "rina@example.test", "username": "rina", "role_id": ROLE_STAFF,
            "base_salary": "9007199254740993", "is_active": true, "claim_code_issued": true } })).await;

    let plain = app.post(EMPLOYEES).token(&creator).json(json!({ "employee_code": "EK-201", "full_name": "Tanpa Kode", "email": "tanpa@example.test", "role_id": ROLE_STAFF, "base_salary": 0 }))
        .await;
    plain.assert_created();
    assert!(plain.json().get("claim_code").is_none());
    assert!(plain.json()["employee"]["claim_code_hash"].is_null());
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn create_employee_rejects_duplicates_and_bad_input_without_writing(app: Application) -> laravel::Result<()> {
    let creator = seed_with_role("staff", &["create"]).await?;
    for (field, value) in [
        ("employee_code", json!("X")),
        ("employee_code", json!("E")),
        ("full_name", json!("A")),
        ("email", json!("rina")),
        ("email", json!(5)),
        ("username", json!("ab")),
        ("username", json!("rina bagus")),
        ("username", json!("rina-bagus")),
        ("phone", json!("123456789012345678901234567890123")),
        ("role_id", json!("bukan-uuid")),
        ("base_salary", json!(-1)),
        ("base_salary", json!(1.5)),
        ("base_salary", json!("12a")),
        ("issue_claim_code", json!("ya")),
    ] {
        let mut body = new_employee("EK-300");
        body[field] = value;
        let response = app.post(EMPLOYEES).token(&creator).json(body).await;
        response.assert_bad_request();
        assert!(
            response.json()["error"]["fieldErrors"][field][0].is_string(),
            "{field}: {}",
            response.text()
        );
    }
    app.post(EMPLOYEES).token(&creator).json(json!({ "employee_code": "EK-300", "full_name": "Rina", "email": "rina@example.test", "role_id": "00000000-0000-4000-8000-00000000ff01", "base_salary": 0 }))
        .await.assert_bad_request().assert_exact_json(json!({ "error": "Role yang dipilih tidak ditemukan." }));
    app.assert_database_count("employees", 2).await;

    let clash = json!({ "employee_code": "EK-310", "full_name": "Rina", "email": "CREATOR@example.test", "role_id": ROLE_STAFF, "base_salary": 0 });
    app.post(EMPLOYEES).token(&creator).json(json!({ "employee_code": "EK-100", "full_name": "Rina", "email": "lain@example.test", "role_id": ROLE_STAFF, "base_salary": 0 }))
        .await.assert_status(409).assert_exact_json(json!({ "error": "Kode karyawan sudah digunakan karyawan lain." }));
    app.post(EMPLOYEES)
        .token(&creator)
        .json(&clash)
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Email kerja sudah terdaftar pada karyawan lain." }));
    let mut clash = clash.clone();
    clash["email"] = json!("lain@example.test");
    db::query!("UPDATE employees SET username = 'pembuat' WHERE id = {OWNER}::uuid")
        .update()
        .await?;
    clash["username"] = json!("pembuat");
    app.post(EMPLOYEES)
        .token(&creator)
        .json(&clash)
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Username sudah dipakai karyawan lain." }));
    app.assert_database_count("employees", 2).await;
    app.assert_database_count("audit_logs", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn only_an_owner_creates_or_issues_codes_for_owner_accounts(app: Application) -> laravel::Result<()> {
    let staff = seed_with_role("staff", &["create", "update"]).await?;
    let mut body = new_employee("EK-400");
    body["role_id"] = json!(ROLE_OWNER);
    app.post(EMPLOYEES)
        .token(&staff)
        .json(&body)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat membuat karyawan dengan role Owner." }));
    app.assert_database_count("employees", 2).await;

    db::query!("UPDATE employees SET role_id = {ROLE_OWNER}::uuid WHERE id = {OWNER}::uuid")
        .update()
        .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) SELECT r.id, p.id FROM roles r CROSS JOIN permissions p WHERE r.code = 'owner' AND p.module = 'rbac' AND p.action IN ('create', 'update')")
        .insert().await?;
    let owner = support::session_token("creator").await;
    let owner_account = app.post(EMPLOYEES).token(&owner).json(&body).await;
    owner_account
        .assert_created()
        .assert_json(json!({ "employee": { "role_id": ROLE_OWNER } }));

    db::query!("DELETE FROM role_permissions WHERE role_id = {ROLE_OWNER}::uuid")
        .delete()
        .await?;
    db::query!("UPDATE employees SET role_id = {ROLE_STAFF}::uuid WHERE id = {OWNER}::uuid")
        .update()
        .await?;
    let owner_id = owner_account.json()["employee"]["id"].as_str().expect("id").to_owned();
    let path = format!("{EMPLOYEES}/{owner_id}/claim-code");
    app.post(&path)
        .token(&staff)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_exact_json(
            json!({ "error": "Forbidden: hanya Owner yang dapat membuat kode aktivasi untuk akun Owner." }),
        );
    let hash_before: Option<String> = db::query!("SELECT claim_code_hash FROM employees WHERE id = {owner_id}::uuid")
        .scalar()
        .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) SELECT r.id, p.id FROM roles r CROSS JOIN permissions p WHERE r.code = 'owner' AND p.module = 'rbac' AND p.action = 'update'").insert().await?;
    db::query!("UPDATE employees SET role_id = {ROLE_OWNER}::uuid WHERE id = {OWNER}::uuid")
        .update()
        .await?;
    let owner = support::session_token("creator").await;
    app.post(&path).token(&owner).json(json!({})).await.assert_ok();
    let hash_after: String = db::query!("SELECT claim_code_hash FROM employees WHERE id = {owner_id}::uuid")
        .scalar()
        .await?
        .expect("owner can issue");
    assert_ne!(
        Some(hash_after),
        hash_before,
        "staff must not be able to rotate an owner's code"
    );
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn claim_code_is_issued_once_and_only_for_unlinked_accounts(app: Application) -> laravel::Result<()> {
    let token = seed_with_role("staff", &["update"]).await?;
    let path = format!("{EMPLOYEES}/{STAFF}/claim-code");
    db::query!("UPDATE employees SET auth_user_id = 'linked' WHERE id = {STAFF}::uuid")
        .update()
        .await?;
    app.post(&path).await.assert_unauthorized();
    app.post("/api/rbac/employees/00000000-0000-4000-8000-00000000ffff/claim-code")
        .token(&token)
        .json(json!({}))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Employee not found." }));
    app.post(&path).token(&token).json(json!({})).await.assert_status(409).assert_exact_json(json!({
        "error": "Karyawan ini sudah tertaut ke akun login. Putus tautan akun terlebih dahulu bila perlu aktivasi ulang." }));

    db::query!("UPDATE employees SET auth_user_id = NULL WHERE id = {STAFF}::uuid")
        .update()
        .await?;
    let issued = app
        .post(&path)
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({}))
        .await;
    issued
        .assert_ok()
        .assert_json(json!({ "email": "belum@example.test", "full_name": "Belum Login" }));
    let issued = issued.json();
    let code = issued["code"].as_str().expect("code");
    assert!(code.starts_with("EK-") && code.len() == 13, "{code}");
    let stored: String = db::query!("SELECT claim_code_hash FROM employees WHERE id = {STAFF}::uuid")
        .scalar()
        .await?
        .expect("hash");
    assert_eq!(stored, app::models::print_device::hash_agent_token(code));
    app.assert_database_has("audit_logs", json!({ "actor_id": OWNER, "platform": "flutter", "module": "rbac", "action": "generate_claim_code", "entity_id": STAFF, "after_data": { "email": "belum@example.test" } })).await;
    Ok(())
}
