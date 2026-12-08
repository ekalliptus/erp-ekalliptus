mod support;

use laravel::db;
use laravel::testing::prelude::*;
use serde_json::json;

const CALLER: &str = "00000000-0000-4000-8000-00000000b001";
const TARGET: &str = "00000000-0000-4000-8000-00000000b002";
const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000b101";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000b102";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000b103";
const RBAC_UPDATE: &str = "00000000-0000-4000-8000-00000000c001";
const RBAC_VIEW: &str = "00000000-0000-4000-8000-00000000c002";
const FIN_VIEW: &str = "00000000-0000-4000-8000-00000000c003";
const EMPLOYEES: &str = "/api/rbac/employees";
const MISSING: &str = "00000000-0000-4000-8000-00000000b0ff";

async fn seed(caller_role: &str, target_role: &str) -> laravel::Result<String> {
    db::query!("INSERT INTO roles (id, code, name) VALUES ({ROLE_OWNER}::uuid, 'owner', 'Owner'), ({ROLE_STAFF}::uuid, 'staff', 'Staff'), ({ROLE_HR}::uuid, 'hr', 'HR')")
        .insert()
        .await?;
    db::query!("INSERT INTO permissions (id, module, action) VALUES ({RBAC_UPDATE}::uuid, 'rbac', 'update'), ({RBAC_VIEW}::uuid, 'rbac', 'view'), ({FIN_VIEW}::uuid, 'finance', 'view')")
        .insert()
        .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({ROLE_OWNER}::uuid, {RBAC_UPDATE}::uuid), ({ROLE_OWNER}::uuid, {RBAC_VIEW}::uuid), ({ROLE_STAFF}::uuid, {RBAC_UPDATE}::uuid), ({ROLE_STAFF}::uuid, {RBAC_VIEW}::uuid), ({ROLE_HR}::uuid, {RBAC_UPDATE}::uuid)")
        .insert()
        .await?;
    let caller_role_id = if caller_role == "owner" { ROLE_OWNER } else { ROLE_STAFF };
    let target_role_id = match target_role {
        "owner" => ROLE_OWNER,
        "hr" => ROLE_HR,
        _ => ROLE_STAFF,
    };
    db::query!("INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, base_salary) VALUES ({CALLER}::uuid, {caller_role_id}::uuid, 'caller-rbac', 'EK-C01', 'Pemanggil', 'caller@example.test', 1000), ({TARGET}::uuid, {target_role_id}::uuid, 'target-rbac', 'EK-T01', 'Sasaran', 'target@example.test', 2000)")
        .insert()
        .await?;
    Ok(support::session_token("caller-rbac").await)
}

