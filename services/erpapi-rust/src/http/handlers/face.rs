//! The face-descriptor format the web and mobile apps share, ported from `functions/erpapi/src/services/face.ts`.

use laravel::str::Uuid;
use serde_json::{Value, json};

use super::agent_storage::sign_download_optional;
use crate::models::Employee;

const REFERENCE_URL_TTL_SECONDS: i64 = 3600;
/// What both the enrollment and the punch routes answer when a selfie key is not the caller's own.
pub(crate) const SELFIE_NOT_OWNED: &str = "Forbidden: object_key selfie bukan milik akun Anda.";

pub(super) const WEB_MODEL: &str = "web_faceapi_128d";
pub(super) const MOBILE_MODEL: &str = "mobile_facenet_192d";

const WEB_DISTANCE_THRESHOLD: f64 = 0.52;
const MOBILE_COSINE_THRESHOLD: f64 = 0.56;

/// A stored enrollment, with every vector already checked and the mobile ones already normalised.
pub(super) struct Stored {
    pub web: Option<Vec<f64>>,
    pub web_samples: Option<Vec<Vec<f64>>>,
    pub mobile: Option<Vec<f64>>,
    pub mobile_samples: Option<Vec<Vec<f64>>>,
    pub poses: Option<Vec<String>>,
    pub sample_count: Option<usize>,
    pub updated_at: Option<String>,
    pub platform: Option<String>,
}

pub(super) struct Comparison {
    pub matched: bool,
    pub similarity_percent: i64,
    pub distance: Value,
    pub threshold: f64,
}

pub(super) fn expected_length(model: &str) -> usize {
    if model == WEB_MODEL { 128 } else { 192 }
}

pub(super) fn default_threshold(model: &str) -> f64 {
    if model == WEB_MODEL {
        WEB_DISTANCE_THRESHOLD
    } else {
        MOBILE_COSINE_THRESHOLD
    }
}

/// Checks one descriptor: the model's exact length, every value finite, and a norm that isn't zero.
/// The mobile model is stored L2-normalised, so its cosine comparisons need no further work.
pub(super) fn prepare_vector(model: &str, raw: &Value) -> Option<Vec<f64>> {
    let array = raw.as_array()?;
    let expected = expected_length(model);
    if array.len() != expected {
        return None;
    }

    let mut vector = Vec::with_capacity(expected);
    let mut norm_squared = 0.0_f64;
    for entry in array {
        let value = entry.as_f64()?;
        if !value.is_finite() {
            return None;
        }
        norm_squared += value * value;
        vector.push(value);
    }

    let norm = norm_squared.sqrt();
    if norm <= 1e-6 {
        return None;
    }
    if model == MOBILE_MODEL {
        for value in &mut vector {
            *value /= norm;
        }
    }
    Some(vector)
}

