mod support;

use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};

const SUMMARY: &str = "/api/me/profile-summary";
const PROFILE: &str = "/api/me/profile";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000d101";
const ROLE_FINANCE: &str = "00000000-0000-4000-8000-00000000d102";
const ROLE_WAREHOUSE: &str = "00000000-0000-4000-8000-00000000d103";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000d104";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000d105";

const ACTOR: &str = "00000000-0000-4000-8000-00000000d201";
const OTHER: &str = "00000000-0000-4000-8000-00000000d202";
const THIRD: &str = "00000000-0000-4000-8000-00000000d203";
const FOURTH: &str = "00000000-0000-4000-8000-00000000d204";
const FIFTH: &str = "00000000-0000-4000-8000-00000000d205";

const OFFICE_1: &str = "00000000-0000-4000-8000-00000000d301";
const OFFICE_2: &str = "00000000-0000-4000-8000-00000000d302";
const WH_1: &str = "00000000-0000-4000-8000-00000000d401";
const WH_2: &str = "00000000-0000-4000-8000-00000000d402";
const SUPPLIER_1: &str = "00000000-0000-4000-8000-00000000d501";

async fn ensure_role(id: &str, code: &str, name: &str, description: &str) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO roles (id, code, name, description) VALUES ({id}::uuid, {code}, {name}, {description})
         ON CONFLICT (code) DO NOTHING"
    )
    .insert()
    .await?;
    Ok(())
}

async fn grant_permission(role_id: &str, module: &str, action: &str) -> laravel::Result<()> {
    db::query!("INSERT INTO permissions (module, action) VALUES ({module}, {action}) ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT {role_id}::uuid, id FROM permissions WHERE module = {module} AND action = {action}
         ON CONFLICT DO NOTHING"
    )
    .insert()
    .await?;
    Ok(())
}

