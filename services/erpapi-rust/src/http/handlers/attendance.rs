//! Helpers the attendance routes share: the Jakarta working day, geofence distance, client IP, and the row shape.

use laravel::db::{self, AnyTransaction};
use laravel::http::Request;

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::actions::realtime::emit_erp_event_in_tx;

/// The Jakarta calendar date and the minutes past its midnight, which the working day is measured against.
pub(super) fn jakarta_date_parts(now: Timestamp) -> (String, i64) {
    let jakarta = now.in_tz("Asia/Jakarta").expect("Asia/Jakarta timezone should exist");
    let clock = jakarta.format("%H:%M");
    (jakarta.format("%Y-%m-%d"), parse_hh_mm(&clock))
}

/// `HH:MM` as minutes past midnight, treating a missing or unparsable part as zero.
pub(super) fn parse_hh_mm(value: &str) -> i64 {
    let mut parts = value.split(':');
    let hours = parts
        .next()
        .and_then(|part| part.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let minutes = parts
        .next()
        .and_then(|part| part.trim().parse::<i64>().ok())
        .unwrap_or(0);
    hours * 60 + minutes
}

/// Great-circle distance in metres. Multiplying by pi before dividing keeps this bit-identical to the Node service.
pub(super) fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const EARTH_RADIUS_METERS: f64 = 6_371_000.0;
    let to_radians = |degrees: f64| degrees * std::f64::consts::PI / 180.0;

    let d_lat = to_radians(lat2 - lat1);
    let d_lon = to_radians(lon2 - lon1);
    let a = (d_lat / 2.0).sin().powi(2) + to_radians(lat1).cos() * to_radians(lat2).cos() * (d_lon / 2.0).sin().powi(2);

    2.0 * EARTH_RADIUS_METERS * a.sqrt().atan2((1.0 - a).sqrt())
}

/// The IP an attendance record stores: the first proxy header that is present, or else what the device reported.
pub(super) fn resolve_ip(request: &Request, local_ip: Option<&str>) -> Option<String> {
    let forwarded = request
        .header("x-forwarded-for")
        .and_then(|value| value.split(',').next())
        .map(str::trim);
    let from_proxy = request
        .header("cf-connecting-ip")
        .or(forwarded)
        .or_else(|| request.header("x-real-ip").map(str::trim));

    match from_proxy {
        // An empty header still counts as an answer, as `??` does in the Node service.
        Some(ip) => Some(ip.to_owned()),
        None => local_ip.map(str::trim).filter(|ip| !ip.is_empty()).map(str::to_owned),
    }
}

pub(super) async fn emit_event(tx: &mut AnyTransaction<'_>, event_type: &str, payload: Value) -> laravel::Result<()> {
    emit_erp_event_in_tx(tx, "erp:attendance", event_type, &payload).await?;
    Ok(())
}

pub(super) use crate::actions::finance::{into_rejected_response, rejected};

/// One row of `attendances`, with the date read as text so it serialises the way the Node service does.
#[derive(Clone, Debug, db::FromRow)]
pub(super) struct AttendanceRecord {
    pub id: Uuid,
    pub employee_id: Uuid,
    pub office_id: Option<Uuid>,
    pub attendance_date: String,
    pub clock_in_at: Option<Timestamp>,
    pub clock_out_at: Option<Timestamp>,
    pub clock_in_lat: Option<f64>,
    pub clock_in_lng: Option<f64>,
    pub clock_out_lat: Option<f64>,
    pub clock_out_lng: Option<f64>,
    pub clock_in_selfie_key: Option<String>,
    pub clock_out_selfie_key: Option<String>,
    pub clock_in_method: Option<String>,
    pub clock_out_method: Option<String>,
    pub clock_in_ip: Option<String>,
    pub clock_out_ip: Option<String>,
    #[db(json)]
    pub clock_in_device: Option<Value>,
    #[db(json)]
    pub clock_out_device: Option<Value>,
    pub status: String,
    pub late_minutes: i32,
    pub overtime_minutes: i32,
    pub note: Option<String>,
    pub approval_status: String,
    pub approved_by: Option<Uuid>,
}

