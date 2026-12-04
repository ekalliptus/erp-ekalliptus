//! Face enrollment and verification for attendance, ported from `attendance.ts`.

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Map, Value, json};

use super::agent_storage::download_bytes;
use super::face;
use super::print_jobs::parse_required_string;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::parse_required_enum;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::Employee;

const FACE_MODELS: [&str; 2] = [face::WEB_MODEL, face::MOBILE_MODEL];

pub(super) enum FaceScan {
    Verified(i64),
    Rejected(StatusCode, Value),
}

/// `GET /api/attendance/face-status`: the caller's own enrollment, with a signed link to the reference photo.
pub async fn status(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Query(query): Query<FaceStatusQuery>,
) -> laravel::Result<Json<Value>> {
    let employee = load_employee(user.employee.id).await?;
    let reference_photo_url = face::reference_photo_url(&employee).await;
    let mut summary = face::enrollment_summary(&employee, reference_photo_url);

    // The raw mobile descriptor is only released to the mobile app that asks for it.
    let wants_mobile = user.platform.as_str() == "flutter" && query.include_mobile_descriptor.as_deref() == Some("1");
    let stored = face::parse_stored(employee.face_descriptors.as_ref());
    if wants_mobile && let Some(mobile) = &stored.mobile {
        summary["mobile_descriptor"] = json!(mobile);
        summary["mobile_descriptors"] = json!(face::model_templates(&stored, face::MOBILE_MODEL));
    }

    Ok(Json(summary))
}