#[laravel::test(app = support::with_sessions)]
async fn patch_updates_only_sent_fields_and_audits_both_snapshots(app: Application) -> laravel::Result<()> {
    let token = seed("owner", "staff").await?;
    let path = format!("{EMPLOYEES}/{TARGET}");
    app.patch(&path)
        .json(json!({ "full_name": "Nama Baru" }))
        .await
        .assert_unauthorized();
    app.patch(&path)
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Minimal satu data karyawan harus dikirim untuk diperbarui." }));
    for (field, value) in [
        ("full_name", json!("A")),
        ("email", json!("bukan")),
        ("role_id", json!("xxxx")),
        ("base_salary", json!(-5)),
        ("is_active", json!("ya")),
        ("avatar_object_key", json!(5)),
    ] {
        let mut body = json!({ "full_name": "Nama Baru" });
        body[field] = value;
        let response = app.patch(&path).token(&token).json(body).await;
        response.assert_bad_request();
        assert!(response.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }
    app.patch(&path)
        .token(&token)
        .json(json!({ "role_id": "00000000-0000-4000-8000-00000000b0ee" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Role yang dipilih tidak ditemukan." }));
    app.assert_database_has("employees", json!({ "id": TARGET, "full_name": "Sasaran" }))
        .await;

    let updated = app.patch(&path).token(&token).header("x-platform", "flutter")
        .json(json!({ "full_name": "  Nama Baru ", "phone": "", "base_salary": "9007199254740993", "avatar_object_key": serde_json::Value::Null }))
        .await;
    updated.assert_ok().assert_json(json!({ "employee": { "id": TARGET, "full_name": "Nama Baru", "phone": "", "base_salary": "9007199254740993",
        "avatar_object_key": null, "employee_code": "EK-T01", "email": "target@example.test", "role_id": ROLE_STAFF, "is_active": true } }));
    let snapshots = db::query!("SELECT before_data->>'full_name' AS b, before_data->>'base_salary' AS bs, after_data->>'full_name' AS a, after_data->>'base_salary' AS as_, after_data->>'phone' AS ap FROM audit_logs WHERE module = 'rbac' AND action = 'update_employee' AND entity_id = {TARGET} AND actor_id = {CALLER}::uuid AND platform = 'flutter'")
        .select_one().await?.expect("audited");
    assert_eq!(snapshots.try_get::<String>("b")?, "Sasaran");
    assert_eq!(snapshots.try_get::<String>("bs")?, "2000");
    assert_eq!(snapshots.try_get::<String>("a")?, "Nama Baru");
    assert_eq!(snapshots.try_get::<String>("as_")?, "9007199254740993");
    assert_eq!(snapshots.try_get::<String>("ap")?, "");
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn patch_guards_owner_accounts_and_the_callers_own_account(app: Application) -> laravel::Result<()> {
    let staff = seed("staff", "owner").await?;
    app.patch(format!("{EMPLOYEES}/{TARGET}"))
        .token(&staff)
        .json(json!({ "full_name": "Ubah" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat mengubah data akun Owner." }));
    db::query!("UPDATE employees SET role_id = {ROLE_STAFF}::uuid WHERE id = {TARGET}::uuid")
        .update()
        .await?;
    app.patch(format!("{EMPLOYEES}/{TARGET}"))
        .token(&staff)
        .json(json!({ "role_id": ROLE_OWNER }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat menetapkan role Owner." }));
    app.assert_database_has(
        "employees",
        json!({ "id": TARGET, "role_id": ROLE_STAFF, "full_name": "Sasaran" }),
    )
    .await;

    db::query!("UPDATE employees SET role_id = {ROLE_OWNER}::uuid WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    let owner = support::session_token("caller-rbac").await;
    app.patch(format!("{EMPLOYEES}/{CALLER}"))
        .token(&owner)
        .json(json!({ "is_active": false }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Anda tidak dapat menonaktifkan akun sendiri." }));
    app.patch(format!("{EMPLOYEES}/{CALLER}"))
        .token(&owner)
        .json(json!({ "role_id": ROLE_STAFF }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Anda tidak dapat menurunkan role Owner milik sendiri." }));

    // A second owner exists but is inactive, so the second is the only active owner the caller may touch.
    db::query!("INSERT INTO employees (id, role_id, employee_code, full_name, email, is_active) VALUES ('00000000-0000-4000-8000-00000000b003'::uuid, {ROLE_OWNER}::uuid, 'EK-O02', 'Owner Kedua', 'owner2@example.test', false)")
        .insert().await?;
    let second = format!("{EMPLOYEES}/00000000-0000-4000-8000-00000000b003");
    // While the caller is an active owner too, the second owner may be switched either way.
    app.patch(&second)
        .token(&owner)
        .json(json!({ "is_active": true }))
        .await
        .assert_ok()
        .assert_json(json!({ "employee": { "is_active": true } }));
    app.patch(&second)
        .token(&owner)
        .json(json!({ "is_active": false }))
        .await
        .assert_ok()
        .assert_json(json!({ "employee": { "is_active": false } }));
    app.patch(&second)
        .token(&owner)
        .json(json!({ "is_active": true }))
        .await
        .assert_ok();

    // The second owner is the only active one once the caller steps back to staff.
    db::query!("UPDATE employees SET role_id = {ROLE_STAFF}::uuid, is_active = true WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    let staff = support::session_token("caller-rbac").await;
    app.patch(&second)
        .token(&staff)
        .json(json!({ "role_id": ROLE_STAFF }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat mengubah data akun Owner." }));
    // An active owner may demote or deactivate another owner, because they themselves keep the role.
    db::query!("UPDATE employees SET role_id = {ROLE_OWNER}::uuid WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    let owner = support::session_token("caller-rbac").await;
    app.patch(&second)
        .token(&owner)
        .json(json!({ "role_id": ROLE_STAFF }))
        .await
        .assert_ok()
        .assert_json(json!({ "employee": { "role_id": ROLE_STAFF, "is_active": true } }));
    app.patch(&second)
        .token(&owner)
        .json(json!({ "role_id": ROLE_OWNER }))
        .await
        .assert_ok();
    app.patch(&second)
        .token(&owner)
        .json(json!({ "is_active": false }))
        .await
        .assert_ok()
        .assert_json(json!({ "employee": { "is_active": false } }));
    app.assert_database_has(
        "employees",
        json!({ "id": "00000000-0000-4000-8000-00000000b003", "role_id": ROLE_OWNER, "is_active": false }),
    )
    .await;

    app.patch(format!("{EMPLOYEES}/{MISSING}"))
        .token(&owner)
        .json(json!({ "full_name": "Nama Valid" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Employee not found." }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn patch_conflicts_report_the_duplicated_field(app: Application) -> laravel::Result<()> {
    let token = seed("owner", "staff").await?;
    let path = format!("{EMPLOYEES}/{TARGET}");
    app.patch(&path)
        .token(&token)
        .json(json!({ "employee_code": "EK-C01" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Kode karyawan sudah digunakan karyawan lain." }));
    app.patch(&path)
        .token(&token)
        .json(json!({ "email": "CALLER@example.test" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Email kerja sudah terdaftar pada karyawan lain." }));
    db::query!("UPDATE employees SET username = 'pemanggil' WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    app.patch(&path)
        .token(&token)
        .json(json!({ "username": "pemanggil" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Username sudah dipakai karyawan lain." }));
    app.assert_database_has(
        "employees",
        json!({ "id": TARGET, "employee_code": "EK-T01", "email": "target@example.test", "username": null }),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn unlink_removes_the_login_and_its_notifications_and_may_issue_a_code(app: Application) -> laravel::Result<()> {
    let token = seed("owner", "staff").await?;
    let path = format!("{EMPLOYEES}/{TARGET}/unlink-auth");
    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform) VALUES ('target-rbac', 'push-token', 'flutter')"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO notifications (recipient_auth_user_id, module, event_type, title, body) VALUES ('target-rbac', 'printer', 'x', 'Untuk target', 'b'), ('caller-rbac', 'printer', 'y', 'Untuk pemanggil', 'b')")
        .insert()
        .await?;

    let unlinked = app.post(&path).token(&token).json(json!({})).await;
    unlinked.assert_ok().assert_json(
        json!({ "ok": true, "employee": { "id": TARGET, "auth_user_id": null, "employee_code": "EK-T01" } }),
    );
    let unlinked = unlinked.json();
    let code = unlinked["claim_code"].as_str().expect("code issued by default");
    assert!(code.starts_with("EK-") && code.len() == 13, "{code}");
    app.assert_database_has("employees", json!({ "id": TARGET, "auth_user_id": null }))
        .await;
    app.assert_database_count("device_tokens", 0).await;
    app.assert_database_count("notifications", 1).await;
    app.assert_database_has("notifications", json!({ "recipient_auth_user_id": "caller-rbac" }))
        .await;
    app.assert_database_has("audit_logs", json!({ "actor_id": CALLER, "module": "rbac", "action": "unlink_employee_auth", "entity_id": TARGET,
        "before_data": { "auth_user_id": "target-rbac" }, "after_data": { "auth_user_id": null, "claim_code_issued": true } })).await;

    db::query!("UPDATE employees SET auth_user_id = 'target-rbac' WHERE id = {TARGET}::uuid")
        .update()
        .await?;
    let again = app
        .post(&path)
        .token(&token)
        .json(json!({ "issue_claim_code": false }))
        .await;
    again.assert_ok();
    assert!(again.json().get("claim_code").is_none());
    app.assert_database_has(
        "employees",
        json!({ "id": TARGET, "auth_user_id": null, "claim_code_hash": null }),
    )
    .await;
    app.post(&path)
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Karyawan ini belum tertaut ke akun login." }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn unlink_and_face_reset_are_limited_to_the_right_roles(app: Application) -> laravel::Result<()> {
    let staff = seed("staff", "staff").await?;
    db::query!("UPDATE employees SET auth_user_id = 'target-rbac', face_enrolled_at = now(), face_reference_selfie_key = 'selfie/x.jpg' WHERE id = {TARGET}::uuid").update().await?;
    app.post(format!("{EMPLOYEES}/{TARGET}/unlink-auth"))
        .token(&staff)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat memutus tautan akun login." }));
    db::query!(
        "DELETE FROM role_permissions WHERE role_id = {ROLE_STAFF}::uuid AND permission_id = {RBAC_UPDATE}::uuid"
    )
    .delete()
    .await?;
    app.delete(format!("{EMPLOYEES}/{TARGET}/face"))
        .token(&staff)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_exact_json(
            json!({ "error": "Forbidden: insufficient permissions.", "required": "rbac:update", "role": "staff" }),
        );
    db::query!("UPDATE employees SET role_id = {ROLE_HR}::uuid WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    let hr = support::session_token("caller-rbac").await;
    app.delete(format!("{EMPLOYEES}/{TARGET}/face"))
        .token(&hr)
        .json(json!({}))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "id": TARGET }));
    app.assert_database_has(
        "employees",
        json!({ "id": TARGET, "face_enrolled_at": null, "face_reference_selfie_key": null, "face_descriptors": null }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": CALLER, "module": "rbac", "action": "reset_employee_face", "entity_id": TARGET,
        "after_data": { "face_enrolled": false } }),
    )
    .await;

    db::query!("UPDATE employees SET role_id = {ROLE_OWNER}::uuid WHERE id = {TARGET}::uuid")
        .update()
        .await?;
    app.delete(format!("{EMPLOYEES}/{TARGET}/face"))
        .token(&hr)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat mereset data wajah akun Owner." }));
    db::query!("UPDATE employees SET role_id = {ROLE_OWNER}::uuid WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    let owner = support::session_token("caller-rbac").await;
    app.post(format!("{EMPLOYEES}/{CALLER}/unlink-auth"))
        .token(&owner)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Anda tidak dapat memutus tautan akun sendiri." }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn role_permissions_can_only_be_replaced_by_an_owner_who_keeps_their_own_access(
    app: Application,
) -> laravel::Result<()> {
    let token = seed("owner", "staff").await?;
    let path = format!("/api/rbac/roles/{ROLE_STAFF}/permissions");
    app.put(&path)
        .json(json!({ "permission_ids": [] }))
        .await
        .assert_unauthorized();
    app.put(&path)
        .token(&token)
        .json(json!({ "permission_ids": "salah" }))
        .await
        .assert_bad_request();
    assert!(
        app.put(&path)
            .token(&token)
            .json(json!({ "permission_ids": ["bukan-uuid"] }))
            .await
            .assert_bad_request()
            .json()["error"]["fieldErrors"]["permission_ids"][0]
            .is_string()
    );
    app.put("/api/rbac/roles/00000000-0000-4000-8000-00000000b0ee/permissions")
        .token(&token)
        .json(json!({ "permission_ids": [] }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Role not found." }));

    let replaced = app
        .put(&path)
        .token(&token)
        .json(json!({ "permission_ids": [FIN_VIEW, RBAC_VIEW] }))
        .await;
    replaced
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "role_id": ROLE_STAFF, "count": 2 }));
    let rows = db::query!("SELECT permission_id::text AS id FROM role_permissions WHERE role_id = {ROLE_STAFF}::uuid ORDER BY permission_id").select_as::<String>().await?;
    assert_eq!(rows, vec![RBAC_VIEW, FIN_VIEW]);
    app.assert_database_has("audit_logs", json!({ "actor_id": CALLER, "module": "rbac", "action": "update_role_permissions", "entity_id": ROLE_STAFF,
        "before_data": [{ "role_id": ROLE_STAFF, "permission_id": RBAC_UPDATE }, { "role_id": ROLE_STAFF, "permission_id": RBAC_VIEW }],
        "after_data": { "permission_ids": [FIN_VIEW, RBAC_VIEW] } })).await;

    app.put(format!("/api/rbac/roles/{ROLE_OWNER}/permissions"))
        .token(&token)
        .json(json!({ "permission_ids": [FIN_VIEW] }))
        .await
        .assert_bad_request()
        .assert_exact_json(
            json!({ "error": "Role Owner wajib mempertahankan izin rbac:view dan rbac:update agar tidak terkunci." }),
        );
    app.put(format!("/api/rbac/roles/{ROLE_OWNER}/permissions"))
        .token(&token)
        .json(json!({ "permission_ids": [RBAC_UPDATE, RBAC_VIEW] }))
        .await
        .assert_ok();

    db::query!(
        "INSERT INTO roles (id, code, name) VALUES ('00000000-0000-4000-8000-00000000b104'::uuid, 'manager', 'Manager')"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ('00000000-0000-4000-8000-00000000b104'::uuid, {RBAC_UPDATE}::uuid)").insert().await?;
    db::query!("UPDATE employees SET role_id = '00000000-0000-4000-8000-00000000b104'::uuid WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    let staff = support::session_token("caller-rbac").await;
    app.put(&path)
        .token(&staff)
        .json(json!({ "permission_ids": [RBAC_UPDATE, RBAC_VIEW] }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: only owner can update role permissions." }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn non_owner_cannot_self_promote_or_grant_superior_role_permissions(app: Application) -> laravel::Result<()> {
    let staff_tok = seed("staff", "hr").await?;

    db::query!("INSERT INTO permissions (module, action) VALUES ('finance', 'approve') ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    let fin_approve_perm =
        db::query!("SELECT id FROM permissions WHERE module = 'finance' AND action = 'approve' LIMIT 1")
            .scalar::<laravel::str::Uuid>()
            .await?
            .expect("finance:approve exists");
    let lead_role = "00000000-0000-4000-8000-00000000b199";
    db::query!("INSERT INTO roles (id, code, name) VALUES ({lead_role}::uuid, 'finance_lead', 'Finance Lead')")
        .insert()
        .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({lead_role}::uuid, {fin_approve_perm})")
        .insert()
        .await?;

    // Non-owner cannot change own role_id even to another role.
    app.patch(format!("{EMPLOYEES}/{CALLER}"))
        .token(&staff_tok)
        .json(json!({ "role_id": ROLE_HR }))
        .await
        .assert_forbidden();

    // Non-owner cannot assign a role containing permissions they do not possess.
    app.patch(format!("{EMPLOYEES}/{TARGET}"))
        .token(&staff_tok)
        .json(json!({ "role_id": lead_role }))
        .await
        .assert_forbidden();

    Ok(())
}
