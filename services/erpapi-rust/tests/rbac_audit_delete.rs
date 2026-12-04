mod support;

use laravel::db;
use laravel::testing::prelude::*;
use serde_json::json;

const CALLER: &str = "00000000-0000-4000-8000-00000000c001";
const TARGET: &str = "00000000-0000-4000-8000-00000000c002";
const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000d001";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000d002";
const RBAC_DELETE: &str = "00000000-0000-4000-8000-00000000e001";
const AUDIT_VIEW: &str = "00000000-0000-4000-8000-00000000e002";
const EMPLOYEES: &str = "/api/rbac/employees";

async fn seed(caller_role: &str, actions: &[&str]) -> laravel::Result<String> {
    db::query!("INSERT INTO roles (id, code, name) VALUES ({ROLE_OWNER}::uuid, 'owner', 'Owner'), ({ROLE_STAFF}::uuid, 'staff', 'Staff') ON CONFLICT (code) DO NOTHING")
        .insert()
        .await?;
    let role_id = if caller_role == "owner" { ROLE_OWNER } else { ROLE_STAFF };
    db::query!("INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES ({CALLER}::uuid, {role_id}::uuid, 'caller-del', 'EK-D01', 'Pemanggil', 'caller@example.test'), ({TARGET}::uuid, {ROLE_STAFF}::uuid, 'target-del', 'EK-D02', 'Sasaran', 'target@example.test')")
        .insert()
        .await?;
    for (module, action, id) in [("rbac", "delete", RBAC_DELETE), ("audit", "view", AUDIT_VIEW)] {
        if !actions.contains(&action) {
            continue;
        }
        db::query!("INSERT INTO permissions (id, module, action) VALUES ({id}::uuid, {module}, {action}) ON CONFLICT DO NOTHING").insert().await?;
        db::query!("INSERT INTO role_permissions (role_id, permission_id) SELECT r.id, p.id FROM roles r CROSS JOIN permissions p WHERE r.code = {caller_role} AND p.module = {module} AND p.action = {action} ON CONFLICT DO NOTHING")
            .insert()
            .await?;
    }
    Ok(support::session_token("caller-del").await)
}

