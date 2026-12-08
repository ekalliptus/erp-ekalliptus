use std::cmp::Ordering;

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use super::agent_storage::sign_download_with_filename;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::{parse_required_enum, unique_constraint_name};
use crate::actions::notifications::{AppReleaseNotice, dispatch_pending, notify_app_release_in_tx};
use crate::actions::web_fetch::{ParsedUrl, resolve_public_origin};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

const DEFAULT_UPDATE_URL: &str = "https://my.ekalliptus.com";
const APP_PLATFORMS: [&str; 2] = ["android", "web"];
const DOWNLOAD_SIGN_TTL_SECONDS: i64 = 900;

#[laravel::query]
pub struct AppPlatformQuery {
    pub platform: Option<String>,
    pub current_version: Option<String>,
    pub current_build: Option<String>,
}

#[laravel::query]
pub struct AndroidDownloadQuery {
    pub build: Option<String>,
    pub format: Option<String>,
}

/// `GET /api/app/version`: returns latest release, pending updates, and changelog list for the requested platform.
pub async fn version(Query(query): Query<AppPlatformQuery>, request: Request) -> laravel::Result<Json<Value>> {
    let platform = parse_platform(query.platform.as_deref());
    let current_version = query
        .current_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("0.0.0")
        .to_owned();
    let current_build = parse_build(query.current_build.as_deref());

    let releases = db::query!(
        "SELECT id, platform, version, build_number, title, changelog, download_url,
                file_object_key, file_size_bytes, file_sha256, is_mandatory, is_published, published_at, created_by, created_at
         FROM app_releases
         WHERE platform = {platform} AND is_published = true
         ORDER BY build_number DESC
         LIMIT 25"
    )
    .select_as::<AppReleaseRow>()
    .await?;

    let latest = releases.first();
    let has_update =
        latest.is_some_and(|row| is_newer_release(&current_version, current_build, &row.version, row.build_number));
    let pending_releases: Vec<Value> = releases
        .iter()
        .filter(|row| is_newer_release(&current_version, current_build, &row.version, row.build_number))
        .map(|row| format_release_payload(&request, row))
        .collect();
    let all_releases: Vec<Value> = releases
        .iter()
        .map(|row| format_release_payload(&request, row))
        .collect();

    Ok(Json(json!({
        "platform": platform,
        "current_version": current_version,
        "current_build": current_build,
        "has_update": has_update,
        "latest": latest.map(|row| format_release_payload(&request, row)),
        "pending_releases": pending_releases,
        "releases": all_releases,
    })))
}

/// `GET /api/app/changelog`: returns the latest 30 published releases for the requested platform.
pub async fn changelog(Query(query): Query<AppPlatformQuery>, request: Request) -> laravel::Result<Json<Value>> {
    let platform = parse_platform(query.platform.as_deref());

    let releases = db::query!(
        "SELECT id, platform, version, build_number, title, changelog, download_url,
                file_object_key, file_size_bytes, file_sha256, is_mandatory, is_published, published_at, created_by, created_at
         FROM app_releases
         WHERE platform = {platform} AND is_published = true
         ORDER BY build_number DESC
         LIMIT 30"
    )
    .select_as::<AppReleaseRow>()
    .await?;

    let items: Vec<Value> = releases
        .iter()
        .map(|row| format_release_payload(&request, row))
        .collect();

    Ok(Json(json!({
        "platform": platform,
        "releases": items,
    })))
}

