//! Clock-in and clock-out, ported from `attendance.ts`: geofence, face verification, and the audit trail of each punch.

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use super::attendance::{
    self, emit_event, haversine_meters, into_rejected_response, jakarta_date_parts, rejected, resolve_ip,
};
use super::attendance_face::{FaceScan, verify_face_scan};
use super::face;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::{ModuleNotice, notify_module_approvers_in_tx, unique_constraint_name};
use crate::http::guards::{AuthenticatedEmployee, Platform};
use crate::models::print_device::parse_uuid;

const VERIFICATION_METHODS: [&str; 4] = ["biometric", "face_scan", "qr", "selfie"];
const FACE_MODELS: [&str; 2] = ["web_faceapi_128d", "mobile_facenet_192d"];
const DEVICE_TEXT_FIELDS: [(&str, usize); 8] = [
    ("brand", 80),
    ("model", 100),
    ("manufacturer", 80),
    ("os_version", 80),
    ("platform", 32),
    ("device_id", 128),
    ("local_ip", 64),
    ("biometric_type", 64),
];
const MAX_GPS_ACCURACY_METERS: f64 = 100_000.0;

/// `POST /api/attendance/clock-in`: records the day's arrival once its location and identity checks pass.
pub async fn clock_in(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let office_id = match object.get("office_id").and_then(Value::as_str).and_then(parse_uuid) {
        Some(id) => Some(id),
        None => {
            field_errors.insert("office_id".into(), json!(["Expected a UUID"]));
            None
        }
    };
    let input = ClockInput::read(object, true, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (input, office_id) = (input.expect("validated"), office_id.expect("validated"));
    let latitude = input.latitude.expect("clock-in requires a latitude");
    let longitude = input.longitude.expect("clock-in requires a longitude");

    if let Some(response) = foreign_selfie_response(&user, &input) {
        return Ok(response);
    }

    let verified_by_device = input.biometric_verified == Some(true);
    if verified_by_device && user.platform == Platform::Web {
        return Ok(error_response(
            StatusCode::FORBIDDEN,
            json!({ "error": "Verifikasi biometrik perangkat hanya tersedia di aplikasi mobile." }),
        ));
    }
    let has_qr = is_present(input.qr_token.as_deref());
    if !is_present(input.selfie_object_key.as_deref()) && !has_qr && !verified_by_device {
        return Ok(error_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Verifikasi biometrik, scan wajah, atau QR kantor diperlukan untuk clock-in." }),
        ));
    }
    if is_mocked_gps(input.device_info.as_ref()) {
        return Ok(error_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": MOCK_GPS_MESSAGE }),
        ));
    }

    let Some(office) = attendance::find_office(office_id).await? else {
        return Ok(error_response(
            StatusCode::NOT_FOUND,
            json!({ "error": "Office location not found." }),
        ));
    };

    // A reported GPS accuracy of up to 50 m widens what counts as being inside the geofence.
    let distance = haversine_meters(latitude, longitude, office.latitude, office.longitude);
    let accuracy = input
        .device_info
        .as_ref()
        .and_then(|info| info.get("gps_accuracy_meters"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let buffer = if accuracy.is_finite() && accuracy > 0.0 {
        accuracy.min(50.0)
    } else {
        0.0
    };
    let distance_meters = distance.round() as i64;
    if (distance - buffer).max(0.0) > f64::from(office.radius_meters) {
        return Ok(error_response(
            StatusCode::BAD_REQUEST,
            json!({
                "error": format!(
                    "Outside geofence radius ({distance_meters}m > {}m allowed for {}).",
                    office.radius_meters, office.name
                ),
                "distance_meters": distance_meters,
                "radius_meters": office.radius_meters,
            }),
        ));
    }

    let now = laravel::now().timestamp();
    let (date_str, minutes_of_day) = jakarta_date_parts(now);
    let late_minutes = (minutes_of_day - attendance::parse_hh_mm(&office.work_start_time)).max(0);
    let status = if late_minutes > 0 { "late" } else { "present" };

    let actor = user.employee.id;
    let already_in = db::query!(
        "SELECT clock_in_at FROM attendances WHERE employee_id = {actor} AND attendance_date = {date_str}::date LIMIT 1"
    )
    .select_one_as::<Option<Timestamp>>()
    .await?
    .flatten();
    if already_in.is_some() {
        return Ok(error_response(
            StatusCode::CONFLICT,
            json!({ "error": format!("Already clocked in today ({date_str}).") }),
        ));
    }

    let mut similarity = None;
    if !verified_by_device && !has_qr {
        match verify_face_scan(
            &user.employee,
            user.platform.as_str(),
            "clock_in_face_mismatch",
            input.selfie_object_key.as_deref(),
            input.face_model.as_deref(),
            input.face_descriptor.as_deref(),
        )
        .await?
        {
            FaceScan::Verified(percent) => similarity = Some(percent),
            FaceScan::Rejected(status, body) => return Ok(error_response(status, body)),
        }
    }

    let method = punch_method(verified_by_device, has_qr, input.verification_method.as_deref());
    let ip = resolve_ip(
        &request,
        input
            .device_info
            .as_ref()
            .and_then(|info| info.get("local_ip"))
            .and_then(Value::as_str),
    );
    let stored_device = stored_device(input.device_info.as_ref(), similarity);

    let platform = user.platform.as_str();
    let full_name = user.employee.full_name.clone();
    let approval_status = if has_qr && !verified_by_device && !is_present(input.selfie_object_key.as_deref()) {
        "pending"
    } else {
        "approved"
    };
    let outcome = db::transaction(async |tx| {
        let late_minutes = i32::try_from(late_minutes).unwrap_or(i32::MAX);
        let inserted = db::query!(
            tx,
            "INSERT INTO attendances (
                employee_id, office_id, attendance_date, clock_in_at, clock_in_lat, clock_in_lng,
                clock_in_selfie_key, clock_in_method, clock_in_ip, clock_in_device,
                status, late_minutes, overtime_minutes, note, approval_status
             ) VALUES (
                {actor}, {office_id}, {date_str}::date, {now}, {latitude}, {longitude},
                {input.selfie_object_key}, {method}, {ip}, {stored_device},
                {status}, {late_minutes}, 0, {input.note}, {approval_status}
             )
             RETURNING id"
        )
        .insert_returning_as::<Uuid>()
        .await
        .map_err(|error| {
            if unique_constraint_name(&error).as_deref() == Some("attendances_employee_date_uq") {
                rejected(StatusCode::CONFLICT, format!("Already clocked in today ({date_str})."))
            } else {
                error
            }
        })?
        .expect("an inserted attendance must return its id");
        let record = attendance::load_record(tx, inserted)
            .await?
            .expect("the attendance just inserted must be readable");

        let entity = record.id.to_string();
        let mut after_data = record.to_json();
        after_data["distance_meters"] = json!(distance_meters);
        after_data["ip"] = json!(ip);
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'attendance', 'clock_in', {entity}, {after_data})"
        )
        .insert()
        .await?;

        emit_event(
            tx,
            "clock_in",
            json!({
                "attendance_id": record.id,
                "employee_id": actor,
                "employee_name": full_name,
                "status": status,
                "late_minutes": record.late_minutes,
            }),
        )
        .await?;

        let late_suffix = if status == "late" {
            format!(" terlambat {} menit", record.late_minutes)
        } else {
            String::new()
        };
        notify_module_approvers_in_tx(
            tx,
            "attendance",
            ModuleNotice {
                event_type: "clock_in",
                title: "Absensi masuk tercatat",
                body: &format!("{full_name} clock-in{late_suffix}."),
                exclude_auth_user_id: user.employee.auth_user_id.as_deref(),
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;

        Ok(record)
    })
    .await;

    let record = match outcome {
        Ok(record) => record,
        Err(error) => return into_rejected_response(error),
    };
    Ok((
        StatusCode::CREATED,
        Json(json!({ "record": record.to_json(), "distance_meters": distance_meters })),
    )
        .into_response())
}

