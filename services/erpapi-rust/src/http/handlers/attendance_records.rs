use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Map, Value, json};

use super::attendance::{self, emit_event, into_rejected_response, rejected};
use super::print_jobs::{parse_optional_nullable_string, parse_required_string};
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::{ModuleNotice, notify_module_approvers_in_tx, parse_required_enum};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

const DECISIONS: [&str; 2] = ["approved", "rejected"];
const LEAVE_STATUSES: [&str; 2] = ["leave", "sick"];

#[laravel::query]
pub struct RecordQuery {
    pub limit: Option<String>,
}

/// `GET /api/attendance/records`: every attendance record, or only the caller's own unless their role oversees attendance.
pub async fn index(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Query(query): Query<RecordQuery>,
) -> laravel::Result<Json<Value>> {
    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|n| *n != 0)
        .unwrap_or(100)
        .min(300);
    let scope = if matches!(user.role.code.as_str(), "owner" | "hr" | "finance") {
        None
    } else {
        Some(user.employee.id)
    };

    let rows = db::query!(
        "SELECT a.id, a.employee_id, e.full_name AS employee_name, e.employee_code, a.office_id, o.name AS office_name,
                a.attendance_date::text AS attendance_date, a.clock_in_at, a.clock_out_at,
                a.clock_in_lat, a.clock_in_lng, a.clock_out_lat, a.clock_out_lng,
                a.clock_in_selfie_key, a.clock_out_selfie_key, a.clock_in_method, a.clock_out_method,
                a.clock_in_ip, a.clock_out_ip, a.clock_in_device, a.clock_out_device,
                a.status, a.late_minutes, a.overtime_minutes, a.note, a.approval_status, a.approved_by
         FROM attendances a
         JOIN employees e ON e.id = a.employee_id
         LEFT JOIN office_locations o ON o.id = a.office_id
         WHERE ({scope}::uuid IS NULL OR a.employee_id = {scope}::uuid)
         ORDER BY a.attendance_date DESC
         LIMIT {limit}"
    )
    .select_as::<ListedRecord>()
    .await?;

    let records: Vec<Value> = rows.into_iter().map(|record| record.0).collect();
    Ok(Json(json!({ "records": records })))
}