async fn revoke_permission(role_id: &str, module: &str, action: &str) -> laravel::Result<()> {
    db::query!(
        "DELETE FROM role_permissions
         WHERE role_id = {role_id}::uuid
           AND permission_id = (SELECT id FROM permissions WHERE module = {module} AND action = {action})"
    )
    .delete()
    .await?;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn patch_profile_validates_enforces_avatar_ownership_updates_and_audits(app: Application) -> laravel::Result<()> {
    ensure_role(ROLE_STAFF, "staff", "Staff", "Staf Operasional").await?;
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, username, phone, base_salary)
         VALUES
            ({ACTOR}::uuid, {ROLE_STAFF}::uuid, 'prof-actor', 'EK-P01', 'Budi Awal', 'budi@example.test', 'budi_old', '0811111', 5000000),
            ({OTHER}::uuid, {ROLE_STAFF}::uuid, 'prof-other', 'EK-P02', 'Orang Lain', 'other@example.test', 'taken_user', null, 4000000)"
    )
    .insert()
    .await?;
    let token = support::session_token("prof-actor").await;

    app.patch(PROFILE)
        .json(json!({ "full_name": "Budi Baru" }))
        .await
        .assert_unauthorized();

    let non_object = app.patch(PROFILE).token(&token).json(json!([])).await;
    non_object.assert_bad_request();
    assert!(non_object.json()["error"]["formErrors"][0].is_string());

    app.patch(PROFILE)
        .token(&token)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": {
                "formErrors": ["Minimal satu field profil harus diubah."],
                "fieldErrors": {}
            }
        }));

    for (field, value) in [
        ("full_name", json!("A")),
        ("full_name", json!("x".repeat(121))),
        ("full_name", Value::Null),
        ("username", json!("ab")),
        ("username", json!("bad name!")),
        ("username", json!("x".repeat(25))),
        ("username", json!(123)),
        ("phone", json!("x".repeat(33))),
        ("phone", json!(123)),
        ("avatar_object_key", json!("x".repeat(256))),
        ("avatar_object_key", json!(123)),
    ] {
        let mut body = json!({});
        body[field] = value;
        let response = app.patch(PROFILE).token(&token).json(body).await;
        response.assert_bad_request();
        assert!(response.json()["error"]["fieldErrors"][field][0].is_string(), "{field}");
    }

    app.patch(PROFILE)
        .token(&token)
        .json(json!({ "avatar_object_key": format!("avatar/{OTHER}/pic.png") }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: object_key avatar bukan milik akun Anda." }));

    app.patch(PROFILE)
        .token(&token)
        .json(json!({ "username": "  TAKEN_USER " }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Username sudah dipakai karyawan lain." }));

    app.assert_database_count("audit_logs", 0).await;
    app.assert_database_has(
        "employees",
        json!({ "id": ACTOR, "full_name": "Budi Awal", "username": "budi_old", "phone": "0811111" }),
    )
    .await;

    let avatar_key = format!("avatar/{ACTOR}/photo.png");
    let updated = app
        .patch(PROFILE)
        .token(&token)
        .header("x-platform", "flutter")
        .json(json!({
            "full_name": "  Budi Baru  ",
            "username": "  Budi.New_1 ",
            "phone": " 08123456789 ",
            "avatar_object_key": avatar_key
        }))
        .await;
    updated.assert_ok().assert_json(json!({
        "employee": {
            "id": ACTOR,
            "full_name": "Budi Baru",
            "username": "budi.new_1",
            "phone": "08123456789",
            "avatar_object_key": avatar_key,
            "base_salary": "5000000"
        },
        "avatar_url": null
    }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": ACTOR,
            "platform": "flutter",
            "module": "rbac",
            "action": "update_own_profile",
            "entity_id": ACTOR,
            "before_data": {
                "full_name": "Budi Awal",
                "username": "budi_old",
                "phone": "0811111",
                "avatar_object_key": null
            },
            "after_data": {
                "full_name": "Budi Baru",
                "username": "budi.new_1",
                "phone": "08123456789",
                "avatar_object_key": avatar_key
            }
        }),
    )
    .await;

    // Preserves non-null fields when updating only full_name.
    app.patch(PROFILE)
        .token(&token)
        .json(json!({ "full_name": "Budi Lagi" }))
        .await
        .assert_ok()
        .assert_json(json!({
            "employee": {
                "id": ACTOR,
                "full_name": "Budi Lagi",
                "username": "budi.new_1",
                "phone": "08123456789",
                "avatar_object_key": avatar_key
            }
        }));

    // Clearing nullable fields sets SQL NULL rather than keeping old values.
    app.patch(PROFILE)
        .token(&token)
        .json(json!({
            "username": null,
            "phone": "   ",
            "avatar_object_key": null
        }))
        .await
        .assert_ok()
        .assert_json(json!({
            "employee": {
                "id": ACTOR,
                "full_name": "Budi Lagi",
                "username": null,
                "phone": null,
                "avatar_object_key": null
            },
            "avatar_url": null
        }));
    app.assert_database_has(
        "employees",
        json!({
            "id": ACTOR,
            "full_name": "Budi Lagi",
            "username": null,
            "phone": null,
            "avatar_object_key": null
        }),
    )
    .await;
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn patch_profile_signs_avatar_url_when_storage_is_configured(app: Application) -> laravel::Result<()> {
    ensure_role(ROLE_STAFF, "staff", "Staff", "Staf").await?;
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
         VALUES ({ACTOR}::uuid, {ROLE_STAFF}::uuid, 'prof-storage', 'EK-PS1', 'Sari', 'sari@example.test')"
    )
    .insert()
    .await?;
    let token = support::session_token("prof-storage").await;

    let pic_key = format!("avatar/{ACTOR}/pic.jpg");
    let fail_key = format!("avatar/{ACTOR}/fail.jpg");
    let http = client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/sign/assets/avatar/*/fail.jpg",
            500,
        )
        .with(
            "supabase.internal.test/storage/v1/object/sign/assets/*",
            |request: &client::Request| {
                let path = request
                    .url()
                    .split("/storage/v1")
                    .nth(1)
                    .expect("storage path")
                    .to_owned();
                client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token=av1") }))
            },
        );

    let ok_res = app
        .patch(PROFILE)
        .token(&token)
        .json(json!({ "avatar_object_key": pic_key }))
        .await;
    ok_res.assert_ok().assert_json(json!({
        "employee": { "id": ACTOR, "avatar_object_key": pic_key },
        "avatar_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/{pic_key}?token=av1")
    }));
    assert!(!ok_res.text().contains("service-role-secret"));
    http.assert_sent(|request| {
        request
            .url()
            .contains(&format!("/storage/v1/object/sign/assets/{pic_key}"))
            && request.has_header("apikey", "service-role-secret")
    });

    // Storage signing error must gracefully fall back to avatar_url: null (matching safeAvatarDownloadUrl).
    app.patch(PROFILE)
        .token(&token)
        .json(json!({ "avatar_object_key": fail_key }))
        .await
        .assert_ok()
        .assert_json(json!({
            "employee": { "id": ACTOR, "avatar_object_key": fail_key },
            "avatar_url": null
        }));

    // Path traversal or non-avatar key must be rejected before storage access.
    for bad_avatar in ["../secret.jpg", "avatar/../selfie/x.jpg", "selfie/other.jpg"] {
        app.patch(PROFILE)
            .token(&token)
            .json(json!({ "avatar_object_key": bad_avatar }))
            .await
            .assert_forbidden();
    }
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn profile_summary_returns_personal_attendance_face_payroll_security_and_signed_urls(
    app: Application,
) -> laravel::Result<()> {
    app.get(SUMMARY).await.assert_unauthorized();

    // 2026-12-03T18:00:00Z == 2026-12-04 01:00:00 Asia/Jakarta (tests Jakarta midnight crossover).
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?);

    ensure_role(ROLE_STAFF, "staff", "Staff", "Staf Operasional").await?;
    grant_permission(ROLE_STAFF, "payroll", "view").await?;

    let valid_128: Vec<f64> = (0..128).map(|i| if i == 0 { 0.5 } else { 0.01 }).collect();
    let sample_128: Vec<f64> = (0..128).map(|i| if i == 1 { 0.6 } else { 0.02 }).collect();
    let zero_192: Vec<f64> = vec![0.0; 192];
    let descriptors = json!({
        "web_faceapi_128d": valid_128,
        "web_faceapi_128d_samples": [valid_128, sample_128, valid_128, [1.0, 2.0]],
        "mobile_facenet_192d": zero_192,
        "meta": {
            "poses": ["front", "   ", "left", "right"],
            "sample_count": 2
        }
    });

    let avatar_key = format!("avatar/{ACTOR}/me.png");
    let selfie_key = format!("selfie/{ACTOR}/ref.jpg");
    let enrolled_at = "2026-12-01T10:00:00Z".parse::<Timestamp>()?;

    db::query!(
        "INSERT INTO office_locations (id, name, latitude, longitude, radius_meters, work_start_time, work_end_time)
         VALUES ({OFFICE_1}::uuid, 'Kantor Pusat', -6.2, 106.8, 150, '09:00', '17:00')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO employees (
            id, role_id, auth_user_id, employee_code, full_name, email, base_salary,
            avatar_object_key, face_descriptors, face_reference_selfie_key, face_enrolled_at
         ) VALUES (
            {ACTOR}::uuid, {ROLE_STAFF}::uuid, 'sum-actor', 'EK-S01', 'Budi Summary', 'sum@example.test', 7500000,
            {avatar_key}, {descriptors}, {selfie_key}, {enrolled_at}
         ), (
            {OTHER}::uuid, {ROLE_STAFF}::uuid, 'sum-other', 'EK-S02', 'Budi Lain', 'other@example.test', 5000000,
            null, null, null, null
         )"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform) VALUES
         ('sum-actor', 'tok-w1', 'web'),
         ('sum-actor', 'tok-w2', 'web'),
         ('sum-actor', 'tok-f1', 'flutter'),
         ('sum-other', 'tok-other', 'web')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO notifications (recipient_auth_user_id, module, event_type, title, body, read_at) VALUES
         ('sum-actor', 'printer', 'a', 'Unread 1', 'Body 1', null),
         ('sum-actor', 'payroll', 'b', 'Unread 2', 'Body 2', null),
         ('sum-actor', 'rbac', 'c', 'Already Read', 'Body 3', now()),
         ('sum-other', 'rbac', 'd', 'Other Unread', 'Body 4', null)"
    )
    .insert()
    .await?;

    for idx in 1..=7 {
        let ts = format!("2026-12-03T0{idx}:00:00Z").parse::<Timestamp>()?;
        let action = format!("act_{idx}");
        db::query!(
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, created_at)
             VALUES ({ACTOR}::uuid, 'web', 'rbac', {action}, {ACTOR}, {ts})"
        )
        .insert()
        .await?;
    }

    let att_rows = [
        ("2026-12-04", "late", "approved", 15, 30, Some(OFFICE_1)),
        ("2026-12-03", "present", "approved", 0, 20, Some(OFFICE_1)),
        ("2026-12-02", "leave", "pending", 0, 0, None),
        ("2026-12-01", "sick", "approved", 0, 0, None),
        ("2026-11-30", "absent", "approved", 0, 0, None),
        ("2026-11-04", "present", "approved", 0, 0, None),
        ("2026-11-03", "present", "approved", 99, 99, None),
    ];
    for (date, status, approval, late_min, ot_min, office_id) in att_rows {
        let clock_in: Option<Timestamp> = if status == "present" || status == "late" {
            Some(format!("{date}T02:00:00Z").parse::<Timestamp>()?)
        } else {
            None
        };
        db::query!(
            "INSERT INTO attendances (employee_id, office_id, attendance_date, clock_in_at, status, approval_status, late_minutes, overtime_minutes, clock_in_method)
             VALUES ({ACTOR}::uuid, {office_id}::uuid, {date}::date, {clock_in}, {status}, {approval}, {late_min}, {ot_min}, 'face')"
        )
        .insert()
        .await?;
    }

    let paid_ts = "2026-12-01T12:00:00Z".parse::<Timestamp>()?;
    let runs = [
        (
            "00000000-0000-4000-8000-00000000e001",
            "2026-11-01",
            "2026-11-30",
            "paid",
            Some(paid_ts),
            9_007_199_254_740_993_i64,
            Some("slips/nov.pdf"),
        ),
        (
            "00000000-0000-4000-8000-00000000e002",
            "2026-10-01",
            "2026-10-31",
            "paid",
            Some(paid_ts),
            7_500_000_i64,
            None,
        ),
        (
            "00000000-0000-4000-8000-00000000e003",
            "2026-09-01",
            "2026-09-30",
            "approved",
            None,
            7_000_000_i64,
            None,
        ),
        (
            "00000000-0000-4000-8000-00000000e004",
            "2026-08-01",
            "2026-08-31",
            "paid",
            Some(paid_ts),
            6_500_000_i64,
            None,
        ),
    ];
    for (run_id, start, end, status, paid_at, base, slip_key) in runs {
        db::query!(
            "INSERT INTO payroll_runs (id, period_start, period_end, status, paid_at, created_by)
             VALUES ({run_id}::uuid, {start}::date, {end}::date, {status}, {paid_at}, {ACTOR}::uuid)"
        )
        .insert()
        .await?;
        db::query!(
            "INSERT INTO payroll_items (payroll_run_id, employee_id, base_salary, allowances, overtime_pay, deductions, slip_pdf_object_key)
             VALUES ({run_id}::uuid, {ACTOR}::uuid, {base}, 100000, 50000, 25000, {slip_key})"
        )
        .insert()
        .await?;
    }

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/assets/*",
        |request: &client::Request| {
            let path = request
                .url()
                .split("/storage/v1")
                .nth(1)
                .expect("storage path")
                .to_owned();
            client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token=sig") }))
        },
    );

    let token = support::session_token("sum-actor").await;
    let res = app.get(SUMMARY).token(&token).header("x-platform", "flutter").await;
    res.assert_ok();
    let json = res.json();

    assert_eq!(json["employee"]["id"], ACTOR);
    assert_eq!(json["employee"]["base_salary"], "7500000");
    assert_eq!(
        json["employee"]["avatar_url"],
        format!("https://supabase.example.test/storage/v1/object/sign/assets/{avatar_key}?token=sig")
    );
    assert_eq!(
        json["face_enrollment"],
        json!({
            "enrolled": true,
            "enrolled_at": format!("{enrolled_at:.3}"),
            "models": ["web_faceapi_128d"],
            "has_reference_photo": true,
            "reference_photo_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/{selfie_key}?token=sig"),
            "sample_count": 3,
            "poses": ["front", "left", "right"],
            "is_multi_pose": true
        })
    );
    assert_eq!(
        json["role"],
        json!({ "code": "staff", "name": "Staff", "description": "Staf Operasional" })
    );
    assert_eq!(json["permissions"], json!(["payroll:view"]));
    assert_eq!(json["platform"], "flutter");

    assert_eq!(json["security"]["registered_devices_count"], 3);
    assert_eq!(json["security"]["device_platforms"], json!({ "web": 2, "flutter": 1 }));
    assert_eq!(json["security"]["unread_notifications"], 2);
    let audits = json["security"]["recent_audit_actions"].as_array().expect("audits");
    assert_eq!(audits.len(), 6);
    assert_eq!(audits[0]["action"], "act_7");
    assert_eq!(audits[5]["action"], "act_2");

    assert_eq!(json["personal_attendance"]["days_window"], 30);
    assert_eq!(json["personal_attendance"]["present_days"], 3);
    assert_eq!(json["personal_attendance"]["late_days"], 1);
    assert_eq!(json["personal_attendance"]["leave_days"], 1);
    assert_eq!(json["personal_attendance"]["sick_days"], 1);
    assert_eq!(json["personal_attendance"]["total_late_minutes"], 15);
    assert_eq!(json["personal_attendance"]["total_overtime_minutes"], 50);
    assert_eq!(json["personal_attendance"]["today"]["attendance_date"], "2026-12-04");
    assert_eq!(json["personal_attendance"]["today"]["office_name"], "Kantor Pusat");
    let recent_att = json["personal_attendance"]["recent_records"]
        .as_array()
        .expect("recent att");
    assert_eq!(recent_att.len(), 5);
    assert_eq!(recent_att[0]["attendance_date"], "2026-12-04");
    assert_eq!(recent_att[4]["attendance_date"], "2026-11-30");

    let payroll = json["personal_payroll"].as_array().expect("payroll");
    assert_eq!(payroll.len(), 3);
    assert_eq!(payroll[0]["period_end"], "2026-11-30");
    assert_eq!(payroll[0]["base_salary"], "9007199254740993");
    assert_eq!(payroll[0]["net_salary"], "9007199254865993");
    assert_eq!(payroll[0]["has_pdf"], true);
    assert_eq!(payroll[1]["has_pdf"], false);
    assert_eq!(payroll[2]["period_end"], "2026-09-30");

    revoke_permission(ROLE_STAFF, "payroll", "view").await?;
    let without_payroll = app.get(SUMMARY).token(&token).await;
    without_payroll.assert_ok();
    assert_eq!(without_payroll.json()["personal_payroll"], json!([]));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn profile_summary_builds_owner_and_finance_role_workspaces(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-04T10:00:00Z".parse::<Timestamp>()?);

    ensure_role(ROLE_OWNER, "owner", "Owner", "Pemilik").await?;
    ensure_role(ROLE_FINANCE, "finance", "Finance", "Keuangan").await?;
    ensure_role(ROLE_STAFF, "staff", "Staff", "Staf").await?;
    grant_permission(ROLE_FINANCE, "finance", "view").await?;
    grant_permission(ROLE_FINANCE, "payroll", "view").await?;

    db::query!(
        "INSERT INTO office_locations (id, name, latitude, longitude, radius_meters, work_start_time, work_end_time) VALUES
         ({OFFICE_1}::uuid, 'Cabang B', -6.3, 106.9, 100, '08:30', '16:30'),
         ({OFFICE_2}::uuid, 'Kantor A', -6.2, 106.8, 150, '09:00', '17:00')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO warehouses (id, name, address, is_default) VALUES ({WH_1}::uuid, 'Gudang Utama', 'Jl 1', true)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, is_active) VALUES
         ({ACTOR}::uuid, {ROLE_OWNER}::uuid, 'ws-owner', 'EK-001', 'Owner Satu', 'own@example.test', true),
         ({OTHER}::uuid, {ROLE_FINANCE}::uuid, 'ws-finance', 'EK-002', 'Finance Satu', 'fin@example.test', true),
         ({THIRD}::uuid, {ROLE_STAFF}::uuid, null, 'EK-003', 'Staff Unclaimed', 'stf1@example.test', true),
         ({FOURTH}::uuid, {ROLE_STAFF}::uuid, null, 'EK-004', 'Staff Nonaktif', 'stf2@example.test', false)"
    )
    .insert()
    .await?;

    let acc1 = "00000000-0000-4000-8000-00000000f101";
    let acc2 = "00000000-0000-4000-8000-00000000f102";
    let acc3 = "00000000-0000-4000-8000-00000000f103";
    db::query!(
        "INSERT INTO finance_accounts (id, name, type, balance, is_active) VALUES
         ({acc1}::uuid, 'Kas Besar', 'cash', 1500000, true),
         ({acc2}::uuid, 'Bank BCA', 'bank', 2500000, true),
         ({acc3}::uuid, 'Kas Arsip', 'cash', 9999999, false)"
    )
    .insert()
    .await?;

    let inside_30 = "2026-12-01T10:00:00Z".parse::<Timestamp>()?;
    let outside_30 = "2026-10-15T10:00:00Z".parse::<Timestamp>()?;
    db::query!(
        "INSERT INTO finance_transactions (account_id, type, amount, status, created_by, transacted_at) VALUES
         ({acc1}::uuid, 'income', 100000, 'pending', {ACTOR}::uuid, {inside_30}),
         ({acc1}::uuid, 'income', 500000, 'posted', {ACTOR}::uuid, {inside_30}),
         ({acc1}::uuid, 'income', 900000, 'posted', {ACTOR}::uuid, {outside_30}),
         ({acc2}::uuid, 'expense', 200000, 'posted', {ACTOR}::uuid, {inside_30}),
         ({acc2}::uuid, 'expense', 300000, 'void', {ACTOR}::uuid, {inside_30})"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO finance_obligations (kind, counterparty_name, amount, paid_amount, status, created_by) VALUES
         ('receivable', 'Klien A', 1000, 250, 'partial', {ACTOR}::uuid),
         ('receivable', 'Klien B', 500, 0, 'open', {ACTOR}::uuid),
         ('receivable', 'Klien C', 800, 800, 'paid', {ACTOR}::uuid),
         ('payable', 'Vendor X', 2000, 500, 'partial', {ACTOR}::uuid),
         ('payable', 'Vendor Y', 400, 0, 'void', {ACTOR}::uuid)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO attendances (employee_id, attendance_date, status, approval_status) VALUES
         ({THIRD}::uuid, '2026-12-04'::date, 'leave', 'pending'),
         ({ACTOR}::uuid, '2026-12-04'::date, 'present', 'approved')"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO payroll_runs (period_start, period_end, status, created_by) VALUES
         ('2026-12-01'::date, '2026-12-31'::date, 'draft', {ACTOR}::uuid),
         ('2026-11-01'::date, '2026-11-30'::date, 'approved', {ACTOR}::uuid),
         ('2026-10-01'::date, '2026-10-31'::date, 'paid', {ACTOR}::uuid)"
    )
    .insert()
    .await?;

    let item_low = "00000000-0000-4000-8000-00000000f201";
    let item_ok = "00000000-0000-4000-8000-00000000f202";
    db::query!(
        "INSERT INTO inventory_items (id, sku, name, min_stock, is_active) VALUES
         ({item_low}::uuid, 'SKU-L', 'Tinta Hitam', 5, true),
         ({item_ok}::uuid, 'SKU-O', 'Kertas A4', 10, true)"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO inventory_stocks (item_id, warehouse_id, qty) VALUES
         ({item_low}::uuid, {WH_1}::uuid, 5),
         ({item_ok}::uuid, {WH_1}::uuid, 11)"
    )
    .insert()
    .await?;

    let ts_recent = "2026-12-04T09:00:00Z".parse::<Timestamp>()?;
    let ts_old = "2026-12-02T09:00:00Z".parse::<Timestamp>()?;
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, created_at) VALUES
         ({ACTOR}::uuid, 'web', 'rbac', 'a1', {ts_recent}),
         ({OTHER}::uuid, 'web', 'finance', 'a2', {ts_recent}),
         ({ACTOR}::uuid, 'web', 'rbac', 'a3', {ts_old})"
    )
    .insert()
    .await?;

    let owner_token = support::session_token("ws-owner").await;
    let owner_res = app.get(SUMMARY).token(&owner_token).await;
    owner_res.assert_ok();
    let ows = &owner_res.json()["role_workspace"];
    assert_eq!(ows["kind"], "owner");
    assert_eq!(
        ows["executive_metrics"],
        json!({
            "total_cash_balance": "4000000",
            "active_employees_count": 3,
            "unclaimed_employees_count": 1,
            "office_locations_count": 2,
            "warehouses_count": 1,
            "pending_finance_tx": 1,
            "pending_attendance_approvals": 1,
            "draft_payroll_runs": 1,
            "approved_unpaid_payroll_runs": 1,
            "low_stock_alerts": 1,
            "audit_events_24h": 2
        })
    );
    assert_eq!(ows["offices"][0]["name"], "Cabang B");
    assert!(ows["offices"][0]["latitude"].is_number());
    assert!(ows["offices"][0]["longitude"].is_number());
    assert_eq!(ows["offices"][1]["name"], "Kantor A");
    assert_eq!(
        ows["role_distribution"],
        json!([
            { "role_code": "finance", "role_name": "Finance", "employee_count": 1 },
            { "role_code": "owner", "role_name": "Owner", "employee_count": 1 },
            { "role_code": "staff", "role_name": "Staff", "employee_count": 1 }
        ])
    );

    let fin_token = support::session_token("ws-finance").await;
    let fin_res = app.get(SUMMARY).token(&fin_token).await;
    fin_res.assert_ok();
    let fws = &fin_res.json()["role_workspace"];
    assert_eq!(fws["kind"], "finance");
    assert_eq!(
        fws["finance_metrics"],
        json!({
            "total_cash_balance": "4000000",
            "active_accounts_count": 2,
            "pending_transactions_count": 1,
            "open_receivable_total": "1250",
            "open_payable_total": "1500",
            "month_income": "500000",
            "month_expense": "200000",
            "approved_payroll_to_pay": 1
        })
    );
    assert_eq!(
        fws["accounts_preview"],
        json!([
            { "id": acc2, "name": "Bank BCA", "type": "bank", "balance": "2500000" },
            { "id": acc1, "name": "Kas Besar", "type": "cash", "balance": "1500000" }
        ])
    );

    revoke_permission(ROLE_FINANCE, "payroll", "view").await?;
    let fin_no_pay = app.get(SUMMARY).token(&fin_token).await;
    fin_no_pay.assert_ok();
    assert_eq!(
        fin_no_pay.json()["role_workspace"]["finance_metrics"]["approved_payroll_to_pay"],
        0
    );
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn profile_summary_builds_warehouse_hr_and_staff_role_workspaces(app: Application) -> laravel::Result<()> {
    // 2026-12-03T18:00:00Z == 2026-12-04 Asia/Jakarta
    app.travel_to("2026-12-03T18:00:00Z".parse::<Timestamp>()?);

    ensure_role(ROLE_WAREHOUSE, "warehouse", "Warehouse", "Gudang").await?;
    ensure_role(ROLE_HR, "hr", "HR", "SDM").await?;
    ensure_role(ROLE_FINANCE, "finance", "Finance", "Keuangan").await?;
    ensure_role(ROLE_STAFF, "staff", "Staff", "Staf").await?;

    grant_permission(ROLE_WAREHOUSE, "inventory", "view").await?;
    grant_permission(ROLE_HR, "attendance", "view").await?;
    grant_permission(ROLE_HR, "rbac", "view").await?;
    grant_permission(ROLE_HR, "payroll", "view").await?;
    grant_permission(ROLE_STAFF, "attendance", "view").await?;
    grant_permission(ROLE_STAFF, "inventory", "view").await?;

    db::query!(
        "INSERT INTO office_locations (id, name, latitude, longitude, radius_meters, work_start_time, work_end_time) VALUES
         ({OFFICE_2}::uuid, 'Kantor B', -6.3, 106.9, 120, '08:00', '16:00'),
         ({OFFICE_1}::uuid, 'Kantor A', -6.2, 106.8, 150, '09:00', '17:00')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO warehouses (id, name, address, is_default) VALUES
         ({WH_2}::uuid, 'Gudang Cabang', 'Jl B', false),
         ({WH_1}::uuid, 'Gudang Pusat', 'Jl A', true)"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, is_active) VALUES
         ({ACTOR}::uuid, {ROLE_WAREHOUSE}::uuid, 'ws-wh', 'EK-W01', 'Budi Gudang', 'wh@example.test', true),
         ({OTHER}::uuid, {ROLE_HR}::uuid, 'ws-hr', 'EK-H01', 'Sari HR', 'hr@example.test', true),
         ({THIRD}::uuid, {ROLE_STAFF}::uuid, 'ws-stf', 'EK-U02', 'Andi Staf', 'stf@example.test', true),
         ({FOURTH}::uuid, {ROLE_FINANCE}::uuid, 'ws-fin-noperm', 'EK-U03', 'Fin Tanpa Izin', 'fnp@example.test', true),
         ({FIFTH}::uuid, {ROLE_STAFF}::uuid, null, 'EK-U01', 'Calon Aktif', 'uncl@example.test', true),
         ('00000000-0000-4000-8000-00000000d206'::uuid, {ROLE_STAFF}::uuid, null, 'EK-U00', 'Calon Nonaktif', 'inact@example.test', false)"
    )
    .insert()
    .await?;

    // Warehouse items, stocks, POs, and stock movements
    let items = [
        ("00000000-0000-4000-8000-00000000a101", "SKU-1", "Item 1", 10, true, 0),
        ("00000000-0000-4000-8000-00000000a102", "SKU-2", "Item 2", 10, true, 1),
        ("00000000-0000-4000-8000-00000000a103", "SKU-3", "Item 3", 10, true, 2),
        ("00000000-0000-4000-8000-00000000a104", "SKU-4", "Item 4", 10, true, 3),
        ("00000000-0000-4000-8000-00000000a105", "SKU-5", "Item 5", 10, false, 4),
    ];
    for (item_id, sku, name, min_stock, active, qty) in items {
        db::query!(
            "INSERT INTO inventory_items (id, sku, name, min_stock, is_active) VALUES ({item_id}::uuid, {sku}, {name}, {min_stock}, {active})"
        )
        .insert()
        .await?;
        db::query!(
            "INSERT INTO inventory_stocks (item_id, warehouse_id, qty) VALUES ({item_id}::uuid, {WH_1}::uuid, {qty})"
        )
        .insert()
        .await?;
    }
    // 6th low-stock alert & 1 healthy stock in WH_2
    db::query!(
        "INSERT INTO inventory_stocks (item_id, warehouse_id, qty) VALUES
         ('00000000-0000-4000-8000-00000000a101'::uuid, {WH_2}::uuid, 5),
         ('00000000-0000-4000-8000-00000000a102'::uuid, {WH_2}::uuid, 50)"
    )
    .insert()
    .await?;

    db::query!("INSERT INTO suppliers (id, name) VALUES ({SUPPLIER_1}::uuid, 'Supplier A')")
        .insert()
        .await?;
    for (idx, &status) in ["draft", "ordered", "received", "cancelled"].iter().enumerate() {
        let po = format!("PO-00{}", idx + 1);
        db::query!(
            "INSERT INTO purchase_orders (po_number, supplier_id, warehouse_id, status, created_by)
             VALUES ({po}, {SUPPLIER_1}::uuid, {WH_1}::uuid, {status}, {ACTOR}::uuid)"
        )
        .insert()
        .await?;
    }

    let ts_in = "2026-12-01T09:00:00Z".parse::<Timestamp>()?;
    let ts_old = "2026-10-01T09:00:00Z".parse::<Timestamp>()?;
    db::query!(
        "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, created_by, created_at) VALUES
         ('00000000-0000-4000-8000-00000000a101'::uuid, {WH_1}::uuid, 'in', 2, {ACTOR}::uuid, {ts_in}),
         ('00000000-0000-4000-8000-00000000a102'::uuid, {WH_1}::uuid, 'out', 1, {ACTOR}::uuid, {ts_in}),
         ('00000000-0000-4000-8000-00000000a101'::uuid, {WH_1}::uuid, 'in', 5, {ACTOR}::uuid, {ts_old}),
         ('00000000-0000-4000-8000-00000000a101'::uuid, {WH_1}::uuid, 'in', 3, {OTHER}::uuid, {ts_in})"
    )
    .insert()
    .await?;

    // Attendances & payrolls for HR branch (Jakarta today = 2026-12-04)
    db::query!(
        "INSERT INTO attendances (employee_id, attendance_date, status, approval_status, note) VALUES
         ({ACTOR}::uuid, '2026-12-04'::date, 'present', 'approved', null),
         ({OTHER}::uuid, '2026-12-04'::date, 'late', 'pending', 'Terlambat macet'),
         ({THIRD}::uuid, '2026-12-04'::date, 'leave', 'pending', 'Cuti 1'),
         ({THIRD}::uuid, '2026-12-03'::date, 'sick', 'pending', 'Sakit 2'),
         ({THIRD}::uuid, '2026-12-02'::date, 'leave', 'pending', 'Cuti 3'),
         ({THIRD}::uuid, '2026-12-01'::date, 'leave', 'pending', 'Cuti 4'),
         ({THIRD}::uuid, '2026-11-30'::date, 'leave', 'pending', 'Cuti 5')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO payroll_runs (period_start, period_end, status, created_by) VALUES
         ('2026-12-01'::date, '2026-12-31'::date, 'draft', {OTHER}::uuid),
         ('2026-11-01'::date, '2026-11-30'::date, 'approved', {OTHER}::uuid)"
    )
    .insert()
    .await?;

    // 1. Warehouse workspace
    let wh_token = support::session_token("ws-wh").await;
    let wh_res = app.get(SUMMARY).token(&wh_token).await;
    wh_res.assert_ok();
    let wws = &wh_res.json()["role_workspace"];
    assert_eq!(wws["kind"], "warehouse");
    assert_eq!(
        wws["warehouse_metrics"],
        json!({
            "warehouses_count": 2,
            "active_items_count": 4,
            "low_stock_alerts": 6,
            "open_purchase_orders": 2,
            "my_movements_30d": 2
        })
    );
    let low_preview = wws["low_stock_preview"].as_array().expect("low_stock_preview");
    assert_eq!(low_preview.len(), 5);
    assert_eq!(low_preview[0]["qty"], 0);
    assert_eq!(low_preview[0]["warehouse_name"], "Gudang Pusat");
    assert_eq!(low_preview[4]["qty"], 4);
    assert_eq!(wws["warehouses_list"][0]["name"], "Gudang Cabang");
    assert_eq!(wws["warehouses_list"][1]["name"], "Gudang Pusat");

    // 2. HR workspace (with rbac:view & payroll:view)
    let hr_token = support::session_token("ws-hr").await;
    let hr_res = app.get(SUMMARY).token(&hr_token).await;
    hr_res.assert_ok();
    let hws = &hr_res.json()["role_workspace"];
    assert_eq!(hws["kind"], "hr");
    assert_eq!(
        hws["hr_metrics"],
        json!({
            "active_employees_count": 5,
            "unclaimed_employees_count": 1,
            "present_today_count": 2,
            "pending_attendance_approvals": 6,
            "draft_payroll_runs": 1,
            "offices_count": 2
        })
    );
    let pending_leaves = hws["pending_leaves_preview"]
        .as_array()
        .expect("pending_leaves_preview");
    assert_eq!(pending_leaves.len(), 5);
    assert_eq!(pending_leaves[0]["attendance_date"], "2026-12-04");
    assert_eq!(
        hws["unclaimed_employees_preview"],
        json!([
            { "id": FIFTH, "employee_code": "EK-U01", "full_name": "Calon Aktif", "email": "uncl@example.test", "role_name": "Staff" }
        ])
    );

    // HR workspace without rbac:view and payroll:view
    revoke_permission(ROLE_HR, "rbac", "view").await?;
    revoke_permission(ROLE_HR, "payroll", "view").await?;
    let hr_limited = app.get(SUMMARY).token(&hr_token).await;
    hr_limited.assert_ok();
    assert_eq!(
        hr_limited.json()["role_workspace"]["hr_metrics"],
        json!({
            "active_employees_count": 0,
            "unclaimed_employees_count": 0,
            "present_today_count": 2,
            "pending_attendance_approvals": 6,
            "draft_payroll_runs": 0,
            "offices_count": 2
        })
    );
    assert_eq!(
        hr_limited.json()["role_workspace"]["unclaimed_employees_preview"],
        json!([])
    );

    // 3. Staff workspace (with attendance:view & inventory:view, omitting lat/lng)
    let stf_token = support::session_token("ws-stf").await;
    let stf_res = app.get(SUMMARY).token(&stf_token).await;
    stf_res.assert_ok();
    let sws = &stf_res.json()["role_workspace"];
    assert_eq!(sws["kind"], "staff");
    assert_eq!(
        sws["staff_metrics"],
        json!({ "offices_count": 2, "active_catalog_items": 4 })
    );
    assert_eq!(
        sws["offices"],
        json!([
            { "id": OFFICE_1, "name": "Kantor A", "radius_meters": 150, "work_start_time": "09:00", "work_end_time": "17:00" },
            { "id": OFFICE_2, "name": "Kantor B", "radius_meters": 120, "work_start_time": "08:00", "work_end_time": "16:00" }
        ])
    );
    assert!(sws["offices"][0].get("latitude").is_none());
    assert!(sws["offices"][0].get("longitude").is_none());

    // Staff without attendance:view / inventory:view
    revoke_permission(ROLE_STAFF, "attendance", "view").await?;
    revoke_permission(ROLE_STAFF, "inventory", "view").await?;
    let stf_empty = app.get(SUMMARY).token(&stf_token).await;
    stf_empty.assert_ok();
    assert_eq!(
        stf_empty.json()["role_workspace"],
        json!({
            "kind": "staff",
            "staff_metrics": { "offices_count": 0, "active_catalog_items": 0 },
            "offices": []
        })
    );

    // Finance user without finance:view falls back to staff workspace
    let fnp_token = support::session_token("ws-fin-noperm").await;
    let fnp_res = app.get(SUMMARY).token(&fnp_token).await;
    fnp_res.assert_ok();
    assert_eq!(fnp_res.json()["role_workspace"]["kind"], "staff");
    Ok(())
}
