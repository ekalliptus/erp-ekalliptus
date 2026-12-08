use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::{Timestamp, ToSpan};
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::sign_download_optional;
use super::face;
use super::profile_workspace;
use super::rbac_employees_input::{body_of, employee_conflict, invalid};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::Employee;

const SIGNED_URL_TTL_SECONDS: i64 = 3600;

/// `GET /api/me/profile-summary`: personal profile, face enrollment, security, 30d attendance, payroll, and role workspace.
pub async fn show(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Json<Value>> {
    let now = laravel::now();
    let jakarta = now.in_tz("Asia/Jakarta").expect("Asia/Jakarta timezone should exist");
    let today_str = jakarta.format("%Y-%m-%d");
    let since_30 = now.minus(30.days());
    let since_30_str = since_30
        .in_tz("Asia/Jakarta")
        .expect("Asia/Jakarta timezone should exist")
        .format("%Y-%m-%d");
    let since_30_ts = since_30.timestamp();
    let since_24h_ts = now.minus(24.hours()).timestamp();

    let avatar_url = sign_download_optional(user.employee.avatar_object_key.as_deref(), SIGNED_URL_TTL_SECONDS).await;
    let reference_photo_url = face::reference_photo_url(&user.employee).await;

    let mut employee_json = user.employee.to_json();
    employee_json["avatar_url"] = json!(avatar_url);

    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");
    let employee_id = user.employee.id;

    let token_platforms = db::query!("SELECT platform FROM device_tokens WHERE auth_user_id = {auth_user_id}")
        .select_as::<String>()
        .await?;
    let web_devices = token_platforms.iter().filter(|p| p.as_str() == "web").count();
    let flutter_devices = token_platforms.iter().filter(|p| p.as_str() == "flutter").count();

    let unread_notifications = db::query!(
        "SELECT count(*)::int FROM notifications
         WHERE recipient_auth_user_id = {auth_user_id} AND read_at IS NULL"
    )
    .scalar::<i32>()
    .await?
    .unwrap_or(0);

    let recent_audits = db::query!(
        "SELECT id, module, action, platform, entity_id, created_at
         FROM audit_logs
         WHERE actor_id = {employee_id}
         ORDER BY created_at DESC
         LIMIT 6"
    )
    .select_as::<RecentAuditRow>()
    .await?;

    let att_rows = db::query!(
        "SELECT a.id, a.attendance_date::text AS attendance_date, a.clock_in_at, a.clock_out_at,
                a.status, a.approval_status, a.late_minutes, a.overtime_minutes, a.clock_in_method,
                o.name AS office_name
         FROM attendances a
         LEFT JOIN office_locations o ON o.id = a.office_id
         WHERE a.employee_id = {employee_id} AND a.attendance_date >= {since_30_str}::date
         ORDER BY a.attendance_date DESC"
    )
    .select_as::<AttendanceRow>()
    .await?;

    let payroll_rows = if user.permissions.contains("payroll:view") {
        db::query!(
            "SELECT pi.id AS item_id, pi.payroll_run_id, pr.period_start::text AS period_start,
                    pr.period_end::text AS period_end, pr.status AS run_status,
                    pi.base_salary, pi.allowances, pi.overtime_pay, pi.deductions, pi.net_salary,
                    pi.slip_pdf_object_key, pr.paid_at
             FROM payroll_items pi
             JOIN payroll_runs pr ON pr.id = pi.payroll_run_id
             WHERE pi.employee_id = {employee_id}
             ORDER BY pr.period_end DESC
             LIMIT 3"
        )
        .select_as::<PayrollRow>()
        .await?
    } else {
        Vec::new()
    };

    let role_workspace = profile_workspace::build(&user, &today_str, since_30_ts, since_24h_ts).await?;
    let face_enrollment = face::enrollment_summary(&user.employee, reference_photo_url);
    let personal_attendance = summarize_attendance(&att_rows, &today_str);

    Ok(Json(json!({
        "employee": employee_json,
        "face_enrollment": face_enrollment,
        "role": {
            "code": user.role.code,
            "name": user.role.name,
            "description": user.role.description,
        },
        "permissions": user.permissions,
        "platform": user.platform,
        "security": {
            "registered_devices_count": token_platforms.len(),
            "device_platforms": {
                "web": web_devices,
                "flutter": flutter_devices,
            },
            "unread_notifications": unread_notifications,
            "recent_audit_actions": recent_audits.iter().map(RecentAuditRow::to_json).collect::<Vec<_>>(),
        },
        "personal_attendance": personal_attendance,
        "personal_payroll": payroll_rows.iter().map(PayrollRow::to_json).collect::<Vec<_>>(),
        "role_workspace": role_workspace,
    })))
}

/// `PATCH /api/me/profile`: updates the caller's own profile fields, checks avatar ownership, and logs an audit entry.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match ProfilePatchInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    if let Some(Some(ref key)) = input.avatar_object_key
        && !key.is_empty()
        && (!super::storage::is_safe_object_key(key) || !key.starts_with(&format!("avatar/{}/", user.employee.id)))
    {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Forbidden: object_key avatar bukan milik akun Anda." })),
        )
            .into_response());
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let entity = actor.to_string();

    let next_full_name = input.full_name.unwrap_or_else(|| user.employee.full_name.clone());
    let next_username = input.username.unwrap_or_else(|| user.employee.username.clone());
    let next_phone = input.phone.unwrap_or_else(|| user.employee.phone.clone());
    let next_avatar = input
        .avatar_object_key
        .unwrap_or_else(|| user.employee.avatar_object_key.clone());

    let before_data = json!({
        "full_name": user.employee.full_name,
        "username": user.employee.username,
        "phone": user.employee.phone,
        "avatar_object_key": user.employee.avatar_object_key,
    });

    let result = db::transaction(async |tx| {
        let username_ref = next_username.as_deref();
        let phone_ref = next_phone.as_deref();
        let avatar_ref = next_avatar.as_deref();
        let updated = db::query!(
            tx,
            "UPDATE employees SET
                full_name = {next_full_name},
                username = {username_ref},
                phone = {phone_ref},
                avatar_object_key = {avatar_ref}
             WHERE id = {actor}
             RETURNING *"
        )
        .update_returning_as::<Employee>()
        .await?
        .expect("authenticated employee row must exist");

        let after_data = json!({
            "full_name": updated.full_name,
            "username": updated.username,
            "phone": updated.phone,
            "avatar_object_key": updated.avatar_object_key,
        });

        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'rbac', 'update_own_profile', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        Ok(updated)
    })
    .await;

    let updated = match result {
        Ok(updated) => updated,
        Err(error) => {
            if employee_conflict(&error).is_some() {
                return Ok((
                    StatusCode::CONFLICT,
                    Json(json!({ "error": "Username sudah dipakai karyawan lain." })),
                )
                    .into_response());
            }
            return Err(error);
        }
    };

    let avatar_url = sign_download_optional(updated.avatar_object_key.as_deref(), SIGNED_URL_TTL_SECONDS).await;
    Ok(Json(json!({
        "employee": updated.to_json(),
        "avatar_url": avatar_url,
    }))
    .into_response())
}