impl AttendanceRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "employee_id": self.employee_id,
            "office_id": self.office_id,
            "attendance_date": self.attendance_date,
            "clock_in_at": self.clock_in_at.map(|at| format!("{at:.3}")),
            "clock_out_at": self.clock_out_at.map(|at| format!("{at:.3}")),
            "clock_in_lat": self.clock_in_lat,
            "clock_in_lng": self.clock_in_lng,
            "clock_out_lat": self.clock_out_lat,
            "clock_out_lng": self.clock_out_lng,
            "clock_in_selfie_key": self.clock_in_selfie_key,
            "clock_out_selfie_key": self.clock_out_selfie_key,
            "clock_in_method": self.clock_in_method,
            "clock_out_method": self.clock_out_method,
            "clock_in_ip": self.clock_in_ip,
            "clock_out_ip": self.clock_out_ip,
            "clock_in_device": self.clock_in_device,
            "clock_out_device": self.clock_out_device,
            "status": self.status,
            "late_minutes": self.late_minutes,
            "overtime_minutes": self.overtime_minutes,
            "note": self.note,
            "approval_status": self.approval_status,
            "approved_by": self.approved_by,
        })
    }
}

/// Reads back a row this request just wrote, so the caller can answer with the whole record.
pub(super) async fn load_record(tx: &mut AnyTransaction<'_>, id: Uuid) -> laravel::Result<Option<AttendanceRecord>> {
    db::query!(
        tx,
        "SELECT id, employee_id, office_id, attendance_date::text AS attendance_date, clock_in_at, clock_out_at,
                clock_in_lat, clock_in_lng, clock_out_lat, clock_out_lng, clock_in_selfie_key, clock_out_selfie_key,
                clock_in_method, clock_out_method, clock_in_ip, clock_out_ip, clock_in_device, clock_out_device,
                status, late_minutes, overtime_minutes, note, approval_status, approved_by
         FROM attendances WHERE id = {id} FOR UPDATE"
    )
    .select_one_as::<AttendanceRecord>()
    .await
}

/// Today's row for one employee, or `None` when they have not clocked in or requested leave.
pub(super) async fn load_for_date(
    tx: &mut AnyTransaction<'_>,
    employee_id: Uuid,
    date: &str,
) -> laravel::Result<Option<AttendanceRecord>> {
    db::query!(
        tx,
        "SELECT id, employee_id, office_id, attendance_date::text AS attendance_date, clock_in_at, clock_out_at,
                clock_in_lat, clock_in_lng, clock_out_lat, clock_out_lng, clock_in_selfie_key, clock_out_selfie_key,
                clock_in_method, clock_out_method, clock_in_ip, clock_out_ip, clock_in_device, clock_out_device,
                status, late_minutes, overtime_minutes, note, approval_status, approved_by
         FROM attendances WHERE employee_id = {employee_id} AND attendance_date = {date}::date LIMIT 1 FOR UPDATE"
    )
    .select_one_as::<AttendanceRecord>()
    .await
}

/// The same lookup outside any transaction, for checks that answer with more than an error message.
pub(super) async fn find_office(id: Uuid) -> laravel::Result<Option<OfficeLocation>> {
    db::query!(
        "SELECT id, name, latitude, longitude, radius_meters, work_start_time, work_end_time
         FROM office_locations WHERE id = {id} LIMIT 1"
    )
    .select_one_as::<OfficeLocation>()
    .await
}

#[derive(Clone, Debug, db::FromRow)]
pub(super) struct OfficeLocation {
    pub id: Uuid,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub radius_meters: i32,
    pub work_start_time: String,
    pub work_end_time: String,
}

impl OfficeLocation {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "latitude": self.latitude,
            "longitude": self.longitude,
            "radius_meters": self.radius_meters,
            "work_start_time": self.work_start_time,
            "work_end_time": self.work_end_time,
        })
    }
}

pub(super) async fn load_office(tx: &mut AnyTransaction<'_>, id: Uuid) -> laravel::Result<Option<OfficeLocation>> {
    db::query!(
        tx,
        "SELECT id, name, latitude, longitude, radius_meters, work_start_time, work_end_time
         FROM office_locations WHERE id = {id} LIMIT 1"
    )
    .select_one_as::<OfficeLocation>()
    .await
}
