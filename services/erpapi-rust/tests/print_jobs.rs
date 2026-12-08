mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

const JOBS: &str = "/api/print/jobs";
const MANUAL_JOB: &str = "/api/print/jobs/manual";
const ACTOR: &str = "00000000-0000-4000-8000-000000000093";
const APPROVER_ONE: &str = "00000000-0000-4000-8000-000000000094";
const INACTIVE_APPROVER: &str = "00000000-0000-4000-8000-000000000095";
const MISSING_JOB: &str = "22222222-2222-4222-8222-222222222999";

async fn grant_printer_user(
    auth_user_id: &str,
    emp_id: &str,
    role_code: &str,
    actions: &[&str],
) -> laravel::Result<String> {
    grant_module_user(auth_user_id, emp_id, role_code, "printer", actions).await
}

async fn grant_module_user(
    auth_user_id: &str,
    emp_id: &str,
    role_code: &str,
    module: &str,
    actions: &[&str],
) -> laravel::Result<String> {
    let role_name = if role_code == "owner" { "Owner" } else { role_code };
    db::query!("INSERT INTO roles (code, name) VALUES ({role_code}, {role_name}) ON CONFLICT (code) DO NOTHING")
        .insert()
        .await?;
    let emp_code = format!("EK-{}", &emp_id[emp_id.len() - 4..]);
    let email = format!("{auth_user_id}@example.test");
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
         SELECT {emp_id}::uuid, id, {auth_user_id}, {emp_code}, {auth_user_id}, {email}
         FROM roles WHERE code = {role_code}
         ON CONFLICT (id) DO NOTHING"
    )
    .insert()
    .await?;

    for &action in actions {
        db::query!("INSERT INTO permissions (module, action) VALUES ({module}, {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT r.id, p.id FROM roles r, permissions p
             WHERE r.code = {role_code} AND p.module = {module} AND p.action = {action}
             ON CONFLICT DO NOTHING"
        )
        .insert()
        .await?;
    }

    Ok(support::session_token(auth_user_id).await)
}

