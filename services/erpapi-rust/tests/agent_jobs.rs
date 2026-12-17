mod support;

use app::models::print_device::hash_agent_token;
use laravel::db;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const JOBS: &str = "/api/print-agent/jobs";
const INGEST: &str = "/api/print-agent/jobs/ingest";
const HEADER: &str = "x-print-agent-token";
const TOKEN: &str = "dummy-print-agent-token-a";
const OTHER_TOKEN: &str = "dummy-print-agent-token-b";
const DEVICE: &str = "11111111-1111-4111-8111-111111111101";
const OTHER: &str = "11111111-1111-4111-8111-111111111102";
const JOB: &str = "22222222-2222-4222-8222-222222222201";
const APPROVER: &str = "33333333-3333-4333-8333-333333333301";
const ACCOUNT: &str = "44444444-4444-4444-8444-444444444401";

async fn device(id: &str, token: &str) -> laravel::Result<()> {
    let hash = hash_agent_token(token);
    db::query!(
        "INSERT INTO print_devices (id, device_name, agent_token_hash) VALUES ({id}::uuid, 'Test bridge', {hash})"
    )
    .insert()
    .await?;
    Ok(())
}

async fn approvers() -> laravel::Result<()> {
    db::query!("INSERT INTO roles (code, name) VALUES ('printer_test', 'Print')")
        .insert()
        .await?;
    db::query!("INSERT INTO permissions (module, action) VALUES ('printer', 'approve')")
        .insert()
        .await?;
    db::query!("INSERT INTO role_permissions (role_id, permission_id) SELECT r.id, p.id FROM roles r, permissions p WHERE r.code = 'printer_test' AND p.module = 'printer' AND p.action = 'approve'").insert().await?;
    for (id, name) in [
        (APPROVER, "approver"),
        ("33333333-3333-4333-8333-333333333302", "other-approver"),
    ] {
        let email = format!("{name}@example.test");
        db::query!("INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) SELECT {id}::uuid, id, {name}, {name}, {name}, {email} FROM roles WHERE code = 'printer_test'").insert().await?;
    }
    Ok(())
}

fn document() -> Value {
    json!({"wa_message_id":" msg-1 ", "wa_chat_id":" test@c.us ", "customer_name":" Ana ",
        "file_name":" doc.pdf ", "file_mime":"application/pdf", "file_size_bytes":"1024",
        "file_object_key":"print-jobs/test/doc.pdf", "detected_page_count":2})
}

