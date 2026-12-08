mod support;

use laravel::db;
use laravel::http::{Method, client};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const UPLOAD: &str = "/api/storage/presign-upload";
const DOWNLOAD: &str = "/api/storage/presign-download";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000e101";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000e102";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000e103";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000e104";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000e111";
const EMP_HR: &str = "00000000-0000-4000-8000-00000000e112";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000e113";
const EMP_NOP: &str = "00000000-0000-4000-8000-00000000e114";

struct Tokens {
    owner: String,
    hr: String,
    staff: String,
    nop: String,
}

async fn seed_storage() -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_HR}::uuid, 'hr', 'HR'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff'),
         ({ROLE_NOP}::uuid, 'guest', 'Guest')"
    )
    .insert()
    .await?;

    for (role, perms) in [
        (
            ROLE_OWNER,
            &[("finance", "view"), ("inventory", "view"), ("payroll", "view")][..],
        ),
        (ROLE_HR, &[("payroll", "view")][..]),
        (ROLE_STAFF, &[("inventory", "view"), ("payroll", "view")][..]),
    ] {
        for &(module, action) in perms {
            db::query!("INSERT INTO permissions (module, action) VALUES ({module}, {action}) ON CONFLICT DO NOTHING")
                .insert()
                .await?;
            db::query!(
                "INSERT INTO role_permissions (role_id, permission_id)
                 SELECT {role}::uuid, id FROM permissions WHERE module = {module} AND action = {action}"
            )
            .insert()
            .await?;
        }
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'st-owner', 'EK-S01', 'Owner Storage', 'stowner@example.test'),
         ({EMP_HR}::uuid, {ROLE_HR}::uuid, 'st-hr', 'EK-S03', 'HR Storage', 'sthr@example.test'),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'st-staff', 'EK-S02', 'Staff Storage', 'ststaff@example.test'),
         ({EMP_NOP}::uuid, {ROLE_NOP}::uuid, 'st-nop', 'EK-S99', 'Nop Storage', 'stnop@example.test')"
    )
    .insert()
    .await?;

    Ok(Tokens {
        owner: support::session_token("st-owner").await,
        hr: support::session_token("st-hr").await,
        staff: support::session_token("st-staff").await,
        nop: support::session_token("st-nop").await,
    })
}

fn mirror_sign_url(token: &'static str) -> impl Fn(&client::Request) -> client::FakeResponse {
    move |request: &client::Request| {
        let path = request
            .url()
            .split("/storage/v1")
            .nth(1)
            .expect("storage path")
            .to_owned();
        client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token={token}") }))
    }
}