/// `GET /api/attendance/face-reference-image`: the reference photo itself, for the app to compare a live capture against.
pub async fn reference_image(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Response> {
    let employee = load_employee(user.employee.id).await?;
    let Some(key) = face::reference_key(&employee) else {
        return Ok(not_found("Foto referensi wajah belum tersedia."));
    };

    let bytes = download_bytes(key).await?;
    let content_type = if key.to_ascii_lowercase().ends_with(".png") {
        "image/png"
    } else {
        "image/jpeg"
    };
    Ok(bytes
        .with_headers([
            ("content-type", content_type),
            ("cache-control", "private, max-age=300"),
        ])
        .into_response())
}

/// `POST /api/attendance/face-enroll`: stores the caller's face descriptor for one model, or replaces the whole enrollment.
pub async fn enroll(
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
    let face_model = parse_required_enum(object, "face_model", &FACE_MODELS, &mut field_errors);
    let face_descriptor = read_required_descriptor(object, "face_descriptor", &mut field_errors);
    let face_samples = read_samples(object, &mut field_errors);
    let enrollment_poses = read_poses(object, &mut field_errors);
    let selfie_object_key = parse_required_string(object, "selfie_object_key", 3, 255, &mut field_errors);
    let derived_from_reference = read_flag(object, "derived_from_reference", &mut field_errors);
    let replace = read_flag(object, "replace", &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (face_model, face_descriptor, selfie_object_key) = (
        face_model.expect("validated"),
        face_descriptor.expect("validated"),
        selfie_object_key.expect("validated"),
    );

    // The reference photo must be the caller's own upload: this key is what later gets signed and served.
    let actor = user.employee.id;
    if !face::owns_selfie_key(actor, &selfie_object_key) {
        return Ok(forbidden(face::SELFIE_NOT_OWNED));
    }

    // The shared schema admits 128 to 192 numbers, but a model accepts exactly one of those lengths.
    let Some(prepared) = face::prepare_vector(&face_model, &json!(face_descriptor)) else {
        return Ok(bad_request("Panjang atau format descriptor wajah tidak valid."));
    };
    let valid_samples: Vec<Vec<f64>> = face_samples
        .iter()
        .filter_map(|sample| face::prepare_vector(&face_model, &json!(sample)))
        .collect();

    let employee = load_employee(actor).await?;
    let stored = face::parse_stored(employee.face_descriptors.as_ref());
    let enrolled = face::enrolled_models(&stored);
    let replace = replace == Some(true);

    if !replace {
        if has_model(&stored, &face_model) {
            return Ok(conflict(
                "Wajah Anda sudah terdaftar. Perbarui data wajah melalui halaman Profil atau hubungi Owner/HR.",
            ));
        }
        let reference_missing = employee.face_reference_selfie_key.as_deref().unwrap_or("").is_empty();
        if !enrolled.is_empty() && (derived_from_reference != Some(true) || reference_missing) {
            return Ok(conflict(
                "Wajah Anda sudah terdaftar pada perangkat lain. Sinkronkan dari foto referensi atau perbarui melalui halaman Profil.",
            ));
        }
    }

    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();
    let bridging = !replace && !enrolled.is_empty();
    let poses = enrollment_poses
        .clone()
        .filter(|poses| !poses.is_empty())
        .or_else(|| stored.poses.clone())
        .unwrap_or_default();
    let sample_count = if !valid_samples.is_empty() {
        valid_samples.len()
    } else if bridging {
        face::stored_sample_count(&stored)
    } else {
        1
    };
    let updated_at = format!("{now:.3}");

    let next = if replace {
        // Replacing drops every other model, samples included.
        let mut next = Map::new();
        next.insert(face_model.clone(), json!(prepared));
        if !valid_samples.is_empty() {
            next.insert(format!("{face_model}_samples"), json!(valid_samples));
        }
        next.insert(
            "meta".into(),
            json!({
                "poses": enrollment_poses.clone().unwrap_or_default(),
                "sample_count": valid_samples.len().max(1),
                "updated_at": updated_at,
                "platform": platform,
            }),
        );
        Value::Object(next)
    } else {
        let mut meta = Map::new();
        if let Some(previous) = &stored.poses {
            meta.insert("poses".into(), json!(previous));
        }
        if let Some(count) = stored.sample_count {
            meta.insert("sample_count".into(), json!(count));
        }
        if let Some(previous) = &stored.updated_at {
            meta.insert("updated_at".into(), json!(previous));
        }
        if !poses.is_empty() {
            meta.insert("poses".into(), json!(poses));
        }
        meta.insert("sample_count".into(), json!(sample_count));
        meta.insert("updated_at".into(), json!(updated_at));
        meta.insert(
            "platform".into(),
            json!(stored.platform.clone().unwrap_or_else(|| platform.to_owned())),
        );
        let mut next = face::with_model(&stored, &face_model, &prepared, &valid_samples);
        next["meta"] = Value::Object(meta);
        next
    };

    let enrolled_at = if replace {
        Some(now)
    } else {
        employee.face_enrolled_at.or(Some(now))
    };
    // Bridging keeps the photo the new model was derived from, unless that photo is not one this account owns.
    let keeps_reference = bridging && face::reference_key(&employee).is_some();
    let reference_key = if keeps_reference {
        Some(employee.face_reference_selfie_key.clone().unwrap_or_default())
    } else {
        Some(selfie_object_key.clone())
    };
    let action = if replace {
        "update_own_face"
    } else if bridging {
        "bridge_face_descriptor"
    } else {
        "enroll_face"
    };

    let platform = user.platform.as_str();
    let final_stored = face::parse_stored(Some(&next));
    let after_data = json!({
        "face_model": face_model,
        "reference_selfie_key": reference_key,
        "models": face::enrolled_models(&final_stored),
        "sample_count": face::stored_sample_count(&final_stored),
        "poses": final_stored.poses.clone().unwrap_or_default(),
    });

    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE employees SET face_descriptors = {next}, face_reference_selfie_key = {reference_key},
                    face_enrolled_at = {enrolled_at}
             WHERE id = {actor}"
        )
        .update()
        .await?;

        let entity = actor.to_string();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'attendance', {action}, {entity}, {after_data})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    let final_sample_count = face::stored_sample_count(&final_stored);
    let status = if replace { StatusCode::OK } else { StatusCode::CREATED };
    Ok((
        status,
        Json(json!({
            "enrolled": true,
            "enrolled_at": enrolled_at.map(|at| format!("{at:.3}")),
            "models": face::enrolled_models(&final_stored),
            "sample_count": final_sample_count,
            "poses": final_stored.poses.clone().unwrap_or_default(),
            "is_multi_pose": final_sample_count >= 3,
        })),
    )
        .into_response())
}