async fn printing_job() -> laravel::Result<()> {
    device(DEVICE, TOKEN).await?;
    db::query!(
        "INSERT INTO print_jobs (id, job_code, device_id, wa_chat_id, file_name, file_mime,
        file_size_bytes, file_object_key, status, ipp_job_id, total_price)
        VALUES ({JOB}::uuid, 'PRT-TEST', {DEVICE}::uuid, 'test@c.us', 'doc.pdf', 'application/pdf',
        1024, 'print-jobs/test/doc.pdf', 'printing', 17, 2500)"
    )
    .insert()
    .await?;
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn ingest_prices_once_and_returns_duplicates_only_to_the_owner(app: Application) -> laravel::Result<()> {
    device(DEVICE, TOKEN).await?;
    device(OTHER, OTHER_TOKEN).await?;
    approvers().await?;
    db::query!("INSERT INTO print_pricing_rules (paper_size, color_mode, price_per_page) VALUES ('a4','color',1600)")
        .insert()
        .await?;
    let created = app.post(INGEST).header(HEADER, TOKEN).json(document()).await;
    created
        .assert_created()
        .assert_json(json!({"deduplicated":false, "job":{
        "source":"whatsapp", "device_id":DEVICE, "status":"pending_approval", "wa_message_id":"msg-1",
        "wa_chat_id":"test@c.us", "customer_name":"Ana", "file_name":"doc.pdf", "file_size_bytes":"1024",
        "paper_size":"a4", "color_mode":"color", "copies":1, "duplex":false, "pages_to_print":2,
        "unit_price_per_page":"1600", "discount_amount":"0", "total_price":"3200"}}));
    let job = &created.json()["job"];
    let mut retry = document();
    retry["file_name"] = json!("retry.pdf");
    app.post(INGEST)
        .header(HEADER, TOKEN)
        .json(retry)
        .await
        .assert_ok()
        .assert_exact_json(json!({"deduplicated":true,"job":job}));
    let denied = app.post(INGEST).header(HEADER, OTHER_TOKEN).json(document()).await;
    denied.assert_status(409).assert_json_missing_path("job");
    assert!(!denied.text().contains(job["id"].as_str().unwrap()));

    app.assert_database_count("print_jobs", 1).await;
    app.assert_database_count("print_wa_outbox", 1).await;
    app.assert_database_has(
        "print_wa_outbox",
        json!({"job_id":job["id"], "device_id":DEVICE,"kind":"received","status":"pending"}),
    )
    .await;
    app.assert_database_count("notifications", 2).await;
    app.assert_database_has("notifications", json!({"recipient_auth_user_id":"approver", "actor_employee_id":null,"event_type":"print_job_received","entity_id":job["id"]})).await;
    app.assert_database_count("audit_logs", 1).await;
    app.assert_database_has("audit_logs", json!({"actor_id":null,"platform":"system","module":"printer","action":"ingest_whatsapp_job","entity_id":job["id"]})).await;
    app.assert_database_count("erp_events", 1).await;
    app.assert_database_has(
        "erp_events",
        json!({"channel":"erp:printer","event_type":"job_ingested","payload":{
        "job_id":job["id"],"job_code":job["job_code"],"source":"whatsapp","customer_name":"Ana"}}),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn ingest_validates_before_creating_a_job(app: Application) -> laravel::Result<()> {
    app.post(INGEST).json(document()).await.assert_unauthorized();
    device(DEVICE, TOKEN).await?;
    for (key, value) in [
        ("wa_message_id", json!(" ")),
        ("wa_chat_id", json!("xy")),
        ("file_size_bytes", json!("-1")),
        ("detected_page_count", json!(2001)),
        ("customer_note", json!(false)),
    ] {
        let mut body = document();
        body[key] = value;
        let r = app.post(INGEST).header(HEADER, TOKEN).json(body).await;
        r.assert_bad_request();
        assert!(r.json()["error"]["fieldErrors"][key][0].is_string());
    }
    for (key, value, message) in [
        (
            "file_size_bytes",
            json!(26_214_401),
            "Ukuran file melebihi batas 25 MB.",
        ),
        (
            "file_object_key",
            json!("print-jobs/../bad.pdf"),
            "file_object_key tidak valid.",
        ),
    ] {
        let mut body = document();
        body[key] = value;
        app.post(INGEST)
            .header(HEADER, TOKEN)
            .json(body)
            .await
            .assert_bad_request()
            .assert_exact_json(json!({"error":message}));
    }
    app.assert_database_count("print_jobs", 0).await;
    let mut body = document();
    body.as_object_mut().unwrap().remove("detected_page_count");
    body["file_size_bytes"] = json!(26_214_400);
    app.post(INGEST)
        .header(HEADER, TOKEN)
        .json(body)
        .await
        .assert_created()
        .assert_json(json!({"job":{"pages_to_print":1,"total_price":"1500"}}));
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn result_requires_a_valid_report_and_an_owned_printing_job(app: Application) -> laravel::Result<()> {
    let path = format!("{JOBS}/{JOB}/result");
    let report = json!({"status":"printed"});
    app.post(&path).json(&report).await.assert_unauthorized();
    device(OTHER, OTHER_TOKEN).await?;
    app.post(format!("{JOBS}/bad-id/result"))
        .header(HEADER, OTHER_TOKEN)
        .json(&report)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({"error":"ID print job tidak valid."}));
    app.post(&path)
        .header(HEADER, OTHER_TOKEN)
        .json(&report)
        .await
        .assert_not_found();
    printing_job().await?;
    for (key, value) in [
        ("status", json!("queued")),
        ("ipp_job_id", json!(-1)),
        ("rendered_pages", json!(0)),
        ("error_message", json!("x".repeat(501))),
        ("dry_run", json!(null)),
    ] {
        let mut body = report.clone();
        body[key] = value;
        let r = app.post(&path).header(HEADER, TOKEN).json(body).await;
        r.assert_bad_request();
        assert!(r.json()["error"]["fieldErrors"][key][0].is_string());
    }
    app.post(&path)
        .header(HEADER, OTHER_TOKEN)
        .json(&report)
        .await
        .assert_forbidden();
    db::query!("UPDATE print_jobs SET device_id = NULL WHERE id = {JOB}::uuid")
        .update()
        .await?;
    app.post(&path)
        .header(HEADER, TOKEN)
        .json(&report)
        .await
        .assert_forbidden();
    db::query!("UPDATE print_jobs SET status = 'queued', device_id = {DEVICE}::uuid WHERE id = {JOB}::uuid")
        .update()
        .await?;
    app.post(&path)
        .header(HEADER, TOKEN)
        .json(&report)
        .await
        .assert_status(409);
    app.assert_database_has("print_jobs", json!({"id":JOB,"status":"queued","printed_at":null}))
        .await;
    app.assert_database_count("erp_events", 0).await;
    app.assert_database_count("audit_logs", 0).await;
    app.assert_database_count("print_wa_outbox", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn failed_result_clears_explicit_null_ipp_and_isolates_dry_run_wa_outbox(
    app: Application,
) -> laravel::Result<()> {
    printing_job().await?;
    approvers().await?;
    db::query!("UPDATE print_jobs SET approved_by = {APPROVER}::uuid WHERE id = {JOB}::uuid")
        .update()
        .await?;
    let message = "Printer menolak atau gagal memproses job.";
    app.post(format!("{JOBS}/{JOB}/result"))
        .header(HEADER, TOKEN)
        .json(json!({"status":"failed","error_message":"  ","ipp_job_id":null,"dry_run":true,"rendered_pages":null}))
        .await
        .assert_ok()
        .assert_json(json!({"finance_transaction":null,"job":{"id":JOB,"status":"failed","ipp_job_id":null,"printed_at":null,"error_message":message}}));
    // dry_run=true must not enqueue real WhatsApp customer messages.
    app.assert_database_count("print_wa_outbox", 0).await;
    app.assert_database_count("notifications", 1).await;
    app.assert_database_has(
        "notifications",
        json!({"recipient_auth_user_id":"approver","event_type":"print_job_failed","entity_id":JOB}),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({"channel":"erp:printer","event_type":"job_failed","payload":{"job_code":"PRT-TEST","job_id":JOB,"total_price":"2500","status":"failed"}}),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({"module":"printer","platform":"system","action":"complete_job_failed","before_data":{"status":"printing"},"after_data":{"status":"failed","dry_run":true,"ipp_job_id":null,"error_message":message,"finance_error":null,"finance_transaction_id":null}}),
    )
    .await;

    // Live failed job (dry_run=false) enqueues WA failure notice.
    db::query!("UPDATE print_jobs SET status = 'printing' WHERE id = {JOB}::uuid")
        .update()
        .await?;
    app.post(format!("{JOBS}/{JOB}/result"))
        .header(HEADER, TOKEN)
        .json(json!({"status":"failed","error_message":"Kertas habis","dry_run":false}))
        .await
        .assert_ok();
    app.assert_database_has(
        "print_wa_outbox",
        json!({"kind":"failed","device_id":DEVICE,"job_id":JOB}),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn finance_error_preserves_printed_status_and_allows_manual_post_once(app: Application) -> laravel::Result<()> {
    printing_job().await?;
    approvers().await?;
    db::query!("INSERT INTO permissions (module, action) VALUES ('finance', 'create') ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT r.id, p.id FROM roles r, permissions p
         WHERE r.code = 'printer_test' AND p.module = 'finance' AND p.action = 'create'
         ON CONFLICT DO NOTHING"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO finance_accounts (id,name,type,balance,is_active) VALUES ({ACCOUNT}::uuid,'Kas','cash',100,false)"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO finance_categories (name,kind) VALUES ('Jasa Cetak & Print','income')")
        .insert()
        .await?;
    db::query!(
        "UPDATE print_jobs SET approved_by = {APPROVER}::uuid, finance_account_id = {ACCOUNT}::uuid WHERE id = {JOB}::uuid"
    )
    .update()
    .await?;

    let path = format!("{JOBS}/{JOB}/result");
    let res = app
        .post(&path)
        .header(HEADER, TOKEN)
        .json(json!({"status":"printed","ipp_job_id":88}))
        .await;
    res.assert_ok().assert_json(json!({
        "job":{"status":"printed","ipp_job_id":88,"error_message":null,"finance_transaction_id":null},
        "finance_transaction":null,
        "finance_error":"Akun kas \"Kas\" sedang nonaktif."
    }));
    assert!(res.json()["job"]["printed_at"].is_string());

    // Printed status is preserved (no physical reprint loop) and WA receipt is still queued.
    app.assert_database_has(
        "print_jobs",
        json!({"id":JOB,"status":"printed","ipp_job_id":88,"finance_transaction_id":null}),
    )
    .await;
    app.assert_database_count("finance_transactions", 0).await;
    app.assert_database_has("print_wa_outbox", json!({"kind":"printed","job_id":JOB}))
        .await;
    app.assert_database_has(
        "erp_events",
        json!({"event_type":"job_printed","channel":"erp:printer"}),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({"platform":"system","action":"complete_job_printed","entity_id":JOB}),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({"recipient_auth_user_id":"approver","event_type":"print_job_printed","entity_id":JOB}),
    )
    .await;

    // Duplicate callback after printed is rejected 409.
    app.post(&path)
        .header(HEADER, TOKEN)
        .json(json!({"status":"failed"}))
        .await
        .assert_status(409);

    // Once account is active, manual post-finance records revenue cleanly and idempotently.
    db::query!("UPDATE finance_accounts SET is_active = true WHERE id = {ACCOUNT}::uuid")
        .update()
        .await?;
    let approver_tok = support::session_token("approver").await;
    let posted = app
        .post(format!("/api/print/jobs/{JOB}/post-finance"))
        .token(&approver_tok)
        .json(json!({"finance_account_id": ACCOUNT}))
        .await;
    posted.assert_ok().assert_json(json!({
        "job":{"id":JOB,"status":"printed"},
        "account_balance":"2600"
    }));
    app.assert_database_has("finance_accounts", json!({"id":ACCOUNT,"balance":2600}))
        .await;
    app.assert_database_count("finance_transactions", 1).await;

    // Second manual post is rejected 409.
    app.post(format!("/api/print/jobs/{JOB}/post-finance"))
        .token(&approver_tok)
        .json(json!({"finance_account_id": ACCOUNT}))
        .await
        .assert_status(409);
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn wa_confirmed_ingest_queues_job_with_options_and_agent_can_read_pricing(
    app: Application,
) -> laravel::Result<()> {
    device(DEVICE, TOKEN).await?;
    approvers().await?;

    db::query!(
        "INSERT INTO print_pricing_rules (paper_size, color_mode, price_per_page, duplex_discount_per_page, is_active)
         VALUES ('f4', 'mono', 400, 50, true)
         ON CONFLICT (paper_size, color_mode) DO UPDATE SET
            price_per_page = EXCLUDED.price_per_page,
            duplex_discount_per_page = EXCLUDED.duplex_discount_per_page,
            is_active = true"
    )
    .insert()
    .await?;

    // Pricing endpoint requires print-agent token and exposes active rules for bridge quotes.
    app.get("/api/print-agent/pricing").await.assert_unauthorized();
    let pricing = app.get("/api/print-agent/pricing").header(HEADER, TOKEN).await;
    pricing.assert_ok();
    let rules = pricing.json()["pricing_rules"]
        .as_array()
        .cloned()
        .expect("pricing_rules array");
    assert!(
        rules.iter().any(|rule| {
            rule["paper_size"] == "f4" && rule["color_mode"] == "mono" && rule["price_per_page"] == "400"
        })
    );

    // Invalid print options are rejected cleanly with 400 fieldErrors.
    let invalid = app
        .post(INGEST)
        .header(HEADER, TOKEN)
        .json(json!({
            "wa_message_id": "wa-invalid-opts",
            "wa_chat_id": "628111000222@c.us",
            "file_name": "bad.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 1024,
            "file_object_key": format!("print-jobs/{DEVICE}/bad.pdf"),
            "detected_page_count": 5,
            "paper_size": "tabloid",
            "color_mode": "sepia",
            "quality": "ultra",
            "copies": 100,
            "orientation": "upside_down",
            "fit": "fill",
            "page_range": "1-bad",
            "confirmed_by_customer": true
        }))
        .await;
    invalid.assert_bad_request();
    for field in [
        "paper_size",
        "color_mode",
        "quality",
        "copies",
        "orientation",
        "fit",
        "page_range",
    ] {
        assert!(
            invalid.json()["error"]["fieldErrors"][field][0].is_string(),
            "missing fieldError for {field}: {}",
            invalid.json()
        );
    }

    // Customer-confirmed WA ingest honors options and lands directly in `queued` so bridge auto-prints.
    let confirmed = app
        .post(INGEST)
        .header(HEADER, TOKEN)
        .json(json!({
            "wa_message_id": "wa-confirmed-001",
            "wa_chat_id": "628123456789@c.us",
            "customer_name": "Budi Santoso",
            "customer_phone": "628123456789",
            "file_name": "proposal-Proyek.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 204800,
            "file_object_key": format!("print-jobs/{DEVICE}/wa-confirmed-001.pdf"),
            "detected_page_count": 10,
            "paper_size": "f4",
            "color_mode": "mono",
            "quality": "high",
            "copies": 3,
            "orientation": "portrait",
            "fit": "cover",
            "borderless": false,
            "duplex": false,
            "page_range": "2-5",
            "confirmed_by_customer": true
        }))
        .await;
    confirmed.assert_created().assert_json(json!({
        "deduplicated": false,
        "job": {
            "source": "whatsapp",
            "device_id": DEVICE,
            "status": "queued",
            "paper_size": "f4",
            "color_mode": "mono",
            "quality": "high",
            "copies": 3,
            "orientation": "portrait",
            "fit": "cover",
            "borderless": false,
            "duplex": false,
            "page_range": "2-5",
            "detected_page_count": 10,
            "pages_to_print": 4,
            "unit_price_per_page": "400",
            "total_price": "4800"
        }
    }));

    // Unconfirmed ingest preserves default pending_approval workflow for manual cashier review.
    let legacy = app
        .post(INGEST)
        .header(HEADER, TOKEN)
        .json(json!({
            "wa_message_id": "wa-legacy-001",
            "wa_chat_id": "628987654321@c.us",
            "file_name": "surat.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 4096,
            "file_object_key": format!("print-jobs/{DEVICE}/wa-legacy-001.pdf"),
            "detected_page_count": 2
        }))
        .await;
    legacy.assert_created().assert_json(json!({
        "deduplicated": false,
        "job": {
            "status": "pending_approval",
            "paper_size": "a4",
            "color_mode": "color",
            "copies": 1,
            "pages_to_print": 2
        }
    }));

    Ok(())
}
