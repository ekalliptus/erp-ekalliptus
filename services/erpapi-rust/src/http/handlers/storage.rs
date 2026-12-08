use laravel::prelude::*;
use laravel::time::Dates;
use laravel::{db, http::Request};
use serde_json::{Map, json};

use super::agent_storage::{sign_download, sign_upload};
use super::payroll_runs::can_view_all;
use super::print_jobs::parse_required_string;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::parse_required_enum;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

const UPLOAD_CATEGORIES: [&str; 8] = [
    "receipt",
    "selfie",
    "product",
    "avatar",
    "release",
    "portfolio",
    "blog",
    "print-jobs",
];
const PORTFOLIO_IMAGE_MIMES: [&str; 4] = ["image/webp", "image/png", "image/jpeg", "image/avif"];
const UPLOAD_TTL_SECONDS: i64 = 900;
const DOWNLOAD_TTL_SECONDS: i64 = 3600;

/// `POST /api/storage/presign-upload`: validates category permissions and issues a presigned upload URL.
pub async fn presign_upload(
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
    let category = parse_required_enum(object, "category", &UPLOAD_CATEGORIES, &mut field_errors);
    let filename = parse_required_string(object, "filename", 1, 160, &mut field_errors);
    let content_type = parse_required_string(object, "content_type", 3, 120, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let (category, filename, content_type) = (
        category.expect("validated"),
        filename.expect("validated"),
        content_type.expect("validated"),
    );

    if category == "release" && user.role.code != "owner" {
        return Ok(forbidden(
            "Forbidden: hanya Owner yang dapat mengunggah file rilis aplikasi.",
        ));
    }
    if category == "portfolio" {
        let allowed = user.permissions.contains("portfolio:create") || user.permissions.contains("portfolio:update");
        if !allowed {
            return Ok(forbidden(
                "Forbidden: Anda tidak memiliki izin mengunggah media portofolio.",
            ));
        }
        if !is_allowed_portfolio_image_mime(&content_type) {
            return Ok(invalid(json!(
                "Format gambar portofolio hanya mendukung WEBP, PNG, JPG, atau AVIF."
            )));
        }
    }
    if category == "blog" {
        let allowed = user.permissions.contains("blog:create") || user.permissions.contains("blog:update");
        if !allowed {
            return Ok(forbidden("Forbidden: Anda tidak memiliki izin mengunggah media blog."));
        }
        if !is_allowed_portfolio_image_mime(&content_type) {
            return Ok(invalid(json!(
                "Format gambar blog hanya mendukung WEBP, PNG, JPG, atau AVIF."
            )));
        }
    }
    if category == "product" {
        let allowed = user.permissions.contains("inventory:create") || user.permissions.contains("inventory:update");
        if !allowed {
            return Ok(forbidden(
                "Forbidden: Anda tidak memiliki izin mengunggah media produk.",
            ));
        }
    }
    if category == "receipt" {
        let allowed = user.permissions.contains("finance:create") || user.permissions.contains("finance:update");
        if !allowed {
            return Ok(forbidden(
                "Forbidden: Anda tidak memiliki izin mengunggah bukti transaksi.",
            ));
        }
    }
    if category == "print-jobs" && !user.permissions.contains("printer:create") {
        return Ok(forbidden(
            "Forbidden: Anda tidak memiliki izin mengunggah dokumen cetak.",
        ));
    }

    if let Err(msg) = validate_presign_mime_and_ext(&category, &filename, &content_type) {
        return Ok(invalid(json!(msg)));
    }

    let safe_name = sanitize_filename(&filename);
    let now = laravel::now();
    let ts_ms = now.timestamp().as_millisecond();
    let full_uuid = laravel::str::uuid().to_string();
    let short_uuid = &full_uuid[..8];
    let yyyy_mm = now.in_tz("UTC").expect("UTC timezone should exist").format("%Y/%m");

    let object_key = match category.as_str() {
        "release" => format!("releases/android/{ts_ms}-{short_uuid}-{safe_name}"),
        "print-jobs" => format!("print-jobs/{yyyy_mm}/{full_uuid}-{safe_name}"),
        _ => format!("{category}/{}/{ts_ms}-{short_uuid}-{safe_name}", user.employee.id),
    };

    let upload_url = sign_upload(&object_key).await?;

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let after_data = json!({
        "category": category,
        "content_type": content_type,
        "object_key": object_key,
    });
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
         VALUES ({actor}, {platform}, 'storage', 'presign_upload', {object_key}, {after_data})"
    )
    .insert()
    .await?;

    Ok(Json(json!({
        "object_key": object_key,
        "upload_url": upload_url,
        "expires_in": UPLOAD_TTL_SECONDS,
    }))
    .into_response())
}