/// `GET /api/app/download/android`: signs the APK object or falls back to a safe external URL (redirect or JSON).
pub async fn download_android(Query(query): Query<AndroidDownloadQuery>) -> laravel::Result<Response> {
    let requested_build = parse_build(query.build.as_deref());
    let build_filter = (requested_build > 0).then_some(requested_build);

    let Some(release) = db::query!(
        "SELECT id, platform, version, build_number, title, changelog, download_url,
                file_object_key, file_size_bytes, file_sha256, is_mandatory, is_published, published_at, created_by, created_at
         FROM app_releases
         WHERE platform = 'android'
           AND is_published = true
           AND ({build_filter}::int IS NULL OR build_number = {build_filter}::int)
         ORDER BY build_number DESC
         LIMIT 1"
    )
    .select_one_as::<AppReleaseRow>()
    .await?
    else {
        return Ok(not_found("Rilis Android tidak ditemukan."));
    };

    let format_json = query.format.as_deref() == Some("json");
    let filename = format!("MyEkalliptus-v{}.apk", release.version);
    let size_text = release.file_size_bytes.map(|n| n.to_string());

    if let Some(key) = release
        .file_object_key
        .as_deref()
        .filter(|k| !k.is_empty() && super::storage::is_safe_object_key(k) && k.starts_with("releases/"))
    {
        let signed_url = sign_download_with_filename(key, DOWNLOAD_SIGN_TTL_SECONDS, Some(&filename)).await?;
        if format_json {
            return Ok(Json(json!({
                "download_url": signed_url,
                "filename": filename,
                "version": release.version,
                "build_number": release.build_number,
                "file_size_bytes": size_text,
                "file_sha256": release.file_sha256,
            }))
            .into_response());
        }
        return Ok(redirect_found(&signed_url));
    }

    if let Some(ext_url) = release.download_url.as_deref().map(str::trim) {
        let is_http = ext_url.starts_with("https://") || ext_url.starts_with("http://");
        let points_to_self = ext_url.contains("/api/app/download/android");
        if is_http && !points_to_self {
            if format_json {
                return Ok(Json(json!({
                    "download_url": ext_url,
                    "filename": filename,
                    "version": release.version,
                    "build_number": release.build_number,
                    "file_size_bytes": size_text,
                    "file_sha256": release.file_sha256,
                }))
                .into_response());
            }
            return Ok(redirect_found(ext_url));
        }
    }

    Ok(not_found("File APK belum tersedia untuk rilis ini."))
}

/// `POST /api/app/releases`: Owner-only release publication with audit log, notifications, and FCM push dispatch.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya Owner yang dapat mempublikasikan rilis aplikasi.",
        ));
    }

    let input = match CreateAppReleaseInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let download_url = input.download_url.unwrap_or_else(|| DEFAULT_UPDATE_URL.to_owned());
    let changelog_json = Value::Array(input.changelog.into_iter().map(Value::String).collect());
    let actor_id = user.employee.id;
    let actor_platform = user.platform.as_str();
    let key_ref = input.file_object_key.as_deref();
    let sha256_ref = input.file_sha256.as_deref();

    let outcome = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "INSERT INTO app_releases (
                platform, version, build_number, title, changelog,
                download_url, file_object_key, file_size_bytes, file_sha256, is_mandatory, is_published, created_by
             ) VALUES (
                {input.platform}, {input.version}, {input.build_number}, {input.title}, {changelog_json},
                {download_url}, {key_ref}, {input.file_size_bytes}, {sha256_ref}, {input.is_mandatory}, true, {actor_id}
             )
             RETURNING id, platform, version, build_number, title, changelog, download_url,
                       file_object_key, file_size_bytes, file_sha256, is_mandatory, is_published, published_at, created_by, created_at"
        )
        .insert_returning_as::<AppReleaseRow>()
        .await?
        .expect("inserted app_releases row must be returned");

        let entity_id = row.id.to_string();
        let after_data = row.to_db_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor_id}, {actor_platform}, 'rbac', 'publish_app_release', {entity_id}, {after_data})"
        )
        .insert()
        .await?;

        let notice = row.to_notice();
        let recipients = notify_app_release_in_tx(tx, &notice, Some(actor_id)).await?;

        Ok((row, recipients))
    })
    .await;

    let (created, recipients) = match outcome {
        Ok(pair) => pair,
        Err(error) if unique_constraint_name(&error).is_some() => {
            return Ok((
                StatusCode::CONFLICT,
                Json(json!({ "error": "Nomor build untuk platform tersebut sudah terdaftar." })),
            )
                .into_response());
        }
        Err(error) => return Err(error),
    };

    let push = dispatch_pending().await;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "release": format_release_payload(&request, &created),
            "notification": {
                "recipients": recipients,
                "push": push.to_json(),
            },
        })),
    )
        .into_response())
}