/// `DELETE /api/attendance/face-enroll`: clears the caller's own enrollment. Any signed-in employee may do this.
pub async fn unenroll(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Json<Value>> {
    let actor = user.employee.id;
    let platform = user.platform.as_str();

    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE employees SET face_descriptors = NULL, face_reference_selfie_key = NULL, face_enrolled_at = NULL
             WHERE id = {actor}"
        )
        .update()
        .await?;

        let entity = actor.to_string();
        let after_data = json!({ "enrolled": false });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'attendance', 'delete_own_face', {entity}, {after_data})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Json(json!({ "ok": true, "enrolled": false })))
}

/// `POST /api/attendance/face-verify`: compares one scan against the caller's enrollment without writing anything.
pub async fn verify(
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
    let face_model = parse_required_enum(object, "face_model", &FACE_MODELS, &mut field_errors);
    let face_descriptor = read_required_descriptor(object, "face_descriptor", &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (face_model, face_descriptor) = (face_model.expect("validated"), face_descriptor.expect("validated"));

    let Some(probe) = face::prepare_vector(&face_model, &json!(face_descriptor)) else {
        return Ok(bad_request("Data descriptor wajah tidak valid."));
    };

    let employee = load_employee(user.employee.id).await?;
    let stored = face::parse_stored(employee.face_descriptors.as_ref());
    let enrolled = face::enrolled_models(&stored);
    let templates = face::model_templates(&stored, &face_model);

    let comparison = face::compare(&face_model, &templates, &probe);
    let model_enrolled = !templates.is_empty();
    Ok(Json(json!({
        "enrolled": model_enrolled || !enrolled.is_empty(),
        "model_enrolled": model_enrolled,
        "matched": comparison.matched,
        "similarity_percent": comparison.similarity_percent,
        "distance": comparison.distance,
        "threshold": comparison.threshold,
    }))
    .into_response())
}

/// The guard clock-in and clock-out share: a live scan must match the employee's stored enrollment.
pub(super) async fn verify_face_scan(
    employee: &Employee,
    platform: &str,
    action: &str,
    selfie_object_key: Option<&str>,
    face_model: Option<&str>,
    face_descriptor: Option<&[f64]>,
) -> laravel::Result<FaceScan> {
    let incomplete = selfie_object_key.is_none_or(str::is_empty) || face_model.is_none() || face_descriptor.is_none();
    if incomplete {
        return Ok(FaceScan::Rejected(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Verifikasi scan wajah kamera langsung wajib dilakukan untuk absensi." }),
        ));
    }
    let face_model = face_model.expect("checked above");

    let Some(probe) = face::prepare_vector(face_model, &json!(face_descriptor)) else {
        return Ok(FaceScan::Rejected(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Data descriptor wajah tidak valid." }),
        ));
    };

    let stored = face::parse_stored(employee.face_descriptors.as_ref());
    let templates = face::model_templates(&stored, face_model);
    if templates.is_empty() {
        return Ok(FaceScan::Rejected(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Wajah Anda belum terdaftar. Daftarkan wajah terlebih dahulu sebelum absensi." }),
        ));
    }

    let comparison = face::compare(face_model, &templates, &probe);
    if comparison.matched {
        return Ok(FaceScan::Verified(comparison.similarity_percent));
    }

    // The refused attempt is kept, outside any transaction, so it survives the rejected punch.
    let actor = employee.id;
    let entity = actor.to_string();
    let after_data = json!({
        "face_model": face_model,
        "similarity_percent": comparison.similarity_percent,
        "distance": comparison.distance,
        "selfie_object_key": selfie_object_key,
    });
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
         VALUES ({actor}, {platform}, 'attendance', {action}, {entity}, {after_data})"
    )
    .insert()
    .await?;

    Ok(FaceScan::Rejected(
        StatusCode::FORBIDDEN,
        json!({
            "error": format!(
                "Wajah tidak cocok dengan data karyawan terdaftar (kemiripan {}%). Absensi ditolak.",
                comparison.similarity_percent
            ),
            "similarity_percent": comparison.similarity_percent,
            "face_mismatch": true,
        }),
    ))
}