#[allow(clippy::too_many_arguments)]
async fn insert_test_job(
    id: &str,
    code: &str,
    source: &str,
    status: &str,
    file_name: &str,
    customer_name: Option<&str>,
    customer_phone: Option<&str>,
    total_price: i64,
    created_at: Timestamp,
    printed_at: Option<Timestamp>,
    file_deleted_at: Option<Timestamp>,
) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO print_jobs (
            id, job_code, source, customer_name, customer_phone,
            file_name, file_mime, file_size_bytes, file_object_key,
            detected_page_count, paper_size, color_mode, quality, copies,
            orientation, fit, borderless, duplex, pages_to_print,
            unit_price_per_page, discount_amount, total_price, status,
            printed_at, file_deleted_at, created_at, updated_at
         ) VALUES (
            {id}::uuid, {code}, {source}, {customer_name}, {customer_phone},
            {file_name}, 'application/pdf', 2048, 'print-jobs/2026/12/sample.pdf',
            2, 'a4', 'color', 'normal', 1,
            'auto', 'contain', false, false, 2,
            1500, 0, {total_price}, {status},
            {printed_at}, {file_deleted_at}, {created_at}, {created_at}
         )"
    )
    .insert()
    .await?;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn get_jobs_filters_and_computes_jakarta_today_summary(app: Application) -> laravel::Result<()> {
    app.get(JOBS).await.assert_unauthorized();

    // Freeze at 2026-12-03T18:00:00Z = 2026-12-04 01:00:00 Asia/Jakarta.
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?);

    let no_perm = grant_printer_user("no-perm-jobs", "00000000-0000-4000-8000-000000000090", "noperm", &[]).await?;
    app.get(JOBS)
        .token(&no_perm)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:view",
            "role": "noperm",
        }));

    let token = grant_printer_user("jobs-viewer", ACTOR, "viewer", &["view"]).await?;

    let t1 = "2026-12-03T17:10:00Z".parse::<Timestamp>()?;
    let t2 = "2026-12-03T17:20:00Z".parse::<Timestamp>()?;
    let t3 = "2026-12-03T17:30:00Z".parse::<Timestamp>()?;
    let t4 = "2026-12-03T17:40:00Z".parse::<Timestamp>()?;
    let t5 = "2026-12-03T17:50:00Z".parse::<Timestamp>()?;
    let prev_jakarta_day = "2026-12-03T16:30:00Z".parse::<Timestamp>()?; // 2026-12-03 23:30 WIB

    insert_test_job(
        "22222222-2222-4222-8222-222222222001",
        "PRT-20261204-A001",
        "whatsapp",
        "pending_approval",
        "skripsi.pdf",
        Some("Budi Santoso"),
        Some("628111111"),
        3000,
        t1,
        None,
        None,
    )
    .await?;
    insert_test_job(
        "22222222-2222-4222-8222-222222222002",
        "PRT-20261204-A002",
        "manual_web",
        "queued",
        "nota.pdf",
        Some("Sari"),
        Some("628222222"),
        4500,
        t2,
        None,
        None,
    )
    .await?;
    insert_test_job(
        "22222222-2222-4222-8222-222222222003",
        "PRT-20261204-A003",
        "manual_mobile",
        "printing",
        "brosur.png",
        Some("Andi"),
        Some("628333333"),
        5000,
        t3,
        None,
        None,
    )
    .await?;
    // Printed today in Asia/Jakarta (2026-12-04 00:40 WIB).
    insert_test_job(
        "22222222-2222-4222-8222-222222222004",
        "PRT-20261204-A004",
        "whatsapp",
        "printed",
        "selesai_hari_ini.pdf",
        Some("Rina"),
        Some("628444444"),
        7500,
        t4,
        Some(t4),
        None,
    )
    .await?;
    // Printed yesterday in Asia/Jakarta (2026-12-03 23:30 WIB), even though UTC date matches.
    insert_test_job(
        "22222222-2222-4222-8222-222222222005",
        "PRT-20261203-Y999",
        "manual_web",
        "printed",
        "kemarin_wib.pdf",
        Some("Dewi"),
        Some("628555555"),
        99000,
        t5,
        Some(prev_jakarta_day),
        None,
    )
    .await?;

    // Unfiltered: ordered created_at DESC, BIGINT values as strings, Jakarta today summary.
    app.get(JOBS)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("jobs", 5)
        .assert_json(json!({
            "jobs": [
                { "job_code": "PRT-20261203-Y999", "file_size_bytes": "2048", "total_price": "99000" },
                { "job_code": "PRT-20261204-A004" },
                { "job_code": "PRT-20261204-A003" },
                { "job_code": "PRT-20261204-A002" },
                { "job_code": "PRT-20261204-A001" },
            ],
            "summary": {
                "pending_approval": 1,
                "queued": 1,
                "printing": 1,
                "printed_today": 1,
                "revenue_today": "7500",
            },
        }));

    // status=active matches pending_approval, queued, printing.
    app.get(format!("{JOBS}?status=active"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("jobs", 3);

    // status=in_progress matches queued, printing.
    app.get(format!("{JOBS}?status=in_progress"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("jobs", 2);

    // Exact status + source + search query + limit.
    app.get(format!("{JOBS}?status=printed&source=whatsapp&q=RINA&limit=1"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("jobs", 1)
        .assert_json(json!({
            "jobs": [{ "job_code": "PRT-20261204-A004" }],
        }));

    app.get(format!("{JOBS}?q=628111111"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("jobs", 1)
        .assert_json(json!({
            "jobs": [{ "job_code": "PRT-20261204-A001" }],
        }));

    app.get(format!("{JOBS}?limit=2"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("jobs", 2);

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn get_job_show_validates_id_and_returns_job_with_null_download_url(app: Application) -> laravel::Result<()> {
    let missing_path = format!("{JOBS}/{MISSING_JOB}");
    app.get(&missing_path).await.assert_unauthorized();

    let no_perm = grant_printer_user("no-perm-show", "00000000-0000-4000-8000-000000000090", "noperm", &[]).await?;
    app.get(&missing_path)
        .token(&no_perm)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:view",
            "role": "noperm",
        }));

    let token = grant_printer_user("show-viewer", ACTOR, "viewer", &["view"]).await?;

    app.get(format!("{JOBS}/not-a-uuid"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID print job tidak valid." }));

    app.get(&missing_path)
        .token(&token)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Print job tidak ditemukan." }));

    let job_id = "22222222-2222-4222-8222-222222222010";
    insert_test_job(
        job_id,
        "PRT-20261203-SHOW",
        "manual_web",
        "queued",
        "detail.pdf",
        Some("Klien Detail"),
        None,
        3000,
        laravel::now().timestamp(),
        None,
        None,
    )
    .await?;

    app.get(format!("{JOBS}/{job_id}"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({
            "job": {
                "id": job_id,
                "job_code": "PRT-20261203-SHOW",
                "file_name": "detail.pdf",
                "total_price": "3000",
            },
            "download_url": null,
        }));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn post_manual_job_validates_computes_pricing_and_notifies_approvers(app: Application) -> laravel::Result<()> {
    app.post(MANUAL_JOB).json(json!({})).await.assert_unauthorized();

    let token = grant_printer_user("creator", ACTOR, "creator_role", &["view", "create"]).await?;

    let view_only = grant_printer_user(
        "view-only-c",
        "00000000-0000-4000-8000-000000000090",
        "viewer",
        &["view"],
    )
    .await?;
    app.post(MANUAL_JOB)
        .token(&view_only)
        .json(json!({
            "file_name": "doc.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 100,
            "file_object_key": "print-jobs/2026/12/doc.pdf",
        }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:create",
            "role": "viewer",
        }));

    // Seed an active and an inactive approver to verify recipient resolution.
    let _approver_tok = grant_printer_user("approver-1", APPROVER_ONE, "approver_role", &["approve"]).await?;
    grant_printer_user("approver-inactive", INACTIVE_APPROVER, "approver_role", &["approve"]).await?;
    db::query!("UPDATE employees SET is_active = false WHERE id = {INACTIVE_APPROVER}::uuid")
        .update()
        .await?;

    // Validation boundary checks.
    for (field, bad_body) in [
        (
            "file_name",
            json!({ "file_name": "", "file_mime": "application/pdf", "file_size_bytes": 100, "file_object_key": "print-jobs/2026/a.pdf" }),
        ),
        (
            "copies",
            json!({ "file_name": "a.pdf", "file_mime": "application/pdf", "file_size_bytes": 100, "file_object_key": "print-jobs/2026/a.pdf", "copies": 100 }),
        ),
        (
            "source",
            json!({ "file_name": "a.pdf", "file_mime": "application/pdf", "file_size_bytes": 100, "file_object_key": "print-jobs/2026/a.pdf", "source": "whatsapp" }),
        ),
        (
            "page_range",
            json!({ "file_name": "a.pdf", "file_mime": "application/pdf", "file_size_bytes": 100, "file_object_key": "print-jobs/2026/a.pdf", "page_range": "1-2;rm" }),
        ),
        (
            "finance_account_id",
            json!({ "file_name": "a.pdf", "file_mime": "application/pdf", "file_size_bytes": 100, "file_object_key": "print-jobs/2026/a.pdf", "finance_account_id": "bad" }),
        ),
    ] {
        let resp = app.post(MANUAL_JOB).token(&token).json(bad_body).await;
        resp.assert_bad_request();
        assert!(resp.json()["error"]["fieldErrors"][field][0].is_string());
    }

    // Unsafe object key, file > 25 MiB, and out-of-bounds page_range return 400 { error: "..." }.
    app.post(MANUAL_JOB)
        .token(&token)
        .json(json!({
            "file_name": "a.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 100,
            "file_object_key": "print-jobs/../secret.pdf",
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "file_object_key harus berada di prefix print-jobs/." }));

    app.post(MANUAL_JOB)
        .token(&token)
        .json(json!({
            "file_name": "big.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 26_214_401,
            "file_object_key": "print-jobs/2026/big.pdf",
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Ukuran file maksimal 25 MB." }));

    app.post(MANUAL_JOB)
        .token(&token)
        .json(json!({
            "file_name": "pages.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 500,
            "file_object_key": "print-jobs/2026/pages.pdf",
            "detected_page_count": 5,
            "page_range": "3-8",
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Halaman 8 melebihi total halaman dokumen (5)." }));

    app.assert_database_count("print_jobs", 0).await;

    // Seed custom pricing rule for a4:mono with duplex discount.
    db::query!(
        "INSERT INTO print_pricing_rules (paper_size, color_mode, price_per_page, duplex_discount_per_page, is_active)
         VALUES ('a4', 'mono', 700, 100, true)"
    )
    .insert()
    .await?;

    // Creator lacks printer:approve, so even with auto_approve=true the job stays pending_approval and notifies APPROVER_ONE.
    let created = app
        .post(MANUAL_JOB)
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({
            "file_name": "kontrak.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 4096,
            "file_object_key": "print-jobs/2026/12/kontrak.pdf",
            "detected_page_count": 10,
            "paper_size": "a4",
            "color_mode": "mono",
            "copies": 2,
            "duplex": true,
            "page_range": "1-3,5",
            "discount_amount": "500",
            "auto_approve": true,
            "source": "manual_mobile",
        }))
        .await;
    created.assert_created().assert_json(json!({
        "job": {
            "source": "manual_mobile",
            "customer_name": "creator",
            "file_name": "kontrak.pdf",
            "file_size_bytes": "4096",
            "pages_to_print": 4,
            "unit_price_per_page": "600",
            "discount_amount": "500",
            "total_price": "4300",
            "status": "pending_approval",
            "approved_by": null,
            "created_by": ACTOR,
        }
    }));

    let job_id = created.json()["job"]["id"].as_str().expect("id").to_owned();
    let job_code = created.json()["job"]["job_code"].as_str().expect("code").to_owned();
    assert!(job_code.starts_with("PRT-"));

    // Notification goes only to active approver, never inactive approver.
    app.assert_database_count("notifications", 1).await;
    app.assert_database_has(
        "notifications",
        json!({
            "recipient_auth_user_id": "approver-1",
            "actor_employee_id": ACTOR,
            "module": "printer",
            "event_type": "print_job_pending",
            "entity_id": job_id,
        }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "flutter",
            "module": "printer",
            "action": "create_manual_print_job",
            "entity_id": job_id,
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "job_created",
            "payload": {
                "job_id": job_id,
                "job_code": job_code,
                "status": "pending_approval",
                "source": "manual_mobile",
            },
        }),
    )
    .await;

    // Now test user WITH printer:create AND printer:approve using auto_approve + auto_post_finance.
    let fin_acc_id = "33333333-3333-4333-8333-333333333001";
    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance) VALUES ({fin_acc_id}::uuid, 'Kas Print', 'cash', 0)"
    )
    .insert()
    .await?;
    let boss_token = grant_printer_user(
        "boss-printer",
        "00000000-0000-4000-8000-000000000096",
        "boss",
        &["create", "approve"],
    )
    .await?;

    let auto_created = app
        .post(MANUAL_JOB)
        .token(&boss_token)
        .json(json!({
            "file_name": "kilat.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 1024,
            "file_object_key": "print-jobs/2026/12/kilat.pdf",
            "detected_page_count": 2,
            "auto_approve": true,
            "auto_post_finance": true,
            "finance_account_id": fin_acc_id,
        }))
        .await;
    auto_created.assert_created().assert_json(json!({
        "job": {
            "status": "queued",
            "total_price": "3000",
            "finance_account_id": fin_acc_id,
            "approved_by": "00000000-0000-4000-8000-000000000096",
        }
    }));
    // No new notifications sent for auto_approved job.
    app.assert_database_count("notifications", 1).await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn patch_job_options_recalculates_only_when_pending_approval(app: Application) -> laravel::Result<()> {
    let missing_opts = format!("{JOBS}/{MISSING_JOB}/options");
    app.patch(&missing_opts).json(json!({})).await.assert_unauthorized();

    let view_only = grant_printer_user(
        "opt-viewer",
        "00000000-0000-4000-8000-000000000090",
        "viewer",
        &["view"],
    )
    .await?;
    app.patch(&missing_opts)
        .token(&view_only)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:update",
            "role": "viewer",
        }));

    let token = grant_printer_user("opt-updater", ACTOR, "updater", &["update"]).await?;

    app.patch(format!("{JOBS}/bad-id/options"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID print job tidak valid." }));

    app.patch(&missing_opts)
        .token(&token)
        .json(json!({}))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Print job tidak ditemukan." }));

    let queued_id = "22222222-2222-4222-8222-222222222020";
    insert_test_job(
        queued_id,
        "PRT-20261203-Q020",
        "whatsapp",
        "queued",
        "queued.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        None,
        None,
    )
    .await?;
    app.patch(format!("{JOBS}/{queued_id}/options"))
        .token(&token)
        .json(json!({ "copies": 3 }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Opsi cetak hanya bisa diubah saat status menunggu persetujuan atau gagal."
        }));

    let pending_id = "22222222-2222-4222-8222-222222222021";
    insert_test_job(
        pending_id,
        "PRT-20261203-P021",
        "whatsapp",
        "pending_approval",
        "pending.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        None,
        None,
    )
    .await?;

    app.patch(format!("{JOBS}/{pending_id}/options"))
        .token(&token)
        .json(json!({ "detected_page_count": 3, "page_range": "1-5" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Halaman 5 melebihi total halaman dokumen (3)." }));

    // Apply pricing override: 5 pages, page_range '1-4', copies 3, f4 mono (fallback 600).
    let updated = app
        .patch(format!("{JOBS}/{pending_id}/options"))
        .token(&token)
        .json(json!({
            "detected_page_count": 5,
            "paper_size": "f4",
            "color_mode": "mono",
            "copies": 3,
            "page_range": "1-4",
            "discount_amount": "200",
        }))
        .await;
    updated.assert_ok().assert_json(json!({
        "job": {
            "id": pending_id,
            "paper_size": "f4",
            "color_mode": "mono",
            "detected_page_count": 5,
            "pages_to_print": 4,
            "copies": 3,
            "page_range": "1-4",
            "unit_price_per_page": "600",
            "discount_amount": "200",
            "total_price": "7000",
        }
    }));

    // Clearing page_range with null restores detected_page_count (5 pages).
    app.patch(format!("{JOBS}/{pending_id}/options"))
        .token(&token)
        .json(json!({ "page_range": null }))
        .await
        .assert_ok()
        .assert_json(json!({
            "job": {
                "page_range": null,
                "pages_to_print": 5,
                "total_price": "8800",
            }
        }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "module": "printer",
            "action": "update_job_options",
            "entity_id": pending_id,
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "job_options_updated",
            "payload": {
                "job_id": pending_id,
                "job_code": "PRT-20261203-P021",
                "total_price": "8800",
            },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn post_approve_accepts_empty_body_validates_account_and_enqueues_wa_outbox(
    app: Application,
) -> laravel::Result<()> {
    let missing_approve = format!("{JOBS}/{MISSING_JOB}/approve");
    app.post(&missing_approve).await.assert_unauthorized();

    let view_only = grant_printer_user(
        "app-viewer",
        "00000000-0000-4000-8000-000000000090",
        "viewer",
        &["view"],
    )
    .await?;
    app.post(&missing_approve)
        .token(&view_only)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:approve",
            "role": "viewer",
        }));

    let token = grant_printer_user("approver", ACTOR, "approver_role", &["approve"]).await?;

    app.post(format!("{JOBS}/bad-uuid/approve"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID print job tidak valid." }));

    app.post(&missing_approve)
        .token(&token)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Print job tidak ditemukan." }));

    let job_empty_id = "22222222-2222-4222-8222-222222222030";
    insert_test_job(
        job_empty_id,
        "PRT-20261203-AP30",
        "manual_web",
        "pending_approval",
        "empty-body.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        None,
        None,
    )
    .await?;

    // Empty body should be accepted as {} and move job to queued.
    app.post(format!("{JOBS}/{job_empty_id}/approve"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({
            "job": {
                "id": job_empty_id,
                "status": "queued",
                "approved_by": ACTOR,
                "error_message": null,
                "reject_reason": null,
            }
        }));

    // Approving an already queued job must fail 400.
    app.post(format!("{JOBS}/{job_empty_id}/approve"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Job PRT-20261203-AP30 tidak dalam status pending_approval (saat ini: queued)."
        }));

    // WA job with overrides and inactive/active finance account checks.
    let job_wa_id = "22222222-2222-4222-8222-222222222031";
    db::query!(
        "INSERT INTO print_jobs (
            id, job_code, source, wa_chat_id, file_name, file_mime, file_size_bytes,
            file_object_key, detected_page_count, paper_size, color_mode, copies,
            pages_to_print, unit_price_per_page, total_price, status, error_message, reject_reason
         ) VALUES (
            {job_wa_id}::uuid, 'PRT-20261203-WA31', 'whatsapp', '6281999@c.us', 'wa-doc.pdf',
            'application/pdf', 1000, 'print-jobs/2026/12/wa-doc.pdf', 2, 'a4', 'color', 1,
            2, 1500, 3000, 'pending_approval', 'old err', 'old reject'
         )"
    )
    .insert()
    .await?;

    let inactive_acc = "33333333-3333-4333-8333-333333333002";
    let active_acc = "33333333-3333-4333-8333-333333333003";
    db::query!(
        "INSERT INTO finance_accounts (id, name, type, is_active) VALUES
         ({inactive_acc}::uuid, 'Kas Mati', 'cash', false),
         ({active_acc}::uuid, 'Kas Aktif', 'cash', true)"
    )
    .insert()
    .await?;

    app.post(format!("{JOBS}/{job_wa_id}/approve"))
        .token(&token)
        .json(json!({ "finance_account_id": inactive_acc }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Akun kas tujuan tidak ditemukan atau nonaktif." }));

    app.post(format!("{JOBS}/{job_wa_id}/approve"))
        .token(&token)
        .json(json!({
            "copies": 2,
            "color_mode": "mono",
            "auto_post_finance": true,
            "finance_account_id": active_acc,
        }))
        .await
        .assert_ok()
        .assert_json(json!({
            "job": {
                "id": job_wa_id,
                "status": "queued",
                "copies": 2,
                "color_mode": "mono",
                "unit_price_per_page": "500",
                "total_price": "2000",
                "finance_account_id": active_acc,
                "error_message": null,
                "reject_reason": null,
            }
        }));

    app.assert_database_has(
        "print_wa_outbox",
        json!({
            "job_id": job_wa_id,
            "wa_chat_id": "6281999@c.us",
            "kind": "approved",
            "status": "pending",
            "message_text": "Pesanan cetak PRT-20261203-WA31 disetujui. Sedang masuk antrean printer (2 hal x 2 salinan, A4, Hitam Putih). Total: Rp2.000.",
        }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "module": "printer",
            "action": "approve_job",
            "entity_id": job_wa_id,
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "job_approved",
            "payload": {
                "job_id": job_wa_id,
                "job_code": "PRT-20261203-WA31",
                "status": "queued",
            },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn post_reject_marks_file_deleted_enqueues_wa_and_guards_status(app: Application) -> laravel::Result<()> {
    let missing_reject = format!("{JOBS}/{MISSING_JOB}/reject");
    app.post(&missing_reject)
        .json(json!({ "reason": "Dokumen buram" }))
        .await
        .assert_unauthorized();

    let view_only = grant_printer_user(
        "rej-viewer",
        "00000000-0000-4000-8000-000000000090",
        "viewer",
        &["view"],
    )
    .await?;
    app.post(&missing_reject)
        .token(&view_only)
        .json(json!({ "reason": "Dokumen buram" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:approve",
            "role": "viewer",
        }));

    let token = grant_printer_user("rejector", ACTOR, "approver_role", &["approve"]).await?;

    app.post(format!("{JOBS}/bad-id/reject"))
        .token(&token)
        .json(json!({ "reason": "Dokumen buram" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID print job tidak valid." }));

    let short_reason = app
        .post(&missing_reject)
        .token(&token)
        .json(json!({ "reason": "X" }))
        .await;
    short_reason.assert_bad_request();
    assert!(short_reason.json()["error"]["fieldErrors"]["reason"][0].is_string());

    app.post(&missing_reject)
        .token(&token)
        .json(json!({ "reason": "Dokumen buram" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Print job tidak ditemukan." }));

    let printed_id = "22222222-2222-4222-8222-222222222040";
    insert_test_job(
        printed_id,
        "PRT-20261203-PR40",
        "whatsapp",
        "printed",
        "printed.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        Some(laravel::now().timestamp()),
        None,
    )
    .await?;
    app.post(format!("{JOBS}/{printed_id}/reject"))
        .token(&token)
        .json(json!({ "reason": "Salah ukuran" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Job PRT-20261203-PR40 tidak dapat ditolak dari status printed."
        }));

    let queued_wa_id = "22222222-2222-4222-8222-222222222041";
    db::query!(
        "INSERT INTO print_jobs (
            id, job_code, source, wa_chat_id, file_name, file_mime, file_size_bytes,
            file_object_key, status
         ) VALUES (
            {queued_wa_id}::uuid, 'PRT-20261203-RJ41', 'whatsapp', '6281777@c.us', 'buram.pdf',
            'application/pdf', 1024, 'print-jobs/2026/12/buram.pdf', 'queued'
         )"
    )
    .insert()
    .await?;

    let rejected = app
        .post(format!("{JOBS}/{queued_wa_id}/reject"))
        .token(&token)
        .json(json!({ "reason": "  Resolusi file terlalu rendah  " }))
        .await;
    rejected.assert_ok().assert_json(json!({
        "job": {
            "id": queued_wa_id,
            "status": "rejected",
            "reject_reason": "Resolusi file terlalu rendah",
        }
    }));
    assert!(rejected.json()["job"]["file_deleted_at"].is_string());

    app.assert_database_has(
        "print_wa_outbox",
        json!({
            "job_id": queued_wa_id,
            "kind": "rejected",
            "message_text": "Permintaan cetak PRT-20261203-RJ41 ditolak oleh operator. Alasan: Resolusi file terlalu rendah.",
        }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "module": "printer",
            "action": "reject_job",
            "entity_id": queued_wa_id,
            "before_data": { "status": "queued" },
            "after_data": { "status": "rejected", "reject_reason": "Resolusi file terlalu rendah" },
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "job_rejected",
            "payload": {
                "job_id": queued_wa_id,
                "job_code": "PRT-20261203-RJ41",
            },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn post_reprint_allows_only_printed_or_failed_with_existing_file(app: Application) -> laravel::Result<()> {
    let missing_reprint = format!("{JOBS}/{MISSING_JOB}/reprint");
    app.post(&missing_reprint).await.assert_unauthorized();

    let view_only = grant_printer_user(
        "rep-viewer",
        "00000000-0000-4000-8000-000000000090",
        "viewer",
        &["view"],
    )
    .await?;
    app.post(&missing_reprint)
        .token(&view_only)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:approve",
            "role": "viewer",
        }));

    let token = grant_printer_user("reprinter", ACTOR, "approver_role", &["approve"]).await?;

    app.post(format!("{JOBS}/bad/reprint"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID print job tidak valid." }));

    app.post(&missing_reprint)
        .token(&token)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Print job tidak ditemukan." }));

    let pending_id = "22222222-2222-4222-8222-222222222050";
    insert_test_job(
        pending_id,
        "PRT-20261203-RP50",
        "manual_web",
        "pending_approval",
        "pending.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        None,
        None,
    )
    .await?;
    app.post(format!("{JOBS}/{pending_id}/reprint"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Hanya job printed, failed, atau printing macet yang dapat dicetak ulang."
        }));

    let deleted_id = "22222222-2222-4222-8222-222222222051";
    insert_test_job(
        deleted_id,
        "PRT-20261203-RP51",
        "manual_web",
        "printed",
        "deleted.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        Some(laravel::now().timestamp()),
        Some(laravel::now().timestamp()),
    )
    .await?;
    app.post(format!("{JOBS}/{deleted_id}/reprint"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "File dokumen sudah dihapus sehingga tidak bisa dicetak ulang."
        }));

    let failed_id = "22222222-2222-4222-8222-222222222052";
    db::query!(
        "INSERT INTO print_jobs (
            id, job_code, source, file_name, file_mime, file_size_bytes,
            file_object_key, status, error_message
         ) VALUES (
            {failed_id}::uuid, 'PRT-20261203-RP52', 'manual_web', 'failed.pdf',
            'application/pdf', 1024, 'print-jobs/2026/12/failed.pdf', 'failed', 'Paper jam'
         )"
    )
    .insert()
    .await?;

    app.post(format!("{JOBS}/{failed_id}/reprint"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json(json!({
            "job": {
                "id": failed_id,
                "status": "queued",
                "error_message": null,
            }
        }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "module": "printer",
            "action": "reprint_job",
            "entity_id": failed_id,
            "before_data": { "status": "failed", "device_id": null },
            "after_data": { "status": "queued", "device_id": null },
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "job_requeued",
            "payload": {
                "job_id": failed_id,
                "job_code": "PRT-20261203-RP52",
            },
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn post_finance_posts_income_updates_balance_and_guards_duplicates(app: Application) -> laravel::Result<()> {
    let account_id = "33333333-3333-4333-8333-333333333010";
    let missing_pf = format!("{JOBS}/{MISSING_JOB}/post-finance");

    app.post(&missing_pf)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_unauthorized();

    // Even without finance:create or printer:approve, invalid UUID is checked first -> 400.
    let no_perm = grant_printer_user("pf-noperm", "00000000-0000-4000-8000-000000000090", "noperm", &["view"]).await?;
    app.post(format!("{JOBS}/bad-uuid/post-finance"))
        .token(&no_perm)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID print job tidak valid." }));

    app.post(&missing_pf)
        .token(&no_perm)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: memerlukan izin finance:create atau finance:approve."
        }));

    // Grant ONLY finance:create (without printer:approve) to verify either permission suffices.
    let token = grant_module_user("fin-creator", ACTOR, "cashier", "finance", &["create"]).await?;

    let bad_acc_uuid = app
        .post(&missing_pf)
        .token(&token)
        .json(json!({ "finance_account_id": "not-uuid" }))
        .await;
    bad_acc_uuid.assert_bad_request();
    assert!(bad_acc_uuid.json()["error"]["fieldErrors"]["finance_account_id"][0].is_string());

    app.post(&missing_pf)
        .token(&token)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Print job tidak ditemukan." }));

    let queued_id = "22222222-2222-4222-8222-222222222060";
    insert_test_job(
        queued_id,
        "PRT-20261203-PF60",
        "manual_web",
        "queued",
        "not-printed.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        None,
        None,
    )
    .await?;
    app.post(format!("{JOBS}/{queued_id}/post-finance"))
        .token(&token)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Hanya job berstatus selesai cetak (printed) yang bisa dicatat ke keuangan (status saat ini: queued)."
        }));

    let free_id = "22222222-2222-4222-8222-222222222061";
    insert_test_job(
        free_id,
        "PRT-20261203-PF61",
        "manual_web",
        "printed",
        "gratis.pdf",
        None,
        None,
        0,
        laravel::now().timestamp(),
        Some(laravel::now().timestamp()),
        None,
    )
    .await?;
    app.post(format!("{JOBS}/{free_id}/post-finance"))
        .token(&token)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Total biaya cetak harus lebih besar dari Rp0 untuk dicatat ke kas."
        }));

    let printed_id = "22222222-2222-4222-8222-222222222062";
    insert_test_job(
        printed_id,
        "PRT-20261203-PF62",
        "manual_web",
        "printed",
        "laporan-akhir.pdf",
        None,
        None,
        12500,
        laravel::now().timestamp(),
        Some(laravel::now().timestamp()),
        None,
    )
    .await?;

    // Account missing -> 404.
    app.post(format!("{JOBS}/{printed_id}/post-finance"))
        .token(&token)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Akun kas tujuan tidak ditemukan." }));

    // Account inactive -> 400.
    let inactive_acc = "33333333-3333-4333-8333-333333333011";
    db::query!("INSERT INTO finance_accounts (id, name, type, balance, is_active) VALUES ({inactive_acc}::uuid, 'Kas Beku', 'cash', 1000, false)")
        .insert()
        .await?;
    app.post(format!("{JOBS}/{printed_id}/post-finance"))
        .token(&token)
        .json(json!({ "finance_account_id": inactive_acc }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Akun kas \"Kas Beku\" sedang nonaktif." }));

    // Happy path with active account + category 'Jasa Cetak & Print'.
    let cat_id = "44444444-4444-4444-8444-444444444001";
    db::query!(
        "INSERT INTO finance_categories (id, name, kind) VALUES ({cat_id}::uuid, 'Jasa Cetak & Print', 'income')"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO finance_accounts (id, name, type, balance, is_active) VALUES ({account_id}::uuid, 'Kas Utama', 'cash', 50000, true)")
        .insert()
        .await?;

    let posted = app
        .post(format!("{JOBS}/{printed_id}/post-finance"))
        .token(&token)
        .json(json!({ "finance_account_id": account_id }))
        .await;
    posted.assert_ok().assert_json(json!({
        "job": {
            "id": printed_id,
            "finance_account_id": account_id,
        },
        "finance_transaction": {
            "account_id": account_id,
            "category_id": cat_id,
            "type": "income",
            "amount": "12500",
            "reference_type": "print_job",
            "reference_id": printed_id,
            "status": "posted",
            "created_by": ACTOR,
        },
        "account_balance": "62500",
    }));
    let tx_id = posted.json()["finance_transaction"]["id"]
        .as_str()
        .expect("tx id")
        .to_owned();
    assert_eq!(posted.json()["job"]["finance_transaction_id"], tx_id);
    assert!(posted.json()["job"]["finance_posted_at"].is_string());

    app.assert_database_has("finance_accounts", json!({ "id": account_id, "balance": 62500 }))
        .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "module": "finance", "action": "post_print_income", "entity_id": tx_id }),
    )
    .await;
    app.assert_database_has(
        "audit_logs",
        json!({ "module": "printer", "action": "post_finance", "entity_id": printed_id }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:finance", "event_type": "print_income_posted" }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({ "channel": "erp:printer", "event_type": "job_finance_posted" }),
    )
    .await;

    // Duplicate post must return 409 without changing balance.
    app.post(format!("{JOBS}/{printed_id}/post-finance"))
        .token(&token)
        .json(json!({ "finance_account_id": account_id }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Print job ini sudah tercatat di transaksi keuangan." }));
    app.assert_database_has("finance_accounts", json!({ "id": account_id, "balance": 62500 }))
        .await;

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn delete_job_file_marks_deleted_preserves_existing_timestamp_and_audits(
    app: Application,
) -> laravel::Result<()> {
    let missing_file = format!("{JOBS}/{MISSING_JOB}/file");
    app.delete(&missing_file).await.assert_unauthorized();

    let view_only = grant_printer_user(
        "del-viewer",
        "00000000-0000-4000-8000-000000000090",
        "viewer",
        &["view"],
    )
    .await?;
    app.delete(&missing_file)
        .token(&view_only)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: insufficient permissions.",
            "required": "printer:delete",
            "role": "viewer",
        }));

    let token = grant_printer_user("file-deleter", ACTOR, "deleter", &["delete"]).await?;

    app.delete(format!("{JOBS}/bad-uuid/file"))
        .token(&token)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID print job tidak valid." }));

    app.delete(&missing_file)
        .token(&token)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Print job tidak ditemukan." }));

    let job_id = "22222222-2222-4222-8222-222222222070";
    app.freeze_time();
    insert_test_job(
        job_id,
        "PRT-20261203-DF70",
        "manual_web",
        "printed",
        "cleanup.pdf",
        None,
        None,
        3000,
        laravel::now().timestamp(),
        Some(laravel::now().timestamp()),
        None,
    )
    .await?;

    let first_delete = app.delete(format!("{JOBS}/{job_id}/file")).token(&token).await;
    first_delete.assert_ok();
    let first_deleted_at = first_delete.json()["job"]["file_deleted_at"]
        .as_str()
        .expect("file_deleted_at set")
        .to_owned();

    app.travel(1.minute());
    let second_delete = app.delete(format!("{JOBS}/{job_id}/file")).token(&token).await;
    second_delete.assert_ok();
    assert_eq!(second_delete.json()["job"]["file_deleted_at"], first_deleted_at);

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "module": "printer",
            "action": "delete_job_file",
            "entity_id": job_id,
            "after_data": {
                "file_object_key": "print-jobs/2026/12/sample.pdf",
                "deleted": true,
            },
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:printer",
            "event_type": "job_file_deleted",
            "payload": {
                "job_id": job_id,
                "job_code": "PRT-20261203-DF70",
            },
        }),
    )
    .await;

    Ok(())
}