/// `POST /api/app/releases/{id}/notify`: Owner-only re-broadcast of in-app & FCM update notifications.
pub async fn notify(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id_raw): Params<String>,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya Owner yang dapat mengirim notifikasi pembaruan.",
        ));
    }

    let Some(release_id) = parse_uuid(&id_raw) else {
        return Ok(invalid(json!("Invalid release id UUID.")));
    };

    let Some(target) = db::query!(
        "SELECT id, platform, version, build_number, title, changelog, download_url,
                file_object_key, file_size_bytes, file_sha256, is_mandatory, is_published, published_at, created_by, created_at
         FROM app_releases
         WHERE id = {release_id}
         LIMIT 1"
    )
    .select_one_as::<AppReleaseRow>()
    .await?
    else {
        return Ok(not_found("Rilis aplikasi tidak ditemukan."));
    };

    if !target.is_published {
        return Ok(invalid(json!("Rilis belum dipublikasikan.")));
    }

    let actor_id = user.employee.id;
    let actor_platform = user.platform.as_str();
    let entity_id = target.id.to_string();

    let recipients = db::transaction(async |tx| {
        let notice = target.to_notice();
        let count = notify_app_release_in_tx(tx, &notice, Some(actor_id)).await?;
        let after_data = json!({
            "platform": target.platform,
            "version": target.version,
            "build_number": target.build_number,
            "recipients": count,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor_id}, {actor_platform}, 'rbac', 'notify_app_release', {entity_id}, {after_data})"
        )
        .insert()
        .await?;
        Ok(count)
    })
    .await?;

    let push = dispatch_pending().await;
    Ok(Json(json!({
        "ok": true,
        "release_id": target.id,
        "recipients": recipients,
        "push": push.to_json(),
    }))
    .into_response())
}

/// `DELETE /api/app/releases/{id}`: Owner-only release deletion while preserving at least 1 active release per platform.
pub async fn destroy(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id_raw): Params<String>,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden("Forbidden: hanya Owner yang dapat menghapus rilis aplikasi."));
    }

    let Some(release_id) = parse_uuid(&id_raw) else {
        return Ok(invalid(json!("Invalid release id UUID.")));
    };

    let Some(target) = db::query!(
        "SELECT id, platform, version, build_number, title, changelog, download_url,
                file_object_key, file_size_bytes, file_sha256, is_mandatory, is_published, published_at, created_by, created_at
         FROM app_releases
         WHERE id = {release_id}
         LIMIT 1"
    )
    .select_one_as::<AppReleaseRow>()
    .await?
    else {
        return Ok(not_found("Rilis aplikasi tidak ditemukan."));
    };

    if target.is_published {
        let target_platform = target.platform.as_str();
        let published_count = db::query!(
            "SELECT count(*)::int
             FROM app_releases
             WHERE platform = {target_platform} AND is_published = true"
        )
        .scalar::<i32>()
        .await?
        .unwrap_or(0);
        if published_count <= 1 {
            return Ok(invalid(json!(
                "Minimal harus ada satu rilis aktif pada platform tersebut."
            )));
        }
    }

    let actor_id = user.employee.id;
    let actor_platform = user.platform.as_str();
    let entity_id = target.id.to_string();
    let before_data = target.to_db_json();

    db::transaction(async |tx| {
        db::query!(tx, "DELETE FROM app_releases WHERE id = {release_id}")
            .delete()
            .await?;
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor_id}, {actor_platform}, 'rbac', 'delete_app_release', {entity_id}, {before_data}, null)"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Json(json!({
        "ok": true,
        "id": target.id,
    }))
    .into_response())
}