#[laravel::query]
pub struct FaceStatusQuery {
    pub include_mobile_descriptor: Option<String>,
}

async fn load_employee(id: Uuid) -> laravel::Result<Employee> {
    db::query!("SELECT * FROM employees WHERE id = {id} LIMIT 1")
        .select_one_as::<Employee>()
        .await?
        .ok_or_else(|| laravel::Error::msg("Karyawan tidak ditemukan."))
}

fn has_model(stored: &face::Stored, model: &str) -> bool {
    match model {
        face::WEB_MODEL => stored.web.is_some(),
        _ => stored.mobile.is_some(),
    }
}

fn read_required_descriptor(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<Vec<f64>> {
    let invalid = |field_errors: &mut Map<String, Value>| {
        field_errors.insert(key.into(), json!(["Expected 128 to 192 numbers"]));
    };
    match object.get(key) {
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
        Some(Value::Array(items)) if (128..=192).contains(&items.len()) => {
            match items.iter().map(Value::as_f64).collect::<Option<Vec<_>>>() {
                Some(vector) => Some(vector),
                None => {
                    invalid(field_errors);
                    None
                }
            }
        }
        Some(_) => {
            invalid(field_errors);
            None
        }
    }
}

/// `face_samples`: 1 to 6 descriptors of 128 to 192 numbers each.
fn read_samples(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Vec<Vec<f64>> {
    let Some(Value::Array(samples)) = object.get("face_samples") else {
        return Vec::new();
    };
    if !(1..=6).contains(&samples.len()) {
        field_errors.insert("face_samples".into(), json!(["Expected 1 to 6 samples"]));
        return Vec::new();
    }
    let mut out = Vec::with_capacity(samples.len());
    for sample in samples {
        match sample.as_array().filter(|items| (128..=192).contains(&items.len())) {
            Some(items) => match items.iter().map(Value::as_f64).collect::<Option<Vec<_>>>() {
                Some(vector) => out.push(vector),
                None => {
                    field_errors.insert("face_samples".into(), json!(["Expected 128 to 192 numbers"]));
                    return Vec::new();
                }
            },
            None => {
                field_errors.insert("face_samples".into(), json!(["Expected 128 to 192 numbers"]));
                return Vec::new();
            }
        }
    }
    out
}

/// `enrollment_poses`: 1 to 6 named poses, each trimmed to 1 to 32 characters.
fn read_poses(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<Vec<String>> {
    let raw = object.get("enrollment_poses")?;
    let Value::Array(poses) = raw else {
        field_errors.insert("enrollment_poses".into(), json!(["Expected an array"]));
        return None;
    };
    if !(1..=6).contains(&poses.len()) {
        field_errors.insert("enrollment_poses".into(), json!(["Expected 1 to 6 poses"]));
        return None;
    }
    let mut out = Vec::with_capacity(poses.len());
    for pose in poses {
        match pose
            .as_str()
            .map(str::trim)
            .filter(|pose| (1..=32).contains(&pose.chars().count()))
        {
            Some(pose) => out.push(pose.to_owned()),
            None => {
                field_errors.insert("enrollment_poses".into(), json!(["Expected 1 to 32 characters"]));
                return None;
            }
        }
    }
    Some(out)
}

/// An optional boolean flag; an explicit null is a validation error, as `z.boolean().optional()` rejects it.
fn read_flag(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<bool> {
    match object.get(key) {
        None => None,
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected boolean"]));
            None
        }
    }
}

fn not_found(message: &str) -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": message }))).into_response()
}

fn bad_request(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": message }))).into_response()
}

fn forbidden(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": message }))).into_response()
}

fn conflict(message: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": message }))).into_response()
}