#[laravel::test(app = support::with_sessions)]
async fn delete_requires_owner_and_refuses_self_or_history(app: Application) -> laravel::Result<()> {
    app.delete(format!("{EMPLOYEES}/{TARGET}")).await.assert_unauthorized();
    let staff = seed("staff", &["delete"]).await?;
    app.delete(format!("{EMPLOYEES}/{TARGET}"))
        .token(&staff)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat menghapus karyawan." }));
    app.delete(format!("{EMPLOYEES}/{CALLER}"))
        .token(&staff)
        .await
        .assert_forbidden();
    db::query!("UPDATE employees SET role_id = {ROLE_OWNER}::uuid WHERE id = {CALLER}::uuid")
        .update()
        .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({ROLE_OWNER}::uuid, {RBAC_DELETE}::uuid) ON CONFLICT DO NOTHING").insert().await?;
    let owner = support::session_token("caller-del").await;
    app.delete(format!("{EMPLOYEES}/{CALLER}"))
        .token(&owner)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Anda tidak dapat menghapus akun sendiri." }));
    app.delete(format!("{EMPLOYEES}/00000000-0000-4000-8000-00000000c0ff"))
        .token(&owner)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Employee not found." }));

    db::query!("INSERT INTO device_tokens (auth_user_id, token, platform) VALUES ('target-del', 'tok-1', 'flutter')")
        .insert()
        .await?;
    db::query!("INSERT INTO notifications (recipient_auth_user_id, actor_employee_id, module, event_type, title, body) VALUES ('target-del', NULL, 'printer', 'a', 'Untuk target', 'b'), ('caller-del', {TARGET}::uuid, 'printer', 'b', 'Dibuat target', 'c'), ('caller-del', NULL, 'printer', 'c', 'Lain', 'd')")
        .insert()
        .await?;
    app.delete(format!("{EMPLOYEES}/{TARGET}"))
        .token(&owner)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "mode": "deleted", "employee_id": TARGET }));
    app.assert_database_missing("employees", json!({ "id": TARGET })).await;
    app.assert_database_count("device_tokens", 0).await;
    app.assert_database_count("notifications", 1).await;
    let audit = db::query!("SELECT actor_id::text AS actor_id, module, action, entity_id, before_data->>'employee_code' AS code, before_data->>'full_name' AS name, before_data->>'base_salary' AS salary, after_data IS NULL AS cleared FROM audit_logs WHERE action = 'delete_employee'")
        .select_one().await?.expect("audited");
    assert_eq!(audit.try_get::<String>("actor_id")?, CALLER);
    assert_eq!(audit.try_get::<String>("module")?, "rbac");
    assert_eq!(audit.try_get::<String>("entity_id")?, TARGET);
    assert_eq!(audit.try_get::<String>("code")?, "EK-D02");
    assert_eq!(audit.try_get::<String>("name")?, "Sasaran");
    assert_eq!(audit.try_get::<String>("salary")?, "0");
    assert!(audit.try_get::<bool>("cleared")?);
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn delete_is_refused_while_the_employee_has_history(app: Application) -> laravel::Result<()> {
    let _token = seed("owner", &["delete"]).await?;
    let owner = support::session_token("caller-del").await;
    let warehouse = "00000000-0000-4000-8000-00000000d101";
    let item = "00000000-0000-4000-8000-00000000d102";
    db::query!("INSERT INTO warehouses (id, name) VALUES ({warehouse}::uuid, 'Gudang Uji')")
        .insert()
        .await?;
    db::query!("INSERT INTO inventory_items (id, sku, name) VALUES ({item}::uuid, 'SKU-RIWAYAT', 'Barang Uji')")
        .insert()
        .await?;
    db::query!("INSERT INTO stock_movements (warehouse_id, item_id, movement_type, qty_delta, created_by) VALUES ({warehouse}::uuid, {item}::uuid, 'in', 1, {TARGET}::uuid)")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action) VALUES ({TARGET}::uuid, 'web', 'finance', 'x')"
    )
    .insert()
    .await?;
    let refused = app.delete(format!("{EMPLOYEES}/{TARGET}")).token(&owner).await;
    refused.assert_status(409).assert_exact_json(json!({
        "error": "Karyawan memiliki riwayat operasional sehingga tidak dapat dihapus permanen. Nonaktifkan akun sebagai gantinya.",
        "can_deactivate": true,
        "references": { "stock_movements": 1, "audit_logs": 1 }
    }));
    app.assert_database_has("employees", json!({ "id": TARGET })).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn audit_logs_list_newest_first_with_actor_and_module_filter(app: Application) -> laravel::Result<()> {
    app.get("/api/rbac/audit-logs").await.assert_unauthorized();
    let token = seed("owner", &["view"]).await?;
    db::query!("INSERT INTO permissions (id, module, action) VALUES ('00000000-0000-4000-8000-00000000e003'::uuid, 'finance', 'view') ON CONFLICT DO NOTHING").insert().await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) VALUES ({ROLE_OWNER}::uuid, '00000000-0000-4000-8000-00000000e003'::uuid)").insert().await?;
    let older = "2026-12-01T00:00:00Z".parse::<laravel::time::Timestamp>()?;
    let newer = "2026-12-02T00:00:00Z".parse::<laravel::time::Timestamp>()?;
    let amount = json!({ "amount": "5" });
    let ok = json!({ "ok": true });
    db::query!("INSERT INTO audit_logs (id, actor_id, platform, module, action, entity_id, before_data, after_data, created_at) VALUES
        ('00000000-0000-4000-8000-00000000f001'::uuid, {CALLER}::uuid, 'web', 'finance', 'older', 'e1', NULL, {amount}, {older}),
        ('00000000-0000-4000-8000-00000000f002'::uuid, NULL, 'system', 'printer', 'newer', 'e2', NULL, {ok}, {newer}),
        ('00000000-0000-4000-8000-00000000f003'::uuid, {TARGET}::uuid, 'flutter', 'finance', 'mid', 'e3', NULL, NULL, {older})")
    .insert()
    .await?;

    app.get("/api/rbac/audit-logs").token(&token).await.assert_ok().assert_json(json!({ "audit_logs": [
        { "id": "00000000-0000-4000-8000-00000000f002", "actor_id": null, "actor_name": null, "actor_email": null, "platform": "system", "module": "printer", "action": "newer", "entity_id": "e2", "after_data": { "ok": true } },
        { "id": "00000000-0000-4000-8000-00000000f003", "actor_id": TARGET, "actor_name": "Sasaran", "actor_email": "target@example.test", "platform": "flutter", "module": "finance", "action": "mid", "after_data": null },
        { "id": "00000000-0000-4000-8000-00000000f001", "actor_id": CALLER, "actor_name": "Pemanggil", "actor_email": "caller@example.test", "module": "finance", "action": "older", "before_data": null, "after_data": { "amount": "5" } }
    ]}));
    app.get("/api/rbac/audit-logs?module=finance").token(&token).await.assert_ok().assert_json_count_at("audit_logs", 2)
        .assert_json(json!({ "audit_logs": [ { "id": "00000000-0000-4000-8000-00000000f003" }, { "id": "00000000-0000-4000-8000-00000000f001" } ] }));
    app.get("/api/rbac/audit-logs?limit=1")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("audit_logs", 1);
    app.get("/api/rbac/audit-logs?limit=999")
        .token(&token)
        .await
        .assert_ok();
    assert_eq!(
        db::query!("SELECT count(*)::int AS c FROM audit_logs")
            .scalar::<i32>()
            .await?,
        Some(3)
    );

    db::query!("DELETE FROM role_permissions WHERE permission_id = {AUDIT_VIEW}::uuid")
        .delete()
        .await?;
    app.get("/api/rbac/audit-logs")
        .token(&token)
        .await
        .assert_forbidden()
        .assert_exact_json(
            json!({ "error": "Forbidden: insufficient permissions.", "required": "audit:view", "role": "owner" }),
        );
    Ok(())
}