#[laravel::test(app = support::with_storage_sessions)]
async fn presign_upload_validates_enforces_category_permissions_and_audits(app: Application) -> laravel::Result<()> {
    let tokens = seed_storage().await?;

    let http = client::fake().with(
        "supabase.internal.test/storage/v1/object/upload/sign/assets/*",
        |request: &client::Request| {
            let path = request
                .url()
                .split("/storage/v1")
                .nth(1)
                .expect("storage path")
                .to_owned();
            client::response().json(json!({ "url": format!("http://supabase-envoy:8000{path}?token=up1") }))
        },
    );

    app.post(UPLOAD)
        .json(json!({ "category": "selfie", "filename": "face.jpg", "content_type": "image/jpeg" }))
        .await
        .assert_unauthorized();

    let non_obj = app.post(UPLOAD).token(&tokens.owner).json(json!(["bad"])).await;
    non_obj.assert_bad_request();
    assert!(non_obj.json()["error"]["formErrors"][0].is_string());

    for (body, field) in [
        (
            json!({ "category": "unknown", "filename": "a.png", "content_type": "image/png" }),
            "category",
        ),
        (
            json!({ "category": "selfie", "filename": "", "content_type": "image/png" }),
            "filename",
        ),
        (
            json!({ "category": "selfie", "filename": "a.png", "content_type": "ab" }),
            "content_type",
        ),
    ] {
        let res = app.post(UPLOAD).token(&tokens.owner).json(body).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }
    app.assert_database_count("audit_logs", 0).await;

    // 1. release requires owner
    app.post(UPLOAD)
        .token(&tokens.staff)
        .json(json!({ "category": "release", "filename": "app.apk", "content_type": "application/vnd.android.package-archive" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: hanya Owner yang dapat mengunggah file rilis aplikasi." }));

    let release_res = app
        .post(UPLOAD)
        .token(&tokens.owner)
        .header("x-platform", "flutter")
        .json(json!({
            "category": "release",
            "filename": "app v2.apk",
            "content_type": "application/vnd.android.package-archive"
        }))
        .await;
    release_res.assert_ok();
    let release_json = release_res.json();
    let rel_key = release_json["object_key"].as_str().expect("object_key").to_owned();
    assert!(rel_key.starts_with("releases/android/"), "{rel_key}");
    assert!(rel_key.ends_with("-app_v2.apk"), "{rel_key}");
    assert_eq!(
        release_json["upload_url"],
        format!("https://supabase.example.test/storage/v1/object/upload/sign/assets/{rel_key}?token=up1")
    );
    assert_eq!(release_json["expires_in"], 900);
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": EMP_OWNER,
            "platform": "flutter",
            "module": "storage",
            "action": "presign_upload",
            "entity_id": rel_key
        }),
    )
    .await;
    let rel_cat =
        db::query!("SELECT after_data->>'category' FROM audit_logs WHERE module = 'storage' AND entity_id = {rel_key}")
            .scalar::<String>()
            .await?;
    assert_eq!(rel_cat.as_deref(), Some("release"));

    // 2. portfolio requires create/update + allowed image MIME
    app.post(UPLOAD)
        .token(&tokens.staff)
        .json(json!({ "category": "portfolio", "filename": "cover.webp", "content_type": "image/webp" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: Anda tidak memiliki izin mengunggah media portofolio." }));

    app.post(UPLOAD)
        .token(&tokens.owner)
        .json(json!({ "category": "portfolio", "filename": "cover.gif", "content_type": "image/gif" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Format gambar portofolio hanya mendukung WEBP, PNG, JPG, atau AVIF." }));

    let port_res = app
        .post(UPLOAD)
        .token(&tokens.owner)
        .json(json!({ "category": "portfolio", "filename": "cover.webp", "content_type": "IMAGE/WEBP" }))
        .await;
    port_res.assert_ok();
    assert!(
        port_res.json()["object_key"]
            .as_str()
            .unwrap()
            .starts_with(&format!("portfolio/{EMP_OWNER}/"))
    );

    // 3. print-jobs requires printer:create
    app.post(UPLOAD)
        .token(&tokens.staff)
        .json(json!({ "category": "print-jobs", "filename": "doc.pdf", "content_type": "application/pdf" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: Anda tidak memiliki izin mengunggah dokumen cetak." }));

    let pj_res = app
        .post(UPLOAD)
        .token(&tokens.owner)
        .json(json!({ "category": "print-jobs", "filename": "doc.pdf", "content_type": "application/pdf" }))
        .await;
    pj_res.assert_ok();
    assert!(
        pj_res.json()["object_key"]
            .as_str()
            .unwrap()
            .starts_with("print-jobs/20")
    );

    // 4. selfie allowed for any signed-in employee under their own folder
    let selfie_res = app
        .post(UPLOAD)
        .token(&tokens.staff)
        .json(json!({ "category": "selfie", "filename": "in.jpg", "content_type": "image/jpeg" }))
        .await;
    selfie_res.assert_ok();
    assert!(
        selfie_res.json()["object_key"]
            .as_str()
            .unwrap()
            .starts_with(&format!("selfie/{EMP_STAFF}/"))
    );

    http.assert_sent(|req| {
        req.url().contains("/storage/v1/object/upload/sign/assets/")
            && req.has_header("x-upsert", "true")
            && req.has_header("apikey", "service-role-secret")
    });
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn presign_download_rejects_unsafe_keys_and_enforces_owner_and_permission_matrix(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_storage().await?;

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/assets/*",
        mirror_sign_url("dl1"),
    );

    app.post(DOWNLOAD)
        .json(json!({ "object_key": format!("avatar/{EMP_STAFF}/pic.png") }))
        .await
        .assert_unauthorized();

    for bad_body in [json!({}), json!({ "object_key": "ab" })] {
        let res = app.post(DOWNLOAD).token(&tokens.owner).json(bad_body).await;
        res.assert_bad_request();
        assert!(res.json()["error"]["fieldErrors"]["object_key"][0].is_string());
    }

    for unsafe_key in [
        "single",
        "slips/../other/EK-001.pdf",
        "slips/./EK-001.pdf",
        "/slips/run/EK-001.pdf",
        "slips/run/EK-001.pdf/",
        "slips\\run\\EK-001.pdf",
        "slips//EK-001.pdf",
        "slips/run\u{0000}/EK-001.pdf",
    ] {
        app.post(DOWNLOAD)
            .token(&tokens.owner)
            .json(json!({ "object_key": unsafe_key }))
            .await
            .assert_bad_request()
            .assert_exact_json(json!({ "error": "Invalid object key." }));
    }

    // Per-employee folders (avatar, selfie, receipt)
    let own_avatar = format!("avatar/{EMP_STAFF}/pic.png");
    let dl_own = app
        .post(DOWNLOAD)
        .token(&tokens.staff)
        .json(json!({ "object_key": own_avatar }))
        .await;
    dl_own.assert_ok().assert_exact_json(json!({
        "object_key": own_avatar,
        "download_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/{own_avatar}?token=dl1"),
        "expires_in": 3600
    }));
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": EMP_STAFF,
            "module": "storage",
            "action": "presign_download",
            "entity_id": own_avatar
        }),
    )
    .await;

    for (token, key) in [
        (&tokens.owner, format!("selfie/{EMP_STAFF}/in.jpg")),
        (&tokens.staff, format!("receipt/{EMP_OWNER}/r1.jpg")),
        (&tokens.staff, "invoices/inv-1.pdf".to_owned()),
        (&tokens.staff, "portfolio/p1/cover.webp".to_owned()),
        (&tokens.staff, "print-jobs/2026/12/a.pdf".to_owned()),
        (&tokens.owner, "portfolio/only-two.webp".to_owned()),
        (&tokens.owner, "releases/android/app.apk".to_owned()),
    ] {
        app.post(DOWNLOAD)
            .token(token)
            .json(json!({ "object_key": key }))
            .await
            .assert_forbidden()
            .assert_exact_json(json!({ "error": "Forbidden: Anda tidak berhak mengunduh objek ini." }));
    }

    for (token, key) in [
        (&tokens.staff, "product/item-1/img.png"),
        (&tokens.owner, "invoices/inv-1.pdf"),
        (&tokens.owner, "portfolio/p1/cover.webp"),
        (&tokens.owner, "print-jobs/2026/12/a.pdf"),
    ] {
        app.post(DOWNLOAD)
            .token(token)
            .json(json!({ "object_key": key }))
            .await
            .assert_ok();
    }
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn presign_download_enforces_payroll_slip_ownership_and_manager_access(app: Application) -> laravel::Result<()> {
    let tokens = seed_storage().await?;

    let run_1 = "00000000-0000-4000-8000-00000000e201";
    let run_2 = "00000000-0000-4000-8000-00000000e202";
    db::query!(
        "INSERT INTO payroll_runs (id, period_start, period_end, status, created_by) VALUES
         ({run_1}::uuid, '2026-11-01'::date, '2026-11-30'::date, 'paid', {EMP_OWNER}::uuid),
         ({run_2}::uuid, '2026-12-01'::date, '2026-12-31'::date, 'paid', {EMP_OWNER}::uuid)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO payroll_items (payroll_run_id, employee_id, base_salary)
         VALUES ({run_1}::uuid, {EMP_STAFF}::uuid, 2500000)"
    )
    .insert()
    .await?;

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/assets/*",
        mirror_sign_url("slip1"),
    );

    let own_slip = format!("slips/{run_1}/EK-S02.pdf");
    app.post(DOWNLOAD)
        .token(&tokens.staff)
        .json(json!({ "object_key": own_slip }))
        .await
        .assert_ok();

    for denied_key in [
        format!("slips/{run_1}/EK-S01.pdf"),
        format!("slips/{run_2}/EK-S02.pdf"),
        "slips/not-a-uuid/EK-S02.pdf".to_owned(),
        format!("slips/{run_1}/nested/EK-S02.pdf"),
    ] {
        app.post(DOWNLOAD)
            .token(&tokens.staff)
            .json(json!({ "object_key": denied_key }))
            .await
            .assert_forbidden();
    }

    app.post(DOWNLOAD)
        .token(&tokens.hr)
        .json(json!({ "object_key": own_slip }))
        .await
        .assert_ok();
    app.post(DOWNLOAD)
        .token(&tokens.owner)
        .json(json!({ "object_key": own_slip }))
        .await
        .assert_ok();
    app.post(DOWNLOAD)
        .token(&tokens.nop)
        .json(json!({ "object_key": own_slip }))
        .await
        .assert_forbidden();
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn me_and_print_job_detail_sign_storage_urls_when_configured(app: Application) -> laravel::Result<()> {
    let tokens = seed_storage().await?;

    let avatar_key = format!("avatar/{EMP_OWNER}/me.webp");
    db::query!("UPDATE employees SET avatar_object_key = {avatar_key} WHERE id = {EMP_OWNER}::uuid")
        .update()
        .await?;

    let job_active = "00000000-0000-4000-8000-00000000e301";
    let job_deleted = "00000000-0000-4000-8000-00000000e302";
    let active_key = "print-jobs/2026/12/a.pdf";
    let deleted_key = "print-jobs/2026/12/b.pdf";
    db::query!(
        "INSERT INTO print_jobs (id, job_code, file_name, file_mime, file_size_bytes, file_object_key, status, file_deleted_at) VALUES
         ({job_active}::uuid, 'PRT-ST-1', 'a.pdf', 'application/pdf', 1024, {active_key}, 'queued', null),
         ({job_deleted}::uuid, 'PRT-ST-2', 'b.pdf', 'application/pdf', 1024, {deleted_key}, 'rejected', '2026-12-03T10:00:00Z'::timestamptz)"
    )
    .insert()
    .await?;

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/assets/*",
        mirror_sign_url("me1"),
    );

    let me = app.get("/api/me").token(&tokens.owner).await;
    me.assert_ok();
    assert_eq!(
        me.json()["employee"]["avatar_url"],
        format!("https://supabase.example.test/storage/v1/object/sign/assets/{avatar_key}?token=me1")
    );

    let active = app
        .get(format!("/api/print/jobs/{job_active}"))
        .token(&tokens.owner)
        .await;
    active.assert_ok();
    assert_eq!(
        active.json()["download_url"],
        format!("https://supabase.example.test/storage/v1/object/sign/assets/{active_key}?token=me1")
    );

    let deleted = app
        .get(format!("/api/print/jobs/{job_deleted}"))
        .token(&tokens.owner)
        .await;
    deleted.assert_ok();
    assert_eq!(deleted.json()["download_url"], Value::Null);
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn print_user_mutations_touch_signal_and_delete_storage_objects(app: Application) -> laravel::Result<()> {
    let tokens = seed_storage().await?;

    let dev_id = "00000000-0000-4000-8000-00000000e401";
    let job_approve = "00000000-0000-4000-8000-00000000e411";
    let job_reject = "00000000-0000-4000-8000-00000000e412";
    let job_printed = "00000000-0000-4000-8000-00000000e413";
    let rej_key = "print-jobs/2026/12/rej.pdf";
    let done_key = "print-jobs/2026/12/done.pdf";

    db::query!(
        "INSERT INTO print_devices (id, device_name, agent_token_hash, is_active)
         VALUES ({dev_id}::uuid, 'Printer Gudang', 'hash-dev-1', true)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO print_jobs (id, job_code, device_id, file_name, file_mime, file_size_bytes, file_object_key, status) VALUES
         ({job_approve}::uuid, 'PRT-SIG-1', {dev_id}::uuid, 'ap.pdf', 'application/pdf', 1024, 'print-jobs/2026/12/ap.pdf', 'pending_approval'),
         ({job_reject}::uuid, 'PRT-SIG-2', {dev_id}::uuid, 'rej.pdf', 'application/pdf', 1024, {rej_key}, 'pending_approval'),
         ({job_printed}::uuid, 'PRT-SIG-3', {dev_id}::uuid, 'done.pdf', 'application/pdf', 1024, {done_key}, 'printed')"
    )
    .insert()
    .await?;

    let http = client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/assets/print-signals/wakeup.json",
            json!({ "Key": "assets/print-signals/wakeup.json" }),
        )
        .with("supabase.internal.test/storage/v1/object/assets", json!([]));

    app.patch(format!("/api/print/devices/{dev_id}"))
        .token(&tokens.owner)
        .json(json!({ "device_name": "Printer Utama" }))
        .await
        .assert_ok();

    app.post(format!("/api/print/devices/{dev_id}/whatsapp"))
        .token(&tokens.owner)
        .json(json!({ "action": "connect_qr" }))
        .await
        .assert_ok();

    app.post("/api/print/jobs/manual")
        .token(&tokens.owner)
        .json(json!({
            "file_name": "manual.pdf",
            "file_mime": "application/pdf",
            "file_size_bytes": 2048,
            "file_object_key": "print-jobs/2026/12/manual.pdf",
            "device_id": dev_id,
            "auto_approve": true
        }))
        .await
        .assert_created();

    app.post(format!("/api/print/jobs/{job_approve}/approve"))
        .token(&tokens.owner)
        .json(json!({}))
        .await
        .assert_ok();

    app.post(format!("/api/print/jobs/{job_reject}/reject"))
        .token(&tokens.owner)
        .json(json!({ "reason": "Dokumen rusak" }))
        .await
        .assert_ok();

    app.post(format!("/api/print/jobs/{job_printed}/reprint"))
        .token(&tokens.owner)
        .await
        .assert_ok();

    // Deleting a file while the job is queued or printing is blocked (409 Conflict).
    app.delete(format!("/api/print/jobs/{job_printed}/file"))
        .token(&tokens.owner)
        .await
        .assert_status(409);

    db::query!("UPDATE print_jobs SET status = 'printed' WHERE id = {job_printed}::uuid")
        .update()
        .await?;

    app.delete(format!("/api/print/jobs/{job_printed}/file"))
        .token(&tokens.owner)
        .await
        .assert_ok();

    let recorded = http.recorded();
    let signals: Vec<String> = recorded
        .iter()
        .filter(|(req, _)| req.url().ends_with("/object/assets/print-signals/wakeup.json"))
        .filter_map(|(req, _)| req.data()["reason"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(
        signals,
        vec![
            "device_updated",
            "whatsapp:connect_qr",
            "manual_job_queued",
            "job_approved",
            "job_rejected",
            "job_requeued",
        ]
    );

    let deleted_prefixes: Vec<String> = recorded
        .iter()
        .filter(|(req, _)| req.method() == Method::DELETE && req.url().ends_with("/object/assets"))
        .filter_map(|(req, _)| req.data()["prefixes"][0].as_str().map(str::to_owned))
        .collect();
    assert_eq!(deleted_prefixes, vec![rej_key.to_owned(), done_key.to_owned()]);
    Ok(())
}
