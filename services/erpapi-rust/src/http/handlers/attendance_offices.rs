use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use serde_json::{Map, Value, json};

use super::attendance::{OfficeLocation, emit_event};
use super::rbac_employees_input::{body_of, invalid};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

/// `GET /api/attendance/offices`: every office location, alphabetically.
pub async fn index() -> laravel::Result<Json<Value>> {
    let offices = db::query!(
        "SELECT id, name, latitude, longitude, radius_meters, work_start_time, work_end_time
         FROM office_locations ORDER BY name ASC"
    )
    .select_as::<OfficeLocation>()
    .await?;

    Ok(Json(
        json!({ "offices": offices.iter().map(OfficeLocation::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /api/attendance/offices`: adds an office location. Owner and HR only.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    if !matches!(user.role.code.as_str(), "owner" | "hr") {
        return Ok(forbidden("Forbidden: only owner or hr can configure office locations."));
    }

    let input = match read_office(&request, true) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let name = input.name.expect("creating an office requires a name");
    let latitude = input.latitude.expect("creating an office requires a latitude");
    let longitude = input.longitude.expect("creating an office requires a longitude");
    let radius_meters = input.radius_meters.unwrap_or(150);
    let work_start_time = input.work_start_time.unwrap_or_else(|| "09:00".to_owned());
    let work_end_time = input.work_end_time.unwrap_or_else(|| "17:00".to_owned());

    let office = db::transaction(async |tx| {
        let office = db::query!(
            tx,
            "INSERT INTO office_locations (name, latitude, longitude, radius_meters, work_start_time, work_end_time)
             VALUES ({name}, {latitude}, {longitude}, {radius_meters}, {work_start_time}, {work_end_time})
             RETURNING id, name, latitude, longitude, radius_meters, work_start_time, work_end_time"
        )
        .insert_returning_as::<OfficeLocation>()
        .await?
        .expect("an inserted office location must be returned");

        let entity = office.id.to_string();
        let after_data = office.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'attendance', 'create_office_location', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok(office)
    })
    .await?;

    Ok((StatusCode::CREATED, Json(json!({ "office": office.to_json() }))).into_response())
}

/// `PATCH /api/attendance/offices/{id}`: changes the sent fields of an office location. Owner only.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya role Owner yang dapat mengubah lokasi kantor.",
        ));
    }
    let Some(office_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid office id UUID.")));
    };

    let input = match read_office(&request, false) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };
    if input.changes == 0 {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Tidak ada perubahan data kantor." })),
        )
            .into_response());
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let updated = db::transaction(async |tx| {
        let Some(before) = db::query!(tx, "SELECT * FROM office_locations WHERE id = {office_id} FOR UPDATE")
            .select_one_as::<OfficeLocation>().await? else { return Ok(None); };
        let name = input.name.as_ref().unwrap_or(&before.name);
        let latitude = input.latitude.unwrap_or(before.latitude);
        let longitude = input.longitude.unwrap_or(before.longitude);
        let radius_meters = input.radius_meters.unwrap_or(before.radius_meters);
        let work_start_time = input.work_start_time.as_ref().unwrap_or(&before.work_start_time);
        let work_end_time = input.work_end_time.as_ref().unwrap_or(&before.work_end_time);
        let row = db::query!(
            tx,
            "UPDATE office_locations SET name = {name}, latitude = {latitude}, longitude = {longitude},
                    radius_meters = {radius_meters}, work_start_time = {work_start_time}, work_end_time = {work_end_time}
             WHERE id = {office_id}
             RETURNING id, name, latitude, longitude, radius_meters, work_start_time, work_end_time"
        )
        .update_returning_as::<OfficeLocation>()
        .await?
        .expect("the office location just read must update");

        let entity = row.id.to_string();
        let before_data = before.to_json();
        let after_data = row.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'attendance', 'update_office_location', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let payload = json!({
            "office_id": row.id,
            "name": row.name,
            "latitude": row.latitude,
            "longitude": row.longitude,
            "radius_meters": row.radius_meters,
        });
        emit_event(tx, "office_updated", payload).await?;

        Ok(Some(row))
    })
    .await?;

    match updated {
        Some(row) => Ok(Json(json!({ "office": row.to_json() })).into_response()),
        None => Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Office location not found." })),
        )
            .into_response()),
    }
}

fn forbidden(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": message }))).into_response()
}

struct OfficeInput {
    name: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    radius_meters: Option<i32>,
    work_start_time: Option<String>,
    work_end_time: Option<String>,
    changes: usize,
}

/// Reads `createOfficeSchema` (all fields required, with defaults) or `updateOfficeSchema` (all optional).
fn read_office(request: &Request, creating: bool) -> Result<OfficeInput, Value> {
    let body = body_of(request);
    let Some(object) = body.as_object() else {
        return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
    };

    let mut field_errors = Map::new();
    let name = read_name(object, creating, &mut field_errors);
    let latitude = read_coordinate(object, "latitude", 90.0, creating, &mut field_errors);
    let longitude = read_coordinate(object, "longitude", 180.0, creating, &mut field_errors);
    let radius_meters = read_radius(object, &mut field_errors);
    let work_start_time = read_clock(object, "work_start_time", &mut field_errors);
    let work_end_time = read_clock(object, "work_end_time", &mut field_errors);

    if !field_errors.is_empty() {
        return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
    }

    let changes = [
        name.is_some(),
        latitude.is_some(),
        longitude.is_some(),
        radius_meters.is_some(),
        work_start_time.is_some(),
        work_end_time.is_some(),
    ]
    .iter()
    .filter(|present| **present)
    .count();

    Ok(OfficeInput {
        name,
        latitude,
        longitude,
        radius_meters,
        work_start_time,
        work_end_time,
        changes,
    })
}

fn read_name(object: &Map<String, Value>, creating: bool, field_errors: &mut Map<String, Value>) -> Option<String> {
    match object.get("name") {
        Some(Value::String(raw)) => {
            let name = raw.trim();
            let length = name.chars().count();
            if (2..=100).contains(&length) {
                Some(name.to_owned())
            } else {
                field_errors.insert("name".into(), json!(["Expected 2 to 100 characters"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert("name".into(), json!(["Expected string"]));
            None
        }
        None if creating => {
            field_errors.insert("name".into(), json!(["Required"]));
            None
        }
        None => None,
    }
}

fn read_coordinate(
    object: &Map<String, Value>,
    key: &str,
    bound: f64,
    creating: bool,
    field_errors: &mut Map<String, Value>,
) -> Option<f64> {
    let reject = |field_errors: &mut Map<String, Value>| {
        field_errors.insert(
            key.into(),
            json!([format!("Expected a number between -{bound} and {bound}")]),
        );
    };
    match object.get(key) {
        Some(raw) => match raw.as_f64().filter(|value| value.is_finite() && value.abs() <= bound) {
            Some(value) => Some(value),
            None => {
                reject(field_errors);
                None
            }
        },
        None if creating => {
            reject(field_errors);
            None
        }
        None => None,
    }
}

fn read_radius(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<i32> {
    match object.get("radius_meters") {
        Some(raw) => match raw
            .as_i64()
            .and_then(|value| i32::try_from(value).ok())
            .filter(|value| (20..=5000).contains(value))
        {
            Some(value) => Some(value),
            None => {
                field_errors.insert(
                    "radius_meters".into(),
                    json!(["Expected a whole number between 20 and 5000"]),
                );
                None
            }
        },
        None => None,
    }
}

fn read_clock(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<String> {
    let valid = |raw: &str| {
        raw.len() == 5
            && raw.as_bytes()[0].is_ascii_digit()
            && raw.as_bytes()[1].is_ascii_digit()
            && raw.as_bytes()[2] == b':'
            && raw.as_bytes()[3].is_ascii_digit()
            && raw.as_bytes()[4].is_ascii_digit()
    };
    match object.get(key) {
        Some(Value::String(raw)) if valid(raw) => Some(raw.clone()),
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected HH:MM"]));
            None
        }
        None => None,
    }
}
