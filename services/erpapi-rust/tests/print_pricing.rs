mod support;

use laravel::db;
use laravel::testing::prelude::*;

const PRICING: &str = "/api/print/pricing";
const ACTOR: &str = "00000000-0000-4000-8000-000000000091";

async fn pricing_user(action: &str) -> laravel::Result<String> {
    db::query!("INSERT INTO roles (code, name) VALUES ('staff','Staff')")
        .insert()
        .await?;
    db::query!("INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
        SELECT {ACTOR}::uuid, id, 'operator', 'EK-PRICE', 'Operator', 'operator@example.test' FROM roles WHERE code = 'staff'").insert().await?;
    db::query!("INSERT INTO permissions (module, action) VALUES ('printer', {action})")
        .insert()
        .await?;
    db::query!("INSERT INTO role_permissions SELECT r.id, p.id FROM roles r CROSS JOIN permissions p WHERE r.code='staff' AND p.module='printer' AND p.action={action}").insert().await?;
    Ok(support::session_token("operator").await)
}

#[laravel::test(app = support::with_sessions)]
async fn put_requires_printer_update(app: Application) -> laravel::Result<()> {
    let body = json!({"paper_size":"a4","color_mode":"mono","price_per_page":500});
    app.put(PRICING).json(body.clone()).await.assert_unauthorized();
    let token = pricing_user("view").await?;
    app.put(PRICING)
        .token(&token)
        .json(&body)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error":"Forbidden: insufficient permissions.","required":"printer:update","role":"staff"
        }));
    app.assert_database_count("print_pricing_rules", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn put_upserts_exact_rupiah_and_audits_both_snapshots(app: Application) -> laravel::Result<()> {
    let token = pricing_user("update").await?;
    let first = app.put(PRICING).token(&token).header("x-platform", "flutter").json(json!({
        "paper_size":"a4", "color_mode":"mono", "price_per_page":" 9007199254740993 ", "updated_by": "client-supplied"
    })).await;
    first.assert_ok().assert_json(json!({"pricing_rule": {"paper_size":"a4", "color_mode":"mono", "price_per_page":"9007199254740993", "duplex_discount_per_page":"0", "currency":"IDR", "is_active":true, "updated_by":ACTOR}}));
    let created = first.json()["pricing_rule"].clone();
    let second = app.put(PRICING).token(&token).json(json!({"paper_size":"a4", "color_mode":"mono", "price_per_page":800, "duplex_discount_per_page":"50", "is_active":false})).await;
    second.assert_ok().assert_json(json!({"pricing_rule":{"id":created["id"],"price_per_page":"800","duplex_discount_per_page":"50","is_active":false}}));
    app.assert_database_count("print_pricing_rules", 1).await;
    app.assert_database_count("audit_logs", 2).await;
    let audits = db::query!("SELECT jsonb_build_object('actor', actor_id,'platform',platform,'entity',entity_id,'before',before_data,'after',after_data)::text FROM audit_logs WHERE module='printer' AND action='update_pricing_rule' ORDER BY (before_data IS NOT NULL)").select_as::<String>().await?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&audits[0])?,
        json!({"actor":ACTOR,"platform":"flutter","entity":created["id"],"before":null,"after":created})
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&audits[1])?,
        json!({"actor":ACTOR,"platform":"web","entity":created["id"],"before":created,"after":second.json()["pricing_rule"]})
    );
    app.assert_database_has("erp_events", json!({"channel":"erp:printer","event_type":"pricing_updated","payload":{"paper_size":"a4","color_mode":"mono","price_per_page":"800"}})).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn invalid_prices_never_write(app: Application) -> laravel::Result<()> {
    let token = pricing_user("update").await?;
    for (field, value) in [
        ("paper_size", json!("a3")),
        ("color_mode", json!("auto")),
        ("price_per_page", json!(1.5)),
        ("price_per_page", json!("9223372036854775808")),
        ("duplex_discount_per_page", json!(-1)),
        ("is_active", json!(null)),
    ] {
        let mut body = json!({"paper_size":"a4","color_mode":"mono","price_per_page":0});
        body[field] = value;
        let response = app.put(PRICING).token(&token).json(body).await;
        response.assert_bad_request();
        assert!(response.json()["error"]["fieldErrors"][field][0].is_string());
    }
    app.assert_database_count("print_pricing_rules", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    app.assert_database_count("erp_events", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn failed_audit_rolls_back_the_price(app: Application) -> laravel::Result<()> {
    let token = pricing_user("update").await?;
    db::query!(
        "INSERT INTO print_pricing_rules(paper_size,color_mode,price_per_page) VALUES ('a4','mono',500);
        ALTER TABLE audit_logs ADD CONSTRAINT reject_test_audit CHECK (action <> 'update_pricing_rule')"
    )
    .unprepared()
    .await?;
    app.put(PRICING)
        .token(&token)
        .json(json!({"paper_size":"a4","color_mode":"mono","price_per_page":600}))
        .await
        .assert_internal_server_error();
    app.assert_database_has(
        "print_pricing_rules",
        json!({"paper_size":"a4","color_mode":"mono","price_per_page":500}),
    )
    .await;
    app.assert_database_count("audit_logs", 0).await;
    app.assert_database_count("erp_events", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn only_a_printer_viewer_can_read_the_full_ordered_price_list(app: Application) -> laravel::Result<()> {
    let path = "/api/print/pricing";
    app.get(path).await.assert_unauthorized();

    db::query!(
        "INSERT INTO roles (code, name) VALUES ('staff', 'Staff');
        INSERT INTO employees (role_id, auth_user_id, employee_code, full_name, email)
        SELECT id, 'pricing-user', 'EK-TEST', 'Test', 'pricing@example.test' FROM roles WHERE code = 'staff'"
    )
    .unprepared()
    .await?;
    let token = support::session_token("pricing-user").await;
    app.get(path)
        .token(&token)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.", "required": "printer:view", "role": "staff"
        }));

    db::query!("INSERT INTO permissions (module, action) VALUES ('printer', 'view');
        INSERT INTO role_permissions (role_id, permission_id)
        SELECT r.id, p.id FROM roles r, permissions p WHERE r.code = 'staff' AND p.module = 'printer' AND p.action = 'view'")
        .unprepared().await?;
    app.get(path)
        .token(&token)
        .await
        .assert_ok()
        .assert_exact_json(json!({"pricing_rules": []}));

    db::query!(
        "INSERT INTO print_pricing_rules (paper_size, color_mode, price_per_page, duplex_discount_per_page, is_active)
        VALUES ('f4','mono',9007199254740993,200,true), ('a4','mono',500,0,true), ('a4','color',1500,150,false)"
    )
    .insert()
    .await?;
    app.get(path).token(&token).await.assert_ok().assert_json_count_at("pricing_rules", 3)
        .assert_json(json!({"pricing_rules": [
            {"paper_size":"a4", "color_mode":"color", "price_per_page":"1500", "duplex_discount_per_page":"150", "currency":"IDR", "is_active":false, "updated_by":null},
            {"paper_size":"a4", "color_mode":"mono", "price_per_page":"500"},
            {"paper_size":"f4", "color_mode":"mono", "price_per_page":"9007199254740993"}
        ]})).assert_json_path_where("pricing_rules.0.updated_at", |s: String| s.parse::<laravel::time::Timestamp>().is_ok());
    Ok(())
}
