mod support;

use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};

const CLOCK_IN: &str = "/api/attendance/clock-in";
const CLOCK_OUT: &str = "/api/attendance/clock-out";

const ROLE_HR: &str = "00000000-0000-4000-8000-00000000c701";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000c702";

const STAFF: &str = "00000000-0000-4000-8000-00000000c711";
const APPROVER: &str = "00000000-0000-4000-8000-00000000c712";
const OUTSIDER: &str = "00000000-0000-4000-8000-00000000c713";

const OFFICE_JKT: &str = "00000000-0000-4000-8000-00000000c721";
const OFFICE_EQUATOR: &str = "00000000-0000-4000-8000-00000000c722";
const MISSING: &str = "00000000-0000-4000-8000-00000000c7ff";

/// A unit vector, so a matching probe has distance 0 and an orthogonal one has distance sqrt(2).
fn selfie(name: &str) -> String {
    format!("selfie/{STAFF}/{name}")
}

/// The distance between two orthogonal unit faces, the way the service reports it: four decimal places.
fn orthogonal_distance() -> f64 {
    (2.0_f64.sqrt() * 10_000.0).round() / 10_000.0
}

fn basis(len: usize, index: usize) -> Vec<f64> {
    (0..len).map(|i| if i == index { 1.0 } else { 0.0 }).collect()
}

struct Tokens {
    approver: String,
    staff: String,
    outsider: String,
}

async fn seed() -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_HR}::uuid, 'hr', 'HR'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for (role, actions) in [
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
         ({STAFF}::uuid, {ROLE_STAFF}::uuid, 'clk-staff', 'EK-C01', 'Andi Staf', 'cstaff@example.test'),
         ({APPROVER}::uuid, {ROLE_HR}::uuid, 'clk-hr', 'EK-C02', 'Hr Penyetuju', 'chr@example.test'),
         ({OUTSIDER}::uuid, {ROLE_STAFF}::uuid, 'clk-out', 'EK-C03', 'Belum Masuk', 'cout@example.test')"
    )
    .insert()
    .await?;

    let enrolled = json!({ "web_faceapi_128d": basis(128, 0) });
    db::query!("UPDATE employees SET face_descriptors = {enrolled} WHERE id = {STAFF}::uuid")
        .update()
        .await?;

    db::query!(
        "INSERT INTO office_locations (id, name, latitude, longitude, radius_meters, work_start_time, work_end_time) VALUES
         ({OFFICE_JKT}::uuid, 'Kantor Pusat', -6.2, 106.8, 150, '09:00', '17:00'),
         ({OFFICE_EQUATOR}::uuid, 'Kantor Ekuator', 0, 0, 100, '09:00', '17:00')"
    )
    .insert()
    .await?;

    Ok(Tokens {
        approver: support::session_token("clk-hr").await,
        staff: support::session_token("clk-staff").await,
        outsider: support::session_token("clk-out").await,
    })
}