pub(super) fn parse_stored(raw: Option<&Value>) -> Stored {
    let object = raw.and_then(Value::as_object);
    let field = |key: &str| object.and_then(|object| object.get(key));
    let meta = field("meta").and_then(Value::as_object);

    Stored {
        web: field(WEB_MODEL).and_then(|raw| prepare_vector(WEB_MODEL, raw)),
        web_samples: parse_samples(WEB_MODEL, field("web_faceapi_128d_samples")),
        mobile: field(MOBILE_MODEL).and_then(|raw| prepare_vector(MOBILE_MODEL, raw)),
        mobile_samples: parse_samples(MOBILE_MODEL, field("mobile_facenet_192d_samples")),
        poses: meta
            .and_then(|meta| meta.get("poses"))
            .and_then(Value::as_array)
            .map(|poses| {
                poses
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|pose| !pose.trim().is_empty())
                    .map(str::to_owned)
                    .collect()
            }),
        sample_count: meta
            .and_then(|meta| meta.get("sample_count"))
            .and_then(Value::as_f64)
            .filter(|count| count.is_finite() && *count > 0.0)
            .map(|count| count.floor() as usize),
        updated_at: meta
            .and_then(|meta| meta.get("updated_at"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        platform: meta
            .and_then(|meta| meta.get("platform"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

fn parse_samples(model: &str, raw: Option<&Value>) -> Option<Vec<Vec<f64>>> {
    let array = raw?.as_array()?;
    let valid: Vec<Vec<f64>> = array.iter().filter_map(|entry| prepare_vector(model, entry)).collect();
    (!valid.is_empty()).then_some(valid)
}

pub(super) fn enrolled_models(stored: &Stored) -> Vec<&'static str> {
    let mut models = Vec::with_capacity(2);
    if stored.web.is_some() {
        models.push(WEB_MODEL);
    }
    if stored.mobile.is_some() {
        models.push(MOBILE_MODEL);
    }
    models
}

pub(super) fn model_templates(stored: &Stored, model: &str) -> Vec<Vec<f64>> {
    let (centroid, samples) = if model == WEB_MODEL {
        (&stored.web, &stored.web_samples)
    } else {
        (&stored.mobile, &stored.mobile_samples)
    };

    let mut templates = Vec::new();
    if let Some(centroid) = centroid {
        templates.push(centroid.clone());
    }
    if let Some(samples) = samples {
        templates.extend(samples.iter().cloned());
    }
    templates
}

pub(super) fn stored_sample_count(stored: &Stored) -> usize {
    stored
        .sample_count
        .unwrap_or(0)
        .max(stored.web_samples.as_ref().map_or(0, Vec::len))
        .max(stored.mobile_samples.as_ref().map_or(0, Vec::len))
        .max(usize::from(stored.web.is_some() || stored.mobile.is_some()))
}

pub(super) fn compare(model: &str, templates: &[Vec<f64>], probe: &[f64]) -> Comparison {
    if templates.is_empty() {
        return Comparison {
            matched: false,
            similarity_percent: 0,
            distance: json!(99),
            threshold: default_threshold(model),
        };
    }

    if model == WEB_MODEL {
        let best = templates
            .iter()
            .map(|template| euclidean(template, probe))
            .fold(f64::INFINITY, f64::min);
        return Comparison {
            matched: best <= WEB_DISTANCE_THRESHOLD,
            similarity_percent: percent((1.0 - best * 0.6) * 100.0),
            distance: rounded(best),
            threshold: WEB_DISTANCE_THRESHOLD,
        };
    }

    let normalized_probe = normalize(probe);
    let mut best_cosine = f64::NEG_INFINITY;
    let mut best_distance = 99.0_f64;
    for template in templates {
        let normalized_template = normalize(template);
        let cosine: f64 = normalized_template
            .iter()
            .zip(&normalized_probe)
            .map(|(a, b)| a * b)
            .sum();
        if cosine > best_cosine {
            best_cosine = cosine;
            best_distance = euclidean(&normalized_template, &normalized_probe);
        }
    }

    Comparison {
        matched: best_cosine >= MOBILE_COSINE_THRESHOLD,
        similarity_percent: percent(best_cosine.max(0.0) * 100.0),
        distance: rounded(best_distance),
        threshold: MOBILE_COSINE_THRESHOLD,
    }
}

fn euclidean(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(left, right)| (left - right) * (left - right))
        .sum::<f64>()
        .sqrt()
}

fn normalize(vector: &[f64]) -> Vec<f64> {
    let norm = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
    if norm <= 1e-6 {
        return vector.to_vec();
    }
    vector.iter().map(|value| value / norm).collect()
}

fn percent(value: f64) -> i64 {
    value.round().clamp(0.0, 100.0) as i64
}

/// `Number(distance.toFixed(4))` as JSON writes it: a whole number has no fractional part.
fn rounded(value: f64) -> Value {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    if rounded.fract() == 0.0 {
        json!(rounded as i64)
    } else {
        json!(rounded)
    }
}

/// The enrollment summary both `GET /api/me/profile-summary` and `GET /api/attendance/face-status` answer with.
pub(crate) fn enrollment_summary(employee: &Employee, reference_photo_url: Option<String>) -> Value {
    let stored = parse_stored(employee.face_descriptors.as_ref());
    let models = enrolled_models(&stored);
    let sample_count = stored_sample_count(&stored);
    let enrolled = !models.is_empty() || employee.face_enrolled_at.is_some();

    json!({
        "enrolled": enrolled,
        "enrolled_at": employee.face_enrolled_at.map(|at| format!("{at:.3}")),
        "models": models,
        "has_reference_photo": reference_key(employee).is_some(),
        "reference_photo_url": reference_photo_url,
        "sample_count": sample_count,
        "poses": stored.poses.clone().unwrap_or_default(),
        "is_multi_pose": sample_count >= 3,
    })
}

/// The stored JSON with one model's descriptor, and optionally its samples, replaced.
pub(super) fn with_model(stored: &Stored, model: &str, vector: &[f64], samples: &[Vec<f64>]) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(web) = &stored.web {
        out.insert(WEB_MODEL.into(), json!(web));
    }
    if let Some(web_samples) = &stored.web_samples {
        out.insert(format!("{WEB_MODEL}_samples"), json!(web_samples));
    }
    if let Some(mobile) = &stored.mobile {
        out.insert(MOBILE_MODEL.into(), json!(mobile));
    }
    if let Some(mobile_samples) = &stored.mobile_samples {
        out.insert(format!("{MOBILE_MODEL}_samples"), json!(mobile_samples));
    }

    out.insert(model.into(), json!(vector));
    if !samples.is_empty() {
        out.insert(format!("{model}_samples"), json!(samples));
    }
    Value::Object(out)
}

/// A presigned link to the employee's reference photo, or `None` when there is nothing to sign.
/// The employee's reference photo key, when it is one this account was actually issued.
pub(crate) fn reference_key(employee: &Employee) -> Option<&str> {
    employee
        .face_reference_selfie_key
        .as_deref()
        .filter(|key| owns_selfie_key(employee.id, key))
}

/// Whether a selfie key is one the upload route issued to this employee: `selfie/<employee_id>/<name>`,
/// built only from the characters its sanitizer keeps, so it can neither leave that folder nor name
/// another object in the bucket.
pub(crate) fn owns_selfie_key(employee_id: Uuid, key: &str) -> bool {
    let Some(name) = key.strip_prefix(&format!("selfie/{employee_id}/")) else {
        return false;
    };
    !name.is_empty()
        && name.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
}

pub(crate) async fn reference_photo_url(employee: &Employee) -> Option<String> {
    sign_download_optional(reference_key(employee), REFERENCE_URL_TTL_SECONDS).await
}