/// `POST /api/attendance/leave`: files a leave or sick day as pending, and asks the approvers to decide.
pub async fn leave(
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
    // The schema only checks the `YYYY-MM-DD` shape, as zod's regex does; the database judges the date itself.
    let attendance_date = object
        .get("attendance_date")
        .and_then(Value::as_str)
        .filter(|date| is_ymd_shaped(date))
        .map(str::to_owned);
    if attendance_date.is_none() {
        field_errors.insert("attendance_date".into(), json!(["Expected date in YYYY-MM-DD format"]));
    }
    let status = parse_required_enum(object, "status", &LEAVE_STATUSES, &mut field_errors);
    let note = parse_required_string(object, "note", 3, 400, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (attendance_date, status, note) = (
        attendance_date.expect("validated"),
        status.expect("validated"),
        note.expect("validated"),
    );

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let full_name = user.employee.full_name.clone();

    let record = db::transaction(async |tx| {
        let id = db::query!(
            tx,
            "INSERT INTO attendances (employee_id, attendance_date, status, note, approval_status)
             VALUES ({actor}, {attendance_date}::date, {status}, {note}, 'pending')
             RETURNING id"
        )
        .insert_returning_as::<Uuid>()
        .await?
        .expect("an inserted attendance must return its id");
        let record = attendance::load_record(tx, id)
            .await?
            .expect("the attendance just inserted must be readable");

        let entity = id.to_string();
        let after_data = record.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'attendance', 'request_leave', {entity}, {after_data})"
        )
        .insert()
        .await?;

        emit_event(
            tx,
            "leave_requested",
            json!({
                "attendance_id": id,
                "employee_id": actor,
                "employee_name": full_name,
                "attendance_date": attendance_date,
                "status": status,
            }),
        )
        .await?;

        notify_module_approvers_in_tx(
            tx,
            "attendance",
            ModuleNotice {
                event_type: "leave_requested",
                title: "Pengajuan izin baru",
                body: &format!("{full_name} mengajukan izin untuk {attendance_date}."),
                exclude_auth_user_id: user.employee.auth_user_id.as_deref(),
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;

        Ok(record)
    })
    .await?;

    Ok((StatusCode::CREATED, Json(json!({ "record": record.to_json() }))).into_response())
}

/// `POST /api/attendance/{id}/approve`: sets the approval decision and tells the employee who asked.
pub async fn approve(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(attendance_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid attendance id UUID.")));
    };

    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let decision = parse_required_enum(object, "decision", &DECISIONS, &mut field_errors);
    let note = parse_optional_nullable_string(object, "note", 300, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let decision = decision.expect("validated");

    let actor = user.employee.id;
    let actor_name = user.employee.full_name.clone();
    let auth_user_id = user.employee.auth_user_id.clone();
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(before) = attendance::load_record(tx, attendance_id).await? else {
            return Err(rejected(StatusCode::NOT_FOUND, "Attendance record not found."));
        };
        if before.employee_id == actor {
            return Err(rejected(
                StatusCode::FORBIDDEN,
                "Anda tidak dapat menyetujui atau menolak absensi milik sendiri.",
            ));
        }
        if before.approved_by.is_some() {
            return Err(rejected(
                StatusCode::CONFLICT,
                "Keputusan persetujuan absensi ini sudah final.",
            ));
        }

        let note = note.clone().or_else(|| before.note.clone());
        let note_value = note.as_deref();
        db::query!(
            tx,
            "UPDATE attendances SET approval_status = {decision}, approved_by = {actor}, note = {note_value}
             WHERE id = {attendance_id}"
        )
        .update()
        .await?;
        let row = attendance::load_record(tx, attendance_id)
            .await?
            .expect("the record just read must still exist");

        let entity = row.id.to_string();
        let before_data = before.to_json();
        let after_data = row.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'attendance', 'approve_attendance', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        emit_event(
            tx,
            "attendance_approval_updated",
            json!({
                "attendance_id": row.id,
                "employee_id": row.employee_id,
                "approval_status": row.approval_status,
            }),
        )
        .await?;

        let requester = db::query!(
            tx,
            "SELECT auth_user_id FROM employees WHERE id = {row.employee_id} LIMIT 1"
        )
        .select_one_as::<RequesterAuthId>()
        .await?
        .and_then(|row| row.auth_user_id)
        .filter(|auth_user_id| !auth_user_id.is_empty());

        if let Some(recipient) = requester
            && recipient != auth_user_id.as_deref().unwrap_or("")
        {
            let approved = row.approval_status == "approved";
            let title = if approved { "Izin Anda disetujui" } else { "Izin Anda ditolak" };
            let verdict = if approved { "setujui" } else { "tolak" };
            let body = format!(
                "Pengajuan izin {} telah di-{verdict} oleh {actor_name}.",
                row.attendance_date
            );
            let event_type = "attendance_approval_updated";
            db::query!(
                tx,
                "INSERT INTO notifications (recipient_auth_user_id, actor_employee_id, module, event_type, title, body, entity_id)
                 VALUES ({recipient}, {actor}, 'attendance', {event_type}, {title}, {body}, {entity})"
            )
            .insert()
            .await?;
        }

        Ok(row)
    })
    .await;

    let record = match outcome {
        Ok(record) => record,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "record": record.to_json() })).into_response())
}

/// Ten characters shaped `dddd-dd-dd`, as `^\d{4}-\d{2}-\d{2}$` requires, without judging whether the date exists.
fn is_ymd_shaped(date: &str) -> bool {
    date.len() == 10
        && date.bytes().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

#[derive(db::FromRow)]
struct RequesterAuthId {
    auth_user_id: Option<String>,
}

struct ListedRecord(Value);

impl db::FromRow for ListedRecord {
    fn from_row(row: &db::AnyRow) -> laravel::Result<Self> {
        let mut record = attendance::AttendanceRecord::from_row(row)?.to_json();
        record["employee_name"] = json!(row.try_get::<String>("employee_name")?);
        record["employee_code"] = json!(row.try_get::<String>("employee_code")?);
        record["office_name"] = json!(row.try_get::<Option<String>>("office_name")?);
        Ok(Self(record))
    }
}
