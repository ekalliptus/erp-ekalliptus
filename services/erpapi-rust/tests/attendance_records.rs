mod support;

use laravel::db;
use laravel::testing::prelude::*;
use serde_json::json;

const RECORDS: &str = "/api/attendance/records";
const LEAVE: &str = "/api/attendance/leave";
const APPROVE: &str = "/api/attendance";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000b701";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000b702";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000b703";

const OWNER: &str = "00000000-0000-4000-8000-00000000b711";
const HR: &str = "00000000-0000-4000-8000-00000000b712";
const STAFF: &str = "00000000-0000-4000-8000-00000000b713";

const OFFICE_1: &str = "00000000-0000-4000-8000-00000000b721";
const REC_OLD: &str = "00000000-0000-4000-8000-00000000b731";
const REC_NEW: &str = "00000000-0000-4000-8000-00000000b732";
const REC_OWNER: &str = "00000000-0000-4000-8000-00000000b733";
const MISSING: &str = "00000000-0000-4000-8000-00000000b7ff";

struct Tokens {
    owner: String,
    hr: String,
    staff: String,
}

async fn seed() -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_HR}::uuid, 'hr', 'HR'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for (role, actions) in [
        (ROLE_OWNER, &["view"][..]),
        (ROLE_HR, &["view", "approve"][..]),
        (ROLE_STAFF, &["view", "create"][..]),
    ] {
        for &action in actions {
            db::query!(
                "INSERT INTO permissions (module, action) VALUES ('attendance', {action}) ON CONFLICT DO NOTHING"
            )
            .insert()
            .await?;
            db::query!(
                "INSERT INTO role_permissions (role_id, permission_id)
                 SELECT {role}::uuid, id FROM permissions WHERE module = 'attendance' AND action = {action}"
            )
            .insert()
            .await?;
        }
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({OWNER}::uuid, {ROLE_OWNER}::uuid, 'rec-owner', 'EK-R01', 'Owner Rekap', 'rowner@example.test'),
         ({HR}::uuid, {ROLE_HR}::uuid, 'rec-hr', 'EK-R02', 'Hr Rekap', 'rhr@example.test'),
         ({STAFF}::uuid, {ROLE_STAFF}::uuid, 'rec-staff', 'EK-R03', 'Andi Staf', 'rstaff@example.test')"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO office_locations (id, name, latitude, longitude, radius_meters, work_start_time, work_end_time)
         VALUES ({OFFICE_1}::uuid, 'Kantor Pusat', -6.2, 106.8, 150, '09:00', '17:00')"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO attendances (
            id, employee_id, office_id, attendance_date, clock_in_at, clock_in_lat, clock_in_lng,
            clock_in_selfie_key, clock_in_method, clock_in_ip, clock_in_device,
            status, late_minutes, note, approval_status
         ) VALUES (
            {REC_NEW}::uuid, {STAFF}::uuid, {OFFICE_1}::uuid, '2026-12-04'::date,
            '2026-12-04T02:00:00Z'::timestamptz, -6.2, 106.8,
            'selfie/new.jpg', 'face_scan', '10.0.0.1', '{{\"brand\": \"Samsung\"}}'::jsonb,
            'late', 15, 'Macet', 'approved'
         ), (
            {REC_OLD}::uuid, {STAFF}::uuid, null, '2026-12-03'::date, null, null, null,
            null, null, null, null,
            'leave', 0, 'Cuti', 'pending'
         ), (
            {REC_OWNER}::uuid, {OWNER}::uuid, {OFFICE_1}::uuid, '2026-12-04'::date,
            '2026-12-04T01:00:00Z'::timestamptz, -6.2, 106.8,
            null, 'qr', null, null, 'present', 0, null, 'approved'
         )"
    )
    .insert()
    .await?;

    Ok(Tokens {
        owner: support::session_token("rec-owner").await,
        hr: support::session_token("rec-hr").await,
        staff: support::session_token("rec-staff").await,
    })
}