struct ProfilePatchInput {
    full_name: Option<String>,
    username: Option<Option<String>>,
    phone: Option<Option<String>>,
    avatar_object_key: Option<Option<String>>,
}

impl ProfilePatchInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let full_name = parse_optional_full_name(object, &mut field_errors);
        let username = parse_nullable_username(object, &mut field_errors);
        let phone = parse_nullable_trimmed_text(object, "phone", 32, true, &mut field_errors);
        let avatar_object_key = parse_nullable_trimmed_text(object, "avatar_object_key", 255, false, &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        if full_name.is_none() && username.is_none() && phone.is_none() && avatar_object_key.is_none() {
            return Err(json!({
                "formErrors": ["Minimal satu field profil harus diubah."],
                "fieldErrors": {},
            }));
        }

        Ok(Self {
            full_name,
            username,
            phone,
            avatar_object_key,
        })
    }
}

fn parse_optional_full_name(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<String> {
    let raw = object.get("full_name")?;
    let Some(text) = raw.as_str() else {
        field_errors.insert("full_name".into(), json!(["Expected string"]));
        return None;
    };
    let trimmed = text.trim();
    let count = trimmed.chars().count();
    if !(2..=120).contains(&count) {
        field_errors.insert("full_name".into(), json!(["Expected 2 to 120 characters"]));
        return None;
    }
    Some(trimmed.to_owned())
}

/// Three-state nullable parser: `None` = omitted, `Some(None)` = explicit `null`, `Some(Some(val))` = validated string.
fn parse_nullable_username(
    object: &Map<String, Value>,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match object.get("username")? {
        Value::Null => Some(None),
        Value::String(raw) => {
            let username = raw.trim().to_ascii_lowercase();
            let count = username.chars().count();
            if (3..=24).contains(&count)
                && username
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_')
            {
                Some(Some(username))
            } else {
                field_errors.insert(
                    "username".into(),
                    json!(["3 to 24 characters: lower-case letters, digits, dots, and underscores"]),
                );
                None
            }
        }
        _ => {
            field_errors.insert(
                "username".into(),
                json!(["3 to 24 characters: lower-case letters, digits, dots, and underscores"]),
            );
            None
        }
    }
}

/// Three-state nullable string parser matching `phone` (empty becomes `null`) and `avatar_object_key` in Node.
fn parse_nullable_trimmed_text(
    object: &Map<String, Value>,
    key: &str,
    max_len: usize,
    empty_as_null: bool,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match object.get(key)? {
        Value::Null => Some(None),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.chars().count() > max_len {
                field_errors.insert(key.into(), json!([format!("Expected at most {max_len} characters")]));
                return None;
            }
            if empty_as_null && trimmed.is_empty() {
                Some(None)
            } else {
                Some(Some(trimmed.to_owned()))
            }
        }
        _ => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn summarize_attendance(rows: &[AttendanceRow], today_str: &str) -> Value {
    let mut present_days: i64 = 0;
    let mut late_days: i64 = 0;
    let mut leave_days: i64 = 0;
    let mut sick_days: i64 = 0;
    let mut total_late_minutes: i64 = 0;
    let mut total_overtime_minutes: i64 = 0;
    let mut today: Option<Value> = None;

    for row in rows {
        if row.attendance_date == today_str {
            today = Some(row.to_json());
        }
        match row.status.as_str() {
            "present" => present_days += 1,
            "late" => {
                present_days += 1;
                late_days += 1;
            }
            "leave" => leave_days += 1,
            "sick" => sick_days += 1,
            _ => {}
        }
        total_late_minutes += i64::from(row.late_minutes);
        total_overtime_minutes += i64::from(row.overtime_minutes);
    }

    let recent_records: Vec<Value> = rows.iter().take(5).map(AttendanceRow::to_json).collect();

    json!({
        "days_window": 30,
        "present_days": present_days,
        "late_days": late_days,
        "leave_days": leave_days,
        "sick_days": sick_days,
        "total_late_minutes": total_late_minutes,
        "total_overtime_minutes": total_overtime_minutes,
        "today": today,
        "recent_records": recent_records,
    })
}

#[derive(db::FromRow)]
struct RecentAuditRow {
    id: Uuid,
    module: String,
    action: String,
    platform: String,
    entity_id: Option<String>,
    created_at: Timestamp,
}

impl RecentAuditRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "module": self.module,
            "action": self.action,
            "platform": self.platform,
            "entity_id": self.entity_id,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct AttendanceRow {
    id: Uuid,
    attendance_date: String,
    clock_in_at: Option<Timestamp>,
    clock_out_at: Option<Timestamp>,
    status: String,
    approval_status: String,
    late_minutes: i32,
    overtime_minutes: i32,
    clock_in_method: Option<String>,
    office_name: Option<String>,
}

impl AttendanceRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "attendance_date": self.attendance_date,
            "clock_in_at": self.clock_in_at.map(|ts| format!("{ts:.3}")),
            "clock_out_at": self.clock_out_at.map(|ts| format!("{ts:.3}")),
            "status": self.status,
            "approval_status": self.approval_status,
            "late_minutes": self.late_minutes,
            "overtime_minutes": self.overtime_minutes,
            "clock_in_method": self.clock_in_method,
            "office_name": self.office_name,
        })
    }
}

#[derive(db::FromRow)]
struct PayrollRow {
    item_id: Uuid,
    payroll_run_id: Uuid,
    period_start: String,
    period_end: String,
    run_status: String,
    base_salary: i64,
    allowances: i64,
    overtime_pay: i64,
    deductions: i64,
    net_salary: i64,
    slip_pdf_object_key: Option<String>,
    paid_at: Option<Timestamp>,
}

impl PayrollRow {
    fn to_json(&self) -> Value {
        json!({
            "item_id": self.item_id,
            "payroll_run_id": self.payroll_run_id,
            "period_start": self.period_start,
            "period_end": self.period_end,
            "run_status": self.run_status,
            "base_salary": self.base_salary.to_string(),
            "allowances": self.allowances.to_string(),
            "overtime_pay": self.overtime_pay.to_string(),
            "deductions": self.deductions.to_string(),
            "net_salary": self.net_salary.to_string(),
            "has_pdf": self.slip_pdf_object_key.as_deref().is_some_and(|key| !key.is_empty()),
            "paid_at": self.paid_at.map(|ts| format!("{ts:.3}")),
        })
    }
}