#[laravel::test(app = support::with_sessions)]
async fn clock_in_guards_verification_mock_gps_geofence_and_duplicates(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-04T02:30:00Z".parse::<Timestamp>()?);
    let tokens = seed().await?;

    app.post(CLOCK_IN).await.assert_unauthorized();
    app.post(CLOCK_IN)
        .token(&tokens.approver)
        .json(json!({ "office_id": OFFICE_JKT, "latitude": -6.2, "longitude": 106.8, "qr_token": "QR-1" }))
        .await
        .assert_forbidden();

    let missing_office = app
        .post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({ "latitude": -6.2, "longitude": 106.8, "qr_token": "QR-1" }))
        .await;
    missing_office.assert_bad_request();
    assert!(missing_office.json()["error"]["fieldErrors"]["office_id"][0].is_string());

    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({ "office_id": OFFICE_JKT, "latitude": -6.2, "longitude": 106.8 }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Verifikasi biometrik, scan wajah, atau QR kantor diperlukan untuk clock-in."
        }));

    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "qr_token": "QR-1",
            "device_info": { "is_mocked_gps": true }
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Lokasi palsu (Mock GPS) terdeteksi. Nonaktifkan Fake GPS untuk absensi."
        }));

    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({ "office_id": MISSING, "latitude": 0.0, "longitude": 0.0, "qr_token": "QR-1" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Office location not found." }));

    // 0.001 degrees of longitude at the equator is 111 m, past the 100 m radius.
    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({ "office_id": OFFICE_EQUATOR, "latitude": 0.0, "longitude": 0.001, "qr_token": "QR-1" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Outside geofence radius (111m > 100m allowed for Kantor Ekuator).",
            "distance_meters": 111,
            "radius_meters": 100
        }));

    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "selfie_object_key": selfie("in.jpg")
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Verifikasi scan wajah kamera langsung wajib dilakukan untuk absensi."
        }));

    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "selfie_object_key": selfie("in.jpg"),
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(128, 1)
        }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Wajah tidak cocok dengan data karyawan terdaftar (kemiripan 15%). Absensi ditolak.",
            "similarity_percent": 15,
            "face_mismatch": true
        }));

    // The mismatch is audited even though no attendance row is written.
    app.assert_database_count("attendances", 0).await;
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "module": "attendance",
            "action": "clock_in_face_mismatch",
            "entity_id": STAFF,
            "after_data": {
                "face_model": "web_faceapi_128d",
                "similarity_percent": 15,
                "distance": orthogonal_distance(),
                "selfie_object_key": selfie("in.jpg")
            }
        }),
    )
    .await;

    // A selfie key outside the caller's own folder is refused before anything is looked up or written.
    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "biometric_verified": true,
            "selfie_object_key": "print-jobs/2026/12/other.pdf"
        }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: object_key selfie bukan milik akun Anda." }));

    // A 20 m GPS accuracy shrinks the 111 m distance below the 100 m radius.
    let created = app
        .post(CLOCK_IN)
        .token(&tokens.staff)
        .header("x-platform", "flutter")
        .header("cf-connecting-ip", "203.0.113.9")
        .json(json!({
            "office_id": OFFICE_EQUATOR,
            "latitude": 0.0,
            "longitude": 0.001,
            "qr_token": "QR-OFFICE",
            "device_info": { "gps_accuracy_meters": 20, "brand": "Samsung" }
        }))
        .await;
    created.assert_created();
    let record = created.json()["record"].clone();
    let record_id = record["id"].as_str().expect("record id").to_owned();
    assert_eq!(created.json()["distance_meters"], 111);
    assert_eq!(record["employee_id"], STAFF);
    assert_eq!(record["office_id"], OFFICE_EQUATOR);
    assert_eq!(record["attendance_date"], "2026-12-04");
    assert_eq!(record["status"], "late");
    assert_eq!(record["late_minutes"], 30);
    assert_eq!(record["overtime_minutes"], 0);
    assert_eq!(record["clock_in_method"], "qr");
    assert_eq!(record["clock_in_ip"], "203.0.113.9");
    assert_eq!(record["clock_in_lat"], 0.0);
    assert_eq!(record["clock_in_lng"], 0.001);
    assert_eq!(record["clock_in_selfie_key"], Value::Null);
    assert_eq!(record["approval_status"], "pending");
    assert_eq!(
        record["clock_in_device"],
        json!({ "gps_accuracy_meters": 20, "brand": "Samsung" })
    );

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "platform": "flutter",
            "module": "attendance",
            "action": "clock_in",
            "entity_id": record_id
        }),
    )
    .await;
    let audited = db::query!(
        "SELECT after_data->>'distance_meters' AS distance, after_data->>'ip' AS ip, after_data->>'status' AS status
         FROM audit_logs WHERE action = 'clock_in'"
    )
    .select_one_as::<AuditedDistance>()
    .await?
    .expect("clock_in audit row");
    assert_eq!(audited.distance, "111");
    assert_eq!(audited.ip.as_deref(), Some("203.0.113.9"));
    assert_eq!(audited.status, "late");

    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:attendance",
            "event_type": "clock_in",
            "payload": {
                "attendance_id": record_id,
                "employee_id": STAFF,
                "employee_name": "Andi Staf",
                "status": "late",
                "late_minutes": 30
            }
        }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({
            "recipient_auth_user_id": "clk-hr",
            "actor_employee_id": STAFF,
            "module": "attendance",
            "event_type": "clock_in",
            "title": "Absensi masuk tercatat",
            "body": "Andi Staf clock-in terlambat 30 menit.",
            "entity_id": record_id
        }),
    )
    .await;

    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({ "office_id": OFFICE_EQUATOR, "latitude": 0.0, "longitude": 0.0, "qr_token": "QR-2" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Already clocked in today (2026-12-04)." }));
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn clock_in_before_work_start_records_biometric_device_and_proxy_ip(app: Application) -> laravel::Result<()> {
    // Jakarta 08:30, before the 09:00 start, so the day counts as present rather than late.
    app.travel_to("2026-12-04T01:30:00Z".parse::<Timestamp>()?);
    let tokens = seed().await?;

    // Web callers must not spoof mobile biometric_verified.
    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "biometric_verified": true
        }))
        .await
        .assert_forbidden();

    let created = app
        .post(CLOCK_IN)
        .token(&tokens.staff)
        .header("x-platform", "flutter")
        .header("x-real-ip", "203.0.113.7")
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "selfie_object_key": selfie("morning.jpg"),
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(128, 0),
            "biometric_verified": true,
            "verification_method": "face_scan",
            "device_info": { "local_ip": "192.168.1.5", "model": "Pixel 9" },
            "note": "  Datang awal  "
        }))
        .await;
    created.assert_created();
    let record = created.json()["record"].clone();
    assert_eq!(created.json()["distance_meters"], 0);
    assert_eq!(record["status"], "present");
    assert_eq!(record["late_minutes"], 0);
    assert_eq!(record["clock_in_method"], "face_scan");
    assert_eq!(record["clock_in_ip"], "203.0.113.7");
    assert_eq!(record["clock_in_selfie_key"], selfie("morning.jpg"));
    assert_eq!(record["note"], "Datang awal");
    // A device-reported biometric check skips the face comparison, so no similarity is stored.
    assert_eq!(
        record["clock_in_device"],
        json!({ "local_ip": "192.168.1.5", "model": "Pixel 9" })
    );
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn clock_in_with_a_matching_face_stores_the_similarity_percent(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-04T02:30:00Z".parse::<Timestamp>()?);
    let tokens = seed().await?;

    let created = app
        .post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "selfie_object_key": selfie("face.jpg"),
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(128, 0)
        }))
        .await;
    created.assert_created();
    let record = created.json()["record"].clone();
    assert_eq!(record["clock_in_method"], "face_scan");
    assert_eq!(record["clock_in_device"], json!({ "face_similarity_percent": 100 }));
    // No device_info and no header IP, so the record keeps a null IP.
    assert_eq!(record["clock_in_ip"], Value::Null);
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn clock_out_requires_clock_in_computes_overtime_and_keeps_the_note(app: Application) -> laravel::Result<()> {
    // Jakarta 18:00, an hour past the 17:00 end of the workday.
    app.travel_to("2026-12-04T11:00:00Z".parse::<Timestamp>()?);
    let tokens = seed().await?;

    app.post(CLOCK_OUT)
        .token(&tokens.outsider)
        .json(json!({ "biometric_verified": true }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "No clock-in record found for today (2026-12-04)." }));

    app.post(CLOCK_IN)
        .token(&tokens.staff)
        .json(json!({
            "office_id": OFFICE_JKT,
            "latitude": -6.2,
            "longitude": 106.8,
            "qr_token": "QR-MASUK",
            "note": "Pagi"
        }))
        .await
        .assert_created();

    // An empty body is valid for clock-out, but still needs one verification method.
    app.post(CLOCK_OUT)
        .token(&tokens.staff)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Verifikasi scan wajah, biometrik, atau QR kantor diperlukan untuk absen pulang."
        }));

    app.post(CLOCK_OUT)
        .token(&tokens.staff)
        .json(json!({ "qr_token": "QR-PULANG", "device_info": { "is_mocked_gps": true } }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Lokasi palsu (Mock GPS) terdeteksi. Nonaktifkan Fake GPS untuk absensi."
        }));

    app.post(CLOCK_OUT)
        .token(&tokens.staff)
        .json(json!({ "biometric_verified": true, "selfie_object_key": "invoices/1.pdf" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({ "error": "Forbidden: object_key selfie bukan milik akun Anda." }));

    let out = app
        .post(CLOCK_OUT)
        .token(&tokens.staff)
        .header("x-platform", "flutter")
        .json(json!({
            "qr_token": "QR-PULANG",
            "device_info": { "local_ip": "192.168.1.9" }
        }))
        .await;
    out.assert_ok();
    let record = out.json()["record"].clone();
    let record_id = record["id"].as_str().expect("record id").to_owned();
    assert_eq!(record["overtime_minutes"], 60);
    assert_eq!(record["late_minutes"], 540);
    assert_eq!(record["clock_out_method"], "qr");
    assert_eq!(record["clock_out_ip"], "192.168.1.9");
    assert_eq!(record["clock_out_lat"], Value::Null);
    assert_eq!(record["clock_out_lng"], Value::Null);
    assert_eq!(record["clock_out_selfie_key"], Value::Null);
    assert_eq!(record["clock_out_device"], json!({ "local_ip": "192.168.1.9" }));
    // An absent note keeps the one written at clock-in.
    assert_eq!(record["note"], "Pagi");
    assert!(record["clock_out_at"].is_string());

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "platform": "flutter",
            "module": "attendance",
            "action": "clock_out",
            "entity_id": record_id
        }),
    )
    .await;
    let snapshots = db::query!(
        "SELECT before_data->>'clock_out_at' AS before_out, after_data->>'overtime_minutes' AS after_overtime,
                after_data->>'ip' AS after_ip
         FROM audit_logs WHERE action = 'clock_out'"
    )
    .select_one_as::<ClockOutAudit>()
    .await?
    .expect("clock_out audit row");
    assert!(snapshots.before_out.is_none());
    assert_eq!(snapshots.after_overtime, "60");
    assert_eq!(snapshots.after_ip.as_deref(), Some("192.168.1.9"));

    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:attendance",
            "event_type": "clock_out",
            "payload": {
                "attendance_id": record_id,
                "employee_id": STAFF,
                "employee_name": "Andi Staf",
                "overtime_minutes": 60
            }
        }),
    )
    .await;
    app.assert_database_has(
        "notifications",
        json!({
            "recipient_auth_user_id": "clk-hr",
            "module": "attendance",
            "event_type": "clock_out",
            "title": "Absensi pulang tercatat",
            "body": "Andi Staf clock-out (lembur 60 menit).",
            "entity_id": record_id
        }),
    )
    .await;

    app.post(CLOCK_OUT)
        .token(&tokens.staff)
        .json(json!({ "qr_token": "QR-PULANG" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Already clocked out today (2026-12-04)." }));
    Ok(())
}

#[derive(db::FromRow)]
struct AuditedDistance {
    distance: String,
    ip: Option<String>,
    status: String,
}

#[derive(db::FromRow)]
struct ClockOutAudit {
    before_out: Option<String>,
    after_overtime: String,
    after_ip: Option<String>,
}