#[laravel::test(app = support::with_sessions)]
async fn records_are_scoped_by_role_and_limited(app: Application) -> laravel::Result<()> {
    let tokens = seed().await?;

    app.get(RECORDS).await.assert_unauthorized();

    let own = app.get(RECORDS).token(&tokens.staff).await;
    own.assert_ok();
    let own_json = own.json();
    let own_rows = own_json["records"].as_array().expect("records");
    assert_eq!(own_rows.len(), 2);
    assert_eq!(
        own_rows[0],
        json!({
            "id": REC_NEW,
            "employee_id": STAFF,
            "employee_name": "Andi Staf",
            "employee_code": "EK-R03",
            "office_id": OFFICE_1,
            "office_name": "Kantor Pusat",
            "attendance_date": "2026-12-04",
            "clock_in_at": "2026-12-04T02:00:00.000Z",
            "clock_out_at": null,
            "clock_in_lat": -6.2,
            "clock_in_lng": 106.8,
            "clock_out_lat": null,
            "clock_out_lng": null,
            "clock_in_selfie_key": "selfie/new.jpg",
            "clock_out_selfie_key": null,
            "clock_in_method": "face_scan",
            "clock_out_method": null,
            "clock_in_ip": "10.0.0.1",
            "clock_out_ip": null,
            "clock_in_device": { "brand": "Samsung" },
            "clock_out_device": null,
            "status": "late",
            "late_minutes": 15,
            "overtime_minutes": 0,
            "note": "Macet",
            "approval_status": "approved",
            "approved_by": null
        })
    );
    // The row without an office keeps `office_name` null instead of disappearing.
    assert_eq!(own_rows[1]["id"], REC_OLD);
    assert_eq!(own_rows[1]["office_id"], json!(null));
    assert_eq!(own_rows[1]["office_name"], json!(null));

    let all = app.get(RECORDS).token(&tokens.hr).await;
    all.assert_ok();
    assert_eq!(all.json()["records"].as_array().unwrap().len(), 3);

    let limited = app.get(format!("{RECORDS}?limit=1")).token(&tokens.hr).await;
    limited.assert_ok();
    let limited_json = limited.json();
    let limited_rows = limited_json["records"].as_array().unwrap();
    assert_eq!(limited_rows.len(), 1);
    assert_eq!(limited_rows[0]["attendance_date"], "2026-12-04");

    let unparsable = app.get(format!("{RECORDS}?limit=abc")).token(&tokens.hr).await;
    unparsable.assert_ok();
    let unparsable_json = unparsable.json();
    assert_eq!(unparsable_json["records"].as_array().unwrap().len(), 3);
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn leave_requests_are_created_pending_and_notify_approvers(app: Application) -> laravel::Result<()> {
    let tokens = seed().await?;

    // `owner` holds `attendance:view` only, so it may not create a leave request.
    app.post(LEAVE)
        .token(&tokens.owner)
        .json(json!({ "attendance_date": "2026-12-10", "status": "leave", "note": "Acara keluarga" }))
        .await
        .assert_forbidden();
    app.post(LEAVE).await.assert_unauthorized();

    for (body, field) in [
        (
            json!({ "attendance_date": "10-12-2026", "status": "leave", "note": "Acara keluarga" }),
            "attendance_date",
        ),
        (
            json!({ "attendance_date": "2026-12-10", "status": "holiday", "note": "Libur" }),
            "status",
        ),
        (
            json!({ "attendance_date": "2026-12-10", "status": "leave", "note": "ab" }),
            "note",
        ),
        (json!({ "attendance_date": "2026-12-10", "status": "leave" }), "note"),
    ] {
        let res = app.post(LEAVE).token(&tokens.staff).json(body).await;
        res.assert_bad_request();
        assert!(
            res.json()["error"]["fieldErrors"][field][0].is_string(),
            "expected a fieldErrors entry for {field}"
        );
    }
    app.assert_database_count("audit_logs", 0).await;

    let created = app
        .post(LEAVE)
        .token(&tokens.staff)
        .header("x-platform", "flutter")
        .json(json!({ "attendance_date": "2026-12-10", "status": "sick", "note": "  Demam tinggi  " }))
        .await;
    created.assert_created();
    let record = created.json()["record"].clone();
    let record_id = record["id"].as_str().expect("record id").to_owned();
    assert_eq!(
        record,
        json!({
            "id": record_id,
            "employee_id": STAFF,
            "office_id": null,
            "attendance_date": "2026-12-10",
            "clock_in_at": null,
            "clock_out_at": null,
            "clock_in_lat": null,
            "clock_in_lng": null,
            "clock_out_lat": null,
            "clock_out_lng": null,
            "clock_in_selfie_key": null,
            "clock_out_selfie_key": null,
            "clock_in_method": null,
            "clock_out_method": null,
            "clock_in_ip": null,
            "clock_out_ip": null,
            "clock_in_device": null,
            "clock_out_device": null,
            "status": "sick",
            "late_minutes": 0,
            "overtime_minutes": 0,
            "note": "Demam tinggi",
            "approval_status": "pending",
            "approved_by": null
        })
    );

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "platform": "flutter",
            "module": "attendance",
            "action": "request_leave",
            "entity_id": record_id
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:attendance",
            "event_type": "leave_requested",
            "payload": {
                "attendance_id": record_id,
                "employee_id": STAFF,
                "employee_name": "Andi Staf",
                "attendance_date": "2026-12-10",
                "status": "sick"
            }
        }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({
            "recipient_auth_user_id": "rec-hr",
            "actor_employee_id": STAFF,
            "module": "attendance",
            "event_type": "leave_requested",
            "title": "Pengajuan izin baru",
            "body": "Andi Staf mengajukan izin untuk 2026-12-10.",
            "entity_id": record_id
        }),
    )
    .await;
    app.assert_database_count("notifications", 1).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn approve_sets_the_decision_notifies_the_employee_and_audits(app: Application) -> laravel::Result<()> {
    let tokens = seed().await?;

    app.post(format!("{APPROVE}/{REC_OLD}/approve"))
        .token(&tokens.staff)
        .json(json!({ "decision": "approved" }))
        .await
        .assert_forbidden();

    app.post(format!("{APPROVE}/bukan-uuid/approve"))
        .token(&tokens.hr)
        .json(json!({ "decision": "approved" }))
        .await
        .assert_bad_request();

    app.post(format!("{APPROVE}/{MISSING}/approve"))
        .token(&tokens.hr)
        .json(json!({ "decision": "approved" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Attendance record not found." }));

    app.post(format!("{APPROVE}/{REC_OLD}/approve"))
        .token(&tokens.hr)
        .json(json!({ "decision": "maybe" }))
        .await
        .assert_bad_request();

    app.assert_database_count("audit_logs", 0).await;

    // An absent note keeps the request's own note.
    let approved = app
        .post(format!("{APPROVE}/{REC_OLD}/approve"))
        .token(&tokens.hr)
        .json(json!({ "decision": "approved" }))
        .await;
    approved.assert_ok();
    let record = approved.json()["record"].clone();
    assert_eq!(record["id"], REC_OLD);
    assert_eq!(record["approval_status"], "approved");
    assert_eq!(record["approved_by"], HR);
    assert_eq!(record["note"], "Cuti");

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": HR,
            "platform": "web",
            "module": "attendance",
            "action": "approve_attendance",
            "entity_id": REC_OLD
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:attendance",
            "event_type": "attendance_approval_updated",
            "payload": {
                "attendance_id": REC_OLD,
                "employee_id": STAFF,
                "approval_status": "approved"
            }
        }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({
            "recipient_auth_user_id": "rec-staff",
            "module": "attendance",
            "event_type": "attendance_approval_updated",
            "title": "Izin Anda disetujui",
            "body": "Pengajuan izin 2026-12-03 telah di-setujui oleh Hr Rekap.",
            "entity_id": REC_OLD
        }),
    )
    .await;

    // An explicit note replaces the old one, and a rejection words the notification differently.
    let rejected = app
        .post(format!("{APPROVE}/{REC_NEW}/approve"))
        .token(&tokens.hr)
        .json(json!({ "decision": "rejected", "note": "  Bukti tidak lengkap  " }))
        .await;
    rejected.assert_ok();
    assert_eq!(rejected.json()["record"]["approval_status"], "rejected");
    assert_eq!(rejected.json()["record"]["note"], "Bukti tidak lengkap");

    app.assert_database_has(
        "notifications",
        json!({
            "recipient_auth_user_id": "rec-staff",
            "event_type": "attendance_approval_updated",
            "title": "Izin Anda ditolak",
            "body": "Pengajuan izin 2026-12-04 telah di-tolak oleh Hr Rekap.",
            "entity_id": REC_NEW
        }),
    )
    .await;
    Ok(())
}