#[derive(Clone, Debug, db::FromRow)]
struct AppReleaseRow {
    id: Uuid,
    platform: String,
    version: String,
    build_number: i32,
    title: String,
    #[db(json)]
    changelog: Value,
    download_url: Option<String>,
    file_object_key: Option<String>,
    file_size_bytes: Option<i64>,
    file_sha256: Option<String>,
    is_mandatory: bool,
    is_published: bool,
    published_at: Timestamp,
    created_by: Option<Uuid>,
    created_at: Timestamp,
}

impl AppReleaseRow {
    fn to_db_json(&self) -> Value {
        json!({
            "id": self.id,
            "platform": self.platform,
            "version": self.version,
            "build_number": self.build_number,
            "title": self.title,
            "changelog": self.changelog,
            "download_url": self.download_url,
            "file_object_key": self.file_object_key,
            "file_size_bytes": self.file_size_bytes.map(|n| n.to_string()),
            "file_sha256": self.file_sha256,
            "is_mandatory": self.is_mandatory,
            "is_published": self.is_published,
            "published_at": format!("{:.3}", self.published_at),
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
        })
    }

    fn to_notice(&self) -> AppReleaseNotice<'_> {
        AppReleaseNotice {
            id: self.id,
            platform: &self.platform,
            version: &self.version,
            build_number: self.build_number,
            title: &self.title,
            is_mandatory: self.is_mandatory,
        }
    }
}

fn resolve_public_download_url(request: &Request, release: &AppReleaseRow) -> Option<String> {
    if release.platform == "android" && release.file_object_key.as_deref().is_some_and(|k| !k.is_empty()) {
        let origin = resolve_public_origin(request);
        if origin.is_empty() {
            return Some(format!("/api/app/download/android?build={}", release.build_number));
        }
        return Some(format!(
            "{origin}/api/app/download/android?build={}",
            release.build_number
        ));
    }
    release.download_url.clone()
}

fn format_release_payload(request: &Request, release: &AppReleaseRow) -> Value {
    let mut map = match release.to_db_json() {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    map.insert(
        "download_url".to_owned(),
        json!(resolve_public_download_url(request, release)),
    );
    map.insert(
        "has_apk".to_owned(),
        json!(release.file_object_key.as_deref().is_some_and(|k| !k.is_empty())),
    );
    Value::Object(map)
}

struct CreateAppReleaseInput {
    platform: String,
    version: String,
    build_number: i32,
    title: String,
    changelog: Vec<String>,
    download_url: Option<String>,
    file_object_key: Option<String>,
    file_size_bytes: Option<i64>,
    file_sha256: Option<String>,
    is_mandatory: bool,
}

impl CreateAppReleaseInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();

        let platform = parse_required_enum(object, "platform", &APP_PLATFORMS, &mut field_errors);
        let version = parse_semver_field(object, "version", &mut field_errors);
        let build_number = parse_build_number_field(object, "build_number", &mut field_errors);
        let title = parse_trimmed_string_field(object, "title", 3, 120, &mut field_errors);
        let changelog = parse_changelog_field(object, "changelog", &mut field_errors);
        let download_url = parse_optional_http_url_field(object, "download_url", &mut field_errors);
        let file_object_key = parse_optional_trimmed_string_field(object, "file_object_key", 3, 255, &mut field_errors);
        if let Some(ref key) = file_object_key
            && (!super::storage::is_safe_object_key(key) || !key.starts_with("releases/"))
        {
            field_errors.insert(
                "file_object_key".into(),
                json!(["file_object_key rilis tidak valid atau harus berawalan releases/."]),
            );
        }
        let file_size_bytes = parse_optional_non_negative_bigint(object, "file_size_bytes", &mut field_errors);
        let file_sha256 = parse_optional_sha256_field(object, "file_sha256", &mut field_errors);
        let is_mandatory = parse_optional_bool_field(object, "is_mandatory", false, &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            platform: platform.expect("validated"),
            version: version.expect("validated"),
            build_number: build_number.expect("validated"),
            title: title.expect("validated"),
            changelog: changelog.expect("validated"),
            download_url,
            file_object_key,
            file_size_bytes,
            file_sha256,
            is_mandatory,
        })
    }
}