/// `POST /api/storage/presign-download`: authorizes object key ownership/role access and issues a signed URL.
pub async fn presign_download(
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
    let key = parse_required_string(object, "object_key", 3, 255, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let key = key.expect("validated");

    if !is_safe_object_key(&key) {
        return Ok(invalid(json!("Invalid object key.")));
    }

    if !authorize_storage_download(&user, &key).await? {
        return Ok(forbidden("Forbidden: Anda tidak berhak mengunduh objek ini."));
    }

    let download_url = sign_download(&key, DOWNLOAD_TTL_SECONDS).await?;

    let top = key.split('/').next().unwrap_or("");
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let after_data = json!({ "category": top });
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
         VALUES ({actor}, {platform}, 'storage', 'presign_download', {key}, {after_data})"
    )
    .insert()
    .await?;

    Ok(Json(json!({
        "object_key": key,
        "download_url": download_url,
        "expires_in": DOWNLOAD_TTL_SECONDS,
    }))
    .into_response())
}

pub(crate) fn is_allowed_portfolio_image_mime(content_type: &str) -> bool {
    let normalized = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    PORTFOLIO_IMAGE_MIMES.contains(&normalized.as_str())
}

fn validate_presign_mime_and_ext(category: &str, filename: &str, content_type: &str) -> Result<(), &'static str> {
    let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let lower_name = filename.trim().to_ascii_lowercase();
    let ext = lower_name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");

    if matches!(ext, "html" | "htm" | "xhtml" | "mhtml" | "svg" | "svgz")
        || matches!(mime.as_str(), "text/html" | "application/xhtml+xml" | "image/svg+xml")
    {
        return Err("Format HTML/SVG tidak diizinkan untuk upload presigned.");
    }

    match category {
        "portfolio" => {
            if !PORTFOLIO_IMAGE_MIMES.contains(&mime.as_str())
                || !matches!(ext, "webp" | "png" | "jpg" | "jpeg" | "avif")
            {
                return Err("Format gambar portofolio hanya mendukung WEBP, PNG, JPG, atau AVIF.");
            }
        }
        "blog" => {
            if !PORTFOLIO_IMAGE_MIMES.contains(&mime.as_str())
                || !matches!(ext, "webp" | "png" | "jpg" | "jpeg" | "avif")
            {
                return Err("Format gambar blog hanya mendukung WEBP, PNG, JPG, atau AVIF.");
            }
        }
        "avatar" | "selfie" | "product" => {
            if !matches!(mime.as_str(), "image/webp" | "image/png" | "image/jpeg" | "image/jpg")
                || !matches!(ext, "webp" | "png" | "jpg" | "jpeg")
            {
                return Err("Format gambar hanya mendukung WEBP, PNG, atau JPG.");
            }
        }
        "receipt" => {
            if !matches!(
                mime.as_str(),
                "application/pdf" | "image/webp" | "image/png" | "image/jpeg" | "image/jpg"
            ) || !matches!(ext, "pdf" | "webp" | "png" | "jpg" | "jpeg")
            {
                return Err("Bukti transaksi harus berupa PDF, WEBP, PNG, atau JPG.");
            }
        }
        "release" => {
            if ext != "apk"
                || !matches!(
                    mime.as_str(),
                    "application/vnd.android.package-archive" | "application/octet-stream" | "application/zip"
                )
            {
                return Err("File rilis Android harus berformat APK.");
            }
        }
        "print-jobs" => {
            let valid_ext = matches!(
                ext,
                "pdf"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "webp"
                    | "bmp"
                    | "gif"
                    | "tif"
                    | "tiff"
                    | "docx"
                    | "doc"
                    | "xlsx"
                    | "xls"
                    | "pptx"
                    | "ppt"
                    | "odt"
                    | "ods"
                    | "odp"
                    | "txt"
                    | "md"
                    | "markdown"
                    | "csv"
            );
            let valid_mime = mime == "application/pdf"
                || mime.starts_with("image/")
                || mime.starts_with("text/")
                || mime.contains("wordprocessingml")
                || mime.contains("spreadsheetml")
                || mime.contains("presentationml")
                || mime == "application/msword"
                || mime == "application/vnd.ms-excel"
                || mime == "application/vnd.ms-powerpoint"
                || mime == "application/octet-stream";
            if !valid_ext || !valid_mime {
                return Err("Format dokumen cetak tidak didukung.");
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn is_safe_object_key(key: &str) -> bool {
    if key.is_empty()
        || key.bytes().any(|b| b <= 0x1f || b == 0x7f)
        || key.contains('\\')
        || key.starts_with('/')
        || key.ends_with('/')
    {
        return false;
    }
    let segments: Vec<&str> = key.split('/').collect();
    segments.len() >= 2
        && segments
            .iter()
            .all(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
}

pub(crate) async fn authorize_storage_download(user: &AuthenticatedEmployee, key: &str) -> laravel::Result<bool> {
    if !is_safe_object_key(key) {
        return Ok(false);
    }

    let segments: Vec<&str> = key.split('/').collect();
    let emp_id_str = user.employee.id.to_string();

    match segments[0] {
        "receipt" => Ok((segments.len() >= 3 && segments[1] == emp_id_str)
            || (segments.len() >= 2 && user.permissions.contains("finance:view"))),
        "selfie" => {
            Ok(segments.len() >= 3 && (segments[1] == emp_id_str || user.permissions.contains("attendance:approve")))
        }
        "avatar" => Ok(segments.len() >= 3 && (segments[1] == emp_id_str || user.permissions.contains("rbac:view"))),
        "slips" => {
            if !user.permissions.contains("payroll:view") {
                return Ok(false);
            }
            if can_view_all(&user.role.code) {
                return Ok(true);
            }
            let expected_filename = format!("{}.pdf", user.employee.employee_code);
            if segments.len() != 3 || segments[2] != expected_filename {
                return Ok(false);
            }
            let Some(run_id) = parse_uuid(segments[1]) else {
                return Ok(false);
            };
            let owned = db::query!(
                "SELECT id FROM payroll_items WHERE employee_id = {user.employee.id} AND payroll_run_id = {run_id} LIMIT 1"
            )
            .scalar::<laravel::str::Uuid>()
            .await?;
            Ok(owned.is_some())
        }
        "invoices" => Ok(segments.len() >= 2 && user.permissions.contains("finance:view")),
        "product" => Ok(segments.len() >= 2 && user.permissions.contains("inventory:view")),
        "portfolio" => Ok(segments.len() >= 3 && user.permissions.contains("portfolio:view")),
        "blog" => Ok(segments.len() >= 3 && user.permissions.contains("blog:view")),
        "print-jobs" => Ok(segments.len() >= 2 && user.permissions.contains("printer:view")),
        _ => Ok(false),
    }
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || "._-".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .take(96)
        .collect()
}

fn forbidden(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": message }))).into_response()
}