/// `POST /api/attendance/clock-out`: closes the day's record and counts the overtime past the office's closing time.
pub async fn clock_out(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    // An absent or unparsable body counts as `{}`, as the Node service's `.catch(() => ({}))` does.
    let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(json!({}));
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let input = ClockInput::read(object, false, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let input = input.expect("validated");

    if let Some(response) = foreign_selfie_response(&user, &input) {
        return Ok(response);
    }

    if is_mocked_gps(input.device_info.as_ref()) {
        return Ok(error_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": MOCK_GPS_MESSAGE }),
        ));
    }

    let now = laravel::now().timestamp();
    let (date_str, minutes_of_day) = jakarta_date_parts(now);
    let actor = user.employee.id;

    let today = db::transaction(async |tx| {
        let Some(today) = attendance::load_for_date(tx, actor, &date_str).await? else {
            return Err(rejected(
                StatusCode::NOT_FOUND,
                format!("No clock-in record found for today ({date_str})."),
            ));
        };
        if today.clock_in_at.is_none() {
            return Err(rejected(
                StatusCode::NOT_FOUND,
                format!("No clock-in record found for today ({date_str})."),
            ));
        }
        if today.clock_out_at.is_some() {
            return Err(rejected(
                StatusCode::CONFLICT,
                format!("Already clocked out today ({date_str})."),
            ));
        }
        Ok(today)
    })
    .await;
    let today = match today {
        Ok(today) => today,
        Err(error) => return into_rejected_response(error),
    };

    let verified_by_device = input.biometric_verified == Some(true);
    if verified_by_device && user.platform == Platform::Web {
        return Ok(error_response(
            StatusCode::FORBIDDEN,
            json!({ "error": "Verifikasi biometrik perangkat hanya tersedia di aplikasi mobile." }),
        ));
    }
    let has_qr = is_present(input.qr_token.as_deref());
    if !verified_by_device && !has_qr && input.selfie_object_key.is_none() {
        return Ok(error_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Verifikasi scan wajah, biometrik, atau QR kantor diperlukan untuk absen pulang." }),
        ));
    }

    let mut similarity = None;
    if !verified_by_device && !has_qr {
        match verify_face_scan(
            &user.employee,
            user.platform.as_str(),
            "clock_out_face_mismatch",
            input.selfie_object_key.as_deref(),
            input.face_model.as_deref(),
            input.face_descriptor.as_deref(),
        )
        .await?
        {
            FaceScan::Verified(percent) => similarity = Some(percent),
            FaceScan::Rejected(status, body) => return Ok(error_response(status, body)),
        }
    }

    let method = punch_method(verified_by_device, has_qr, input.verification_method.as_deref());
    let ip = resolve_ip(
        &request,
        input
            .device_info
            .as_ref()
            .and_then(|info| info.get("local_ip"))
            .and_then(Value::as_str),
    );
    let stored_device = stored_device(input.device_info.as_ref(), similarity);
    let note = input.note.or_else(|| today.note.clone());

    let platform = user.platform.as_str();
    let full_name = user.employee.full_name.clone();
    let outcome = db::transaction(async |tx| {
        let Some(today) = attendance::load_for_date(tx, actor, &date_str).await? else {
            return Err(rejected(
                StatusCode::NOT_FOUND,
                format!("No clock-in record found for today ({date_str})."),
            ));
        };
        if today.clock_in_at.is_none() {
            return Err(rejected(
                StatusCode::NOT_FOUND,
                format!("No clock-in record found for today ({date_str})."),
            ));
        }
        if today.clock_out_at.is_some() {
            return Err(rejected(
                StatusCode::CONFLICT,
                format!("Already clocked out today ({date_str})."),
            ));
        }

        // Without an office the day ends at 17:00, Node's default.
        let end_minutes = match today.office_id {
            Some(office_id) => match attendance::load_office(tx, office_id).await? {
                Some(office) => attendance::parse_hh_mm(&office.work_end_time),
                None => 17 * 60,
            },
            None => 17 * 60,
        };
        let overtime_minutes = i32::try_from((minutes_of_day - end_minutes).max(0)).unwrap_or(i32::MAX);

        db::query!(
            tx,
            "UPDATE attendances SET
                clock_out_at = {now}, clock_out_lat = {input.latitude}, clock_out_lng = {input.longitude},
                clock_out_selfie_key = {input.selfie_object_key}, clock_out_method = {method},
                clock_out_ip = {ip}, clock_out_device = {stored_device},
                overtime_minutes = {overtime_minutes}, note = {note}
             WHERE id = {today.id}"
        )
        .update()
        .await?;
        let record = attendance::load_record(tx, today.id)
            .await?
            .expect("the attendance just updated must be readable");

        let entity = record.id.to_string();
        let before_data = today.to_json();
        let mut after_data = record.to_json();
        after_data["ip"] = json!(ip);
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'attendance', 'clock_out', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        emit_event(
            tx,
            "clock_out",
            json!({
                "attendance_id": record.id,
                "employee_id": actor,
                "employee_name": full_name,
                "overtime_minutes": record.overtime_minutes,
            }),
        )
        .await?;

        let overtime_suffix = if record.overtime_minutes > 0 {
            format!(" (lembur {} menit)", record.overtime_minutes)
        } else {
            String::new()
        };
        notify_module_approvers_in_tx(
            tx,
            "attendance",
            ModuleNotice {
                event_type: "clock_out",
                title: "Absensi pulang tercatat",
                body: &format!("{full_name} clock-out{overtime_suffix}."),
                exclude_auth_user_id: user.employee.auth_user_id.as_deref(),
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;

        Ok(record)
    })
    .await;

    let record = match outcome {
        Ok(record) => record,
        Err(error) => return into_rejected_response(error),
    };
    Ok(Json(json!({ "record": record.to_json() })).into_response())
}

const MOCK_GPS_MESSAGE: &str = "Lokasi palsu (Mock GPS) terdeteksi. Nonaktifkan Fake GPS untuk absensi.";

struct ClockInput {
    latitude: Option<f64>,
    longitude: Option<f64>,
    selfie_object_key: Option<String>,
    qr_token: Option<String>,
    biometric_verified: Option<bool>,
    verification_method: Option<String>,
    face_model: Option<String>,
    face_descriptor: Option<Vec<f64>>,
    device_info: Option<Map<String, Value>>,
    note: Option<String>,
}

impl ClockInput {
    /// Reads `clockInSchema` or `clockOutSchema`; only clock-in requires the coordinates.
    fn read(object: &Map<String, Value>, clocking_in: bool, field_errors: &mut Map<String, Value>) -> Option<Self> {
        let latitude = read_coordinate(object, "latitude", 90.0, clocking_in, field_errors);
        let longitude = read_coordinate(object, "longitude", 180.0, clocking_in, field_errors);
        let selfie_min = if clocking_in { 3 } else { 0 };
        let selfie_object_key = read_text(object, "selfie_object_key", selfie_min, 255, field_errors);
        let qr_token = read_text(object, "qr_token", 3, 120, field_errors);
        let biometric_verified = match object.get("biometric_verified") {
            None => None,
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => {
                field_errors.insert("biometric_verified".into(), json!(["Expected boolean"]));
                None
            }
        };
        let verification_method = match object.get("verification_method") {
            None => None,
            Some(Value::String(value)) if VERIFICATION_METHODS.contains(&value.as_str()) => Some(value.clone()),
            Some(_) => {
                field_errors.insert(
                    "verification_method".into(),
                    json!([format!("Expected one of {}", VERIFICATION_METHODS.join(", "))]),
                );
                None
            }
        };
        let face_model = match object.get("face_model") {
            None | Some(Value::Null) => None,
            Some(Value::String(value)) if FACE_MODELS.contains(&value.as_str()) => Some(value.clone()),
            Some(_) => {
                field_errors.insert(
                    "face_model".into(),
                    json!([format!("Expected one of {}", FACE_MODELS.join(", "))]),
                );
                None
            }
        };
        let face_descriptor = read_descriptor(object, "face_descriptor", field_errors);
        let device_info = read_device_info(object, field_errors);
        let note = read_text(object, "note", 0, 300, field_errors);

        if !field_errors.is_empty() {
            return None;
        }

        Some(Self {
            latitude,
            longitude,
            selfie_object_key,
            qr_token,
            biometric_verified,
            verification_method,
            face_model,
            face_descriptor,
            device_info,
            note,
        })
    }
}

/// A selfie key is stored on the record and later handed to storage, so it must be the caller's own upload.
fn foreign_selfie_response(user: &AuthenticatedEmployee, input: &ClockInput) -> Option<Response> {
    let foreign = input
        .selfie_object_key
        .as_deref()
        .filter(|key| !key.is_empty())
        .is_some_and(|key| !face::owns_selfie_key(user.employee.id, key));
    foreign.then(|| error_response(StatusCode::FORBIDDEN, json!({ "error": face::SELFIE_NOT_OWNED })))
}

fn is_present(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

fn is_mocked_gps(device_info: Option<&Map<String, Value>>) -> bool {
    device_info
        .and_then(|info| info.get("is_mocked_gps"))
        .and_then(Value::as_bool)
        == Some(true)
}

fn punch_method(verified_by_device: bool, has_qr: bool, verification_method: Option<&str>) -> &'static str {
    if verified_by_device {
        if verification_method == Some("face_scan") {
            "face_scan"
        } else {
            "biometric"
        }
    } else if has_qr {
        "qr"
    } else {
        "face_scan"
    }
}

/// The device report as stored on the record, with the face similarity added when a scan was compared.
fn stored_device(device_info: Option<&Map<String, Value>>, similarity: Option<i64>) -> Option<Value> {
    let mut stored = device_info.cloned();
    if let Some(percent) = similarity {
        stored
            .get_or_insert_with(Map::new)
            .insert("face_similarity_percent".into(), json!(percent));
    }
    stored.map(Value::Object)
}

fn error_response(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn read_coordinate(
    object: &Map<String, Value>,
    key: &str,
    bound: f64,
    required: bool,
    field_errors: &mut Map<String, Value>,
) -> Option<f64> {
    match object.get(key) {
        None if required => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
        None => None,
        Some(raw) => match raw.as_f64().filter(|value| value.abs() <= bound) {
            Some(value) => Some(value),
            None => {
                field_errors.insert(
                    key.into(),
                    json!([format!("Expected a number between -{bound} and {bound}")]),
                );
                None
            }
        },
    }
}

/// `z.string().trim().min(min).max(max).optional().nullable()`: absent and null both read as absent.
fn read_text(
    object: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let text = raw.trim();
            let length = text.chars().count();
            if length < min || length > max {
                field_errors.insert(key.into(), json!([format!("Expected {min} to {max} characters")]));
                None
            } else {
                Some(text.to_owned())
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

/// `faceDescriptorSchema`: 128 to 192 finite numbers. Which exact length is legal is the model's decision.
fn read_descriptor(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<Vec<f64>> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) if (128..=192).contains(&items.len()) => {
            match items.iter().map(Value::as_f64).collect::<Option<Vec<_>>>() {
                Some(vector) => Some(vector),
                None => {
                    field_errors.insert(key.into(), json!(["Expected 128 to 192 numbers"]));
                    None
                }
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected 128 to 192 numbers"]));
            None
        }
    }
}

/// `attendanceDeviceInfoSchema`: a nullable object whose known fields are trimmed, bounded, and whose unknown ones are dropped.
fn read_device_info(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<Map<String, Value>> {
    let raw = object.get("device_info")?;
    if raw.is_null() {
        return None;
    }
    let Some(info) = raw.as_object() else {
        field_errors.insert("device_info".into(), json!(["Expected object"]));
        return None;
    };

    let mut out = Map::new();
    let mut reject = |field: &str, message: String| {
        field_errors.insert(format!("device_info.{field}"), json!([message]));
    };
    for (field, max) in DEVICE_TEXT_FIELDS {
        match info.get(field) {
            None => {}
            Some(Value::Null) => {
                out.insert(field.into(), Value::Null);
            }
            Some(Value::String(text)) => {
                let trimmed = text.trim();
                if trimmed.chars().count() > max {
                    reject(field, format!("Expected at most {max} characters"));
                } else {
                    out.insert(field.into(), json!(trimmed));
                }
            }
            Some(_) => reject(field, "Expected string".to_owned()),
        }
    }
    for field in ["is_physical_device", "is_mocked_gps"] {
        match info.get(field) {
            None => {}
            Some(Value::Null) => {
                out.insert(field.into(), Value::Null);
            }
            Some(Value::Bool(value)) => {
                out.insert(field.into(), json!(value));
            }
            Some(_) => reject(field, "Expected boolean".to_owned()),
        }
    }
    for (field, max) in [
        ("gps_accuracy_meters", MAX_GPS_ACCURACY_METERS),
        ("face_similarity_percent", 100.0),
    ] {
        match info.get(field) {
            None => {}
            Some(Value::Null) => {
                out.insert(field.into(), Value::Null);
            }
            Some(value) => match value.as_f64().filter(|value| (0.0..=max).contains(value)) {
                // Keep the number as written: Node stores `20`, not `20.0`.
                Some(_) => {
                    out.insert(field.into(), value.clone());
                }
                None => reject(field, format!("Expected a number between 0 and {max}")),
            },
        }
    }
    Some(out)
}