fn parse_platform(raw: Option<&str>) -> &'static str {
    let normalized = raw.unwrap_or("android").trim().to_ascii_lowercase();
    if normalized == "web" { "web" } else { "android" }
}

fn parse_build(raw: Option<&str>) -> i32 {
    raw.map(str::trim)
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(0)
}

fn is_strict_semver(raw: &str) -> bool {
    let mut parts = raw.split('.');
    let Some(major) = parts.next() else { return false };
    let Some(minor) = parts.next() else { return false };
    let Some(patch) = parts.next() else { return false };
    if parts.next().is_some() {
        return false;
    }
    [major, minor, patch]
        .iter()
        .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_semver_field(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<String> {
    match object.get(key) {
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if is_strict_semver(trimmed) {
                Some(trimmed.to_owned())
            } else {
                field_errors.insert(key.into(), json!(["Versi harus memakai format semver seperti 1.2.0"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

fn parse_build_number_field(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<i32> {
    match object.get(key) {
        Some(Value::Number(num)) => {
            if let Some(val) = num.as_i64().filter(|&n| (1..=999_999).contains(&n)) {
                Some(val as i32)
            } else {
                field_errors.insert(key.into(), json!(["Expected integer from 1 to 999999"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected number"]));
            None
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

fn parse_trimmed_string_field(
    object: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            let count = trimmed.chars().count();
            if (min..=max).contains(&count) {
                Some(trimmed.to_owned())
            } else {
                field_errors.insert(
                    key.into(),
                    json!([format!("Expected string length between {min} and {max}")]),
                );
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

fn parse_optional_trimmed_string_field(
    object: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            let count = trimmed.chars().count();
            if (min..=max).contains(&count) {
                Some(trimmed.to_owned())
            } else {
                field_errors.insert(
                    key.into(),
                    json!([format!("Expected string length between {min} and {max}")]),
                );
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn parse_changelog_field(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<Vec<String>> {
    match object.get(key) {
        Some(Value::Array(items)) => {
            if items.is_empty() || items.len() > 20 {
                field_errors.insert(key.into(), json!(["Array must contain between 1 and 20 items"]));
                return None;
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(raw) = item.as_str() else {
                    field_errors.insert(
                        key.into(),
                        json!(["Expected string items between 2 and 240 characters"]),
                    );
                    return None;
                };
                let trimmed = raw.trim();
                let count = trimmed.chars().count();
                if !(2..=240).contains(&count) {
                    field_errors.insert(
                        key.into(),
                        json!(["Expected string items between 2 and 240 characters"]),
                    );
                    return None;
                }
                out.push(trimmed.to_owned());
            }
            Some(out)
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected array"]));
            None
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

fn parse_optional_http_url_field(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            let valid = (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
                && ParsedUrl::parse(trimmed).is_some_and(|parsed| matches!(parsed.scheme.as_str(), "http" | "https"));
            if valid {
                Some(trimmed.to_owned())
            } else {
                field_errors.insert(key.into(), json!(["URL unduhan harus diawali http:// atau https://"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn parse_optional_non_negative_bigint(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<i64> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::Number(num)) => {
            if let Some(val) = num.as_i64().filter(|&n| n >= 0) {
                Some(val)
            } else {
                field_errors.insert(key.into(), json!(["Expected non-negative integer"]));
                None
            }
        }
        Some(Value::String(raw)) => {
            let valid = !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit());
            if let Some(val) = valid.then(|| raw.parse::<i64>().ok()).flatten() {
                Some(val)
            } else {
                field_errors.insert(key.into(), json!(["Expected non-negative integer or digit string"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected non-negative integer"]));
            None
        }
    }
}

fn parse_optional_sha256_field(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                Some(trimmed.to_ascii_lowercase())
            } else {
                field_errors.insert(
                    key.into(),
                    json!(["Checksum SHA-256 harus terdiri dari 64 karakter hex."]),
                );
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn parse_optional_bool_field(
    object: &Map<String, Value>,
    key: &str,
    default: bool,
    field_errors: &mut Map<String, Value>,
) -> bool {
    match object.get(key) {
        None => default,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected boolean"]));
            default
        }
    }
}

/// Semver comparator matching `compareSemver` in `packages/contracts/src/schemas.ts`.
pub fn compare_semver(a: &str, b: &str) -> Ordering {
    let (a0, a1, a2) = parse_semver_parts(a);
    let (b0, b1, b2) = parse_semver_parts(b);
    (a0, a1, a2).cmp(&(b0, b1, b2))
}

fn parse_semver_parts(raw: &str) -> (u64, u64, u64) {
    let trimmed = raw.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let before_build = without_v.split('+').next().unwrap_or("0.0.0");
    let clean = before_build.split('-').next().unwrap_or("0.0.0");
    let mut nums = clean.split('.').map(|seg| seg.parse::<u64>().ok().unwrap_or(0));
    (
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
    )
}

/// Release comparison matching `isNewerRelease` in `packages/contracts/src/schemas.ts`.
pub fn is_newer_release(current_version: &str, current_build: i32, latest_version: &str, latest_build: i32) -> bool {
    if current_build <= 0 {
        return compare_semver(latest_version, current_version).is_gt();
    }
    if latest_build > current_build {
        return true;
    }
    if latest_build < current_build {
        return false;
    }
    compare_semver(latest_version, current_version).is_gt()
}

fn forbidden(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": message }))).into_response()
}

fn not_found(message: &str) -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": message }))).into_response()
}

fn redirect_found(location: &str) -> Response {
    let mut response = StatusCode::FOUND.into_response();
    response
        .headers_mut()
        .insert("location", location.parse().expect("valid redirect location"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_and_release_comparison_match_node_contracts() {
        assert_eq!(compare_semver("v1.4.2+build9", "1.4.2-beta"), Ordering::Equal);
        assert_eq!(compare_semver("1.10.0", "1.2.9"), Ordering::Greater);
        assert_eq!(compare_semver("1.2.0", "1.2.1"), Ordering::Less);

        assert!(is_newer_release("1.2.0", 0, "1.3.0", 7));
        assert!(!is_newer_release("1.4.0", 0, "1.4.0", 9));
        assert!(is_newer_release("1.4.0", 7, "1.4.0", 8));
        assert!(!is_newer_release("1.2.0", 10, "1.9.0", 9));
        assert!(is_newer_release("1.4.0", 9, "1.4.1", 9));
        assert!(!is_newer_release("1.4.1", 9, "1.4.1", 9));
    }

    #[test]
    fn platform_and_build_parsers_default_safely() {
        assert_eq!(parse_platform(None), "android");
        assert_eq!(parse_platform(Some(" WEB ")), "web");
        assert_eq!(parse_platform(Some("ios")), "android");

        assert_eq!(parse_build(None), 0);
        assert_eq!(parse_build(Some("-3")), 0);
        assert_eq!(parse_build(Some("abc")), 0);
        assert_eq!(parse_build(Some(" 42 ")), 42);
    }

    #[test]
    fn optional_sha256_parser_normalizes_and_validates() {
        let mut errs = Map::new();
        assert_eq!(parse_optional_sha256_field(&Map::new(), "file_sha256", &mut errs), None);
        assert!(errs.is_empty());

        let mut obj = Map::new();
        obj.insert("file_sha256".into(), Value::String("   ".into()));
        assert_eq!(parse_optional_sha256_field(&obj, "file_sha256", &mut errs), None);
        assert!(errs.is_empty());

        let upper = "0123456789ABCDEF".repeat(4);
        obj.insert("file_sha256".into(), Value::String(format!(" {upper} ")));
        assert_eq!(
            parse_optional_sha256_field(&obj, "file_sha256", &mut errs),
            Some(upper.to_ascii_lowercase())
        );
        assert!(errs.is_empty());

        obj.insert("file_sha256".into(), Value::String("not-valid-hex".into()));
        assert_eq!(parse_optional_sha256_field(&obj, "file_sha256", &mut errs), None);
        assert!(errs.contains_key("file_sha256"));
    }
}
