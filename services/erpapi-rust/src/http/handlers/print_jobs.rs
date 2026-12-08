use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::ToSpan;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::{sign_download_optional, touch_print_signal};
use crate::actions::print_jobs::{ApproverNotice, notify_printer_approvers_in_tx, resolve_pricing_for_spec};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::PrintJob;
use crate::models::print_device::parse_uuid;
use crate::models::print_job::{
    MAX_PRINT_FILE_BYTES, PRINT_COLOR_MODES, PRINT_FITS, PRINT_MANUAL_SOURCES, PRINT_ORIENTATIONS, PRINT_PAPER_SIZES,
    PRINT_QUALITIES, calculate_print_job_pricing, format_rupiah, generate_print_job_code, is_safe_print_object_key,
    is_valid_page_range_syntax, parse_page_range_count,
};

#[laravel::query]
pub struct JobFilters {
    pub status: Option<String>,
    pub source: Option<String>,
    pub q: Option<String>,
    #[default = 50]
    pub limit: i64,
}

#[derive(db::FromRow)]
struct JobsSummary {
    pending_approval: i32,
    queued: i32,
    printing: i32,
    failed: i32,
    printed_today: i32,
    revenue_today: String,
}

/// `GET /api/print/jobs`: lists filtered print jobs newest first alongside queue & Jakarta today KPIs.
pub async fn index(Query(filters): Query<JobFilters>) -> laravel::Result<Json<Value>> {
    let limit = filters.limit.clamp(1, 200);
    let status_filter = filters
        .status
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "all");
    let status_mode: &str = match status_filter.as_deref() {
        None => "all",
        Some("active") => "active",
        Some("in_progress") => "in_progress",
        Some(_) => "exact",
    };
    let exact_status: Option<&str> = match status_mode {
        "exact" => status_filter.as_deref(),
        _ => None,
    };
    let source_filter = filters
        .source
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "all");
    let q_pattern = filters
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let rows = db::query!(
        "SELECT * FROM print_jobs
         WHERE (
             {status_mode} = 'all'
             OR ({status_mode} = 'active' AND status IN ('pending_approval', 'queued', 'printing'))
             OR ({status_mode} = 'in_progress' AND status IN ('queued', 'printing'))
             OR ({status_mode} = 'exact' AND status = {exact_status})
         )
         AND ({source_filter}::text IS NULL OR source = {source_filter})
         AND (
             {q_pattern}::text IS NULL
             OR job_code ILIKE {q_pattern}
             OR file_name ILIKE {q_pattern}
             OR customer_name ILIKE {q_pattern}
             OR customer_phone ILIKE {q_pattern}
         )
         ORDER BY created_at DESC
         LIMIT {limit}"
    )
    .select_as::<PrintJob>()
    .await?;

    let start_of_today = laravel::now()
        .in_tz("Asia/Jakarta")
        .expect("Asia/Jakarta timezone should exist")
        .start_of_day()
        .expect("start of day");
    let today_start = start_of_today.timestamp();
    let today_end = start_of_today.plus(1.day()).timestamp();

    let summary = db::query!(
        "SELECT
            count(*) FILTER (WHERE status = 'pending_approval')::int AS pending_approval,
            count(*) FILTER (WHERE status = 'queued')::int AS queued,
            count(*) FILTER (WHERE status = 'printing')::int AS printing,
            count(*) FILTER (WHERE status = 'failed')::int AS failed,
            count(*) FILTER (WHERE status = 'printed' AND printed_at >= {today_start} AND printed_at < {today_end})::int AS printed_today,
            coalesce(sum(total_price) FILTER (WHERE status = 'printed' AND printed_at >= {today_start} AND printed_at < {today_end}), 0)::text AS revenue_today
         FROM print_jobs"
    )
    .select_one_as::<JobsSummary>()
    .await?
    .unwrap_or(JobsSummary {
        pending_approval: 0,
        queued: 0,
        printing: 0,
        failed: 0,
        printed_today: 0,
        revenue_today: "0".to_owned(),
    });

    Ok(Json(json!({
        "jobs": rows.iter().map(PrintJob::to_json).collect::<Vec<_>>(),
        "summary": {
            "pending_approval": summary.pending_approval,
            "queued": summary.queued,
            "printing": summary.printing,
            "failed": summary.failed,
            "printed_today": summary.printed_today,
            "revenue_today": summary.revenue_today,
        },
    })))
}

/// `GET /api/print/jobs/{id}`: returns one print job with an optional presigned download URL.
pub async fn show(Params(id): Params<String>) -> laravel::Result<Response> {
    let Some(job_id) = parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let Some(job) = db::query!("SELECT * FROM print_jobs WHERE id = {job_id} LIMIT 1")
        .select_one_as::<PrintJob>()
        .await?
    else {
        return Ok(job_not_found_response());
    };

    let download_url = if job.file_deleted_at.is_none() && is_safe_print_object_key(&job.file_object_key) {
        sign_download_optional(Some(&job.file_object_key), 600).await
    } else {
        None
    };

    Ok(Json(json!({
        "job": job.to_json(),
        "download_url": download_url,
    }))
    .into_response())
}

/// `POST /api/print/jobs/manual`: creates a manual web/mobile print job and notifies approvers if pending.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreateManualJobInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()),
    };

    if !is_safe_print_object_key(&input.file_object_key) {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "file_object_key harus berada di prefix print-jobs/." })),
        )
            .into_response());
    }
    if input.file_size_bytes > MAX_PRINT_FILE_BYTES {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Ukuran file maksimal 25 MB." })),
        )
            .into_response());
    }

    let pages_to_print = match parse_page_range_count(input.page_range.as_deref(), input.detected_page_count) {
        Ok(pages) => pages,
        Err(message) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": message }))).into_response()),
    };

    let actor = user.employee.id;
    let actor_auth_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();
    let can_approve = user.permissions.contains("printer:approve");
    let auto_approved = input.auto_approve && can_approve;
    let status = if auto_approved { "queued" } else { "pending_approval" };
    let approved_by = auto_approved.then_some(actor);
    let now = laravel::now().timestamp();
    let approved_at = auto_approved.then_some(now);
    let finance_account_id = if auto_approved && input.auto_post_finance {
        if let Some(acc_id) = input.finance_account_id {
            let acc_active = db::query!("SELECT is_active FROM finance_accounts WHERE id = {acc_id} LIMIT 1")
                .scalar::<bool>()
                .await?;
            if acc_active != Some(true) {
                return Ok((
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "Akun kas tujuan tidak ditemukan atau nonaktif." })),
                )
                    .into_response());
            }
            Some(acc_id)
        } else {
            None
        }
    } else {
        None
    };
    let customer_name = input.customer_name.unwrap_or_else(|| user.employee.full_name.clone());

    let created = db::transaction(async |tx| {
        let (price_per_page, duplex_discount) =
            resolve_pricing_for_spec(tx, &input.paper_size, &input.color_mode).await?;
        let (unit_price, total_price) = calculate_print_job_pricing(
            pages_to_print,
            input.copies,
            price_per_page,
            input.duplex,
            duplex_discount,
            input.discount_amount,
        );

        let job_code = generate_print_job_code();
        let job = db::query!(
            tx,
            "INSERT INTO print_jobs (
                job_code, source, device_id, customer_name, customer_phone, customer_note,
                file_name, file_mime, file_size_bytes, file_object_key, detected_page_count,
                paper_size, color_mode, quality, copies, orientation, fit, borderless, duplex,
                page_range, pages_to_print, unit_price_per_page, discount_amount, total_price,
                status, finance_account_id, approved_by, approved_at, created_by, created_at, updated_at
             ) VALUES (
                {job_code}, {input.source}, {input.device_id}, {customer_name}, {input.customer_phone}, {input.customer_note},
                {input.file_name}, {input.file_mime}, {input.file_size_bytes}, {input.file_object_key}, {input.detected_page_count},
                {input.paper_size}, {input.color_mode}, {input.quality}, {input.copies}, {input.orientation}, {input.fit},
                {input.borderless}, {input.duplex}, {input.page_range}, {pages_to_print}, {unit_price},
                {input.discount_amount}, {total_price}, {status}, {finance_account_id}, {approved_by}, {approved_at},
                {actor}, {now}, {now}
             )
             RETURNING *"
        )
        .insert_returning_as::<PrintJob>()
        .await?
        .expect("inserted print job must be returned");

        let entity_id = job.id.to_string();
        let before_data: Option<Value> = None;
        let after_data = job.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'create_manual_print_job', {entity_id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "job_id": job.id,
            "job_code": job.job_code,
            "status": job.status,
            "source": job.source,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "job_created", &event).await?;

        if !auto_approved {
            let title = format!("Permintaan Print Baru: {}", job.job_code);
            let body = format!(
                "{} ({} hal, {}) menunggu persetujuan.",
                job.file_name,
                job.pages_to_print,
                format_rupiah(job.total_price)
            );
            notify_printer_approvers_in_tx(
                tx,
                ApproverNotice {
                    event_type: "print_job_pending",
                    title: &title,
                    body: &body,
                    exclude_auth_user_id: actor_auth_id,
                    actor_employee_id: Some(actor),
                    entity_id: &entity_id,
                    payload: json!({ "job_id": job.id, "job_code": job.job_code }),
                },
            )
            .await?;
        }

        Ok(job)
    })
    .await?;

    if created.status == "queued" {
        touch_print_signal("manual_job_queued", created.device_id).await;
    }

    Ok((StatusCode::CREATED, Json(json!({ "job": created.to_json() }))).into_response())
}

pub(crate) fn invalid_job_id_response() -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": "ID print job tidak valid." })),
    )
        .into_response()
}

pub(crate) fn job_not_found_response() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": "Print job tidak ditemukan." })),
    )
        .into_response()
}

pub(crate) fn parse_required_string(
    object: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key).and_then(Value::as_str) {
        Some(raw) => {
            let trimmed = raw.trim();
            let count = trimmed.chars().count();
            if count < min || count > max {
                field_errors.insert(key.into(), json!([format!("Expected {min}..={max} characters")]));
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

pub(crate) fn parse_optional_nullable_string(
    object: &Map<String, Value>,
    key: &str,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.chars().count() > max {
                field_errors.insert(key.into(), json!([format!("Expected at most {max} characters")]));
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

pub(crate) fn parse_required_rupiah(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<i64> {
    match object.get(key) {
        Some(val) => parse_non_negative_bigint_value(val).or_else(|| {
            field_errors.insert(key.into(), json!(["Expected non-negative integer or digit string"]));
            None
        }),
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

pub(crate) fn parse_optional_rupiah(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<i64> {
    match object.get(key) {
        None => None,
        Some(val) => parse_non_negative_bigint_value(val).or_else(|| {
            field_errors.insert(key.into(), json!(["Expected non-negative integer or digit string"]));
            None
        }),
    }
}

fn parse_non_negative_bigint_value(val: &Value) -> Option<i64> {
    let parsed = match val {
        Value::Number(num) => num.as_i64(),
        Value::String(text) => {
            let trimmed = text.trim();
            if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
                trimmed.parse().ok()
            } else {
                None
            }
        }
        _ => None,
    };
    parsed.filter(|&v| v >= 0)
}

pub(crate) fn parse_optional_enum(
    object: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None => None,
        Some(Value::String(val)) if allowed.contains(&val.as_str()) => Some(val.clone()),
        Some(_) => {
            field_errors.insert(key.into(), json!([format!("Expected one of {}", allowed.join(", "))]));
            None
        }
    }
}

pub(crate) fn parse_optional_i32_range(
    object: &Map<String, Value>,
    key: &str,
    min: i32,
    max: i32,
    field_errors: &mut Map<String, Value>,
) -> Option<i32> {
    match object.get(key) {
        None => None,
        Some(Value::Number(num)) => match num.as_i64().and_then(|v| i32::try_from(v).ok()) {
            Some(v) if v >= min && v <= max => Some(v),
            _ => {
                field_errors.insert(key.into(), json!([format!("Expected integer between {min} and {max}")]));
                None
            }
        },
        Some(_) => {
            field_errors.insert(key.into(), json!([format!("Expected integer between {min} and {max}")]));
            None
        }
    }
}

pub(crate) fn parse_optional_bool(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<bool> {
    match object.get(key) {
        None => None,
        Some(Value::Bool(val)) => Some(*val),
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected boolean"]));
            None
        }
    }
}

pub(crate) fn parse_patch_page_range(
    object: &Map<String, Value>,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match object.get("page_range") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.chars().count() > 100 {
                field_errors.insert("page_range".into(), json!(["Expected at most 100 characters"]));
                None
            } else if trimmed.is_empty() {
                Some(None)
            } else if is_valid_page_range_syntax(trimmed) {
                Some(Some(trimmed.to_owned()))
            } else {
                field_errors.insert(
                    "page_range".into(),
                    json!(["Format rentang halaman tidak valid (contoh: 1-3,5)."]),
                );
                None
            }
        }
        Some(_) => {
            field_errors.insert("page_range".into(), json!(["Expected string or null"]));
            None
        }
    }
}

pub(crate) fn parse_patch_uuid(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<Uuid>> {
    match object.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(raw)) => match parse_uuid(raw) {
            Some(uuid) => Some(Some(uuid)),
            None => {
                field_errors.insert(key.into(), json!(["Expected valid UUID"]));
                None
            }
        },
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected valid UUID"]));
            None
        }
    }
}

struct CreateManualJobInput {
    file_name: String,
    file_mime: String,
    file_size_bytes: i64,
    file_object_key: String,
    detected_page_count: i32,
    customer_name: Option<String>,
    customer_phone: Option<String>,
    customer_note: Option<String>,
    paper_size: String,
    color_mode: String,
    quality: String,
    copies: i32,
    orientation: String,
    fit: String,
    borderless: bool,
    duplex: bool,
    page_range: Option<String>,
    discount_amount: i64,
    auto_approve: bool,
    auto_post_finance: bool,
    finance_account_id: Option<Uuid>,
    device_id: Option<Uuid>,
    source: String,
}

impl CreateManualJobInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let file_name = parse_required_string(object, "file_name", 1, 200, &mut field_errors);
        let file_mime = parse_required_string(object, "file_mime", 3, 120, &mut field_errors);
        let file_size_bytes = parse_required_rupiah(object, "file_size_bytes", &mut field_errors);
        let file_object_key = parse_required_string(object, "file_object_key", 5, 255, &mut field_errors);
        let detected_page_count =
            parse_optional_i32_range(object, "detected_page_count", 1, 2000, &mut field_errors).unwrap_or(1);
        let customer_name = parse_optional_nullable_string(object, "customer_name", 120, &mut field_errors);
        let customer_phone = parse_optional_nullable_string(object, "customer_phone", 64, &mut field_errors);
        let customer_note = parse_optional_nullable_string(object, "customer_note", 500, &mut field_errors);
        let paper_size = parse_optional_enum(object, "paper_size", &PRINT_PAPER_SIZES, &mut field_errors)
            .unwrap_or_else(|| "a4".to_owned());
        let color_mode = parse_optional_enum(object, "color_mode", &PRINT_COLOR_MODES, &mut field_errors)
            .unwrap_or_else(|| "color".to_owned());
        let quality = parse_optional_enum(object, "quality", &PRINT_QUALITIES, &mut field_errors)
            .unwrap_or_else(|| "normal".to_owned());
        let copies = parse_optional_i32_range(object, "copies", 1, 99, &mut field_errors).unwrap_or(1);
        let orientation = parse_optional_enum(object, "orientation", &PRINT_ORIENTATIONS, &mut field_errors)
            .unwrap_or_else(|| "auto".to_owned());
        let fit =
            parse_optional_enum(object, "fit", &PRINT_FITS, &mut field_errors).unwrap_or_else(|| "contain".to_owned());
        let borderless = parse_optional_bool(object, "borderless", &mut field_errors).unwrap_or(false);
        let duplex = parse_optional_bool(object, "duplex", &mut field_errors).unwrap_or(false);
        let page_range = parse_patch_page_range(object, &mut field_errors).flatten();
        let discount_amount = parse_optional_rupiah(object, "discount_amount", &mut field_errors).unwrap_or(0);
        let auto_approve = parse_optional_bool(object, "auto_approve", &mut field_errors).unwrap_or(false);
        let auto_post_finance = parse_optional_bool(object, "auto_post_finance", &mut field_errors).unwrap_or(false);
        let finance_account_id = parse_patch_uuid(object, "finance_account_id", &mut field_errors).flatten();
        let device_id = parse_patch_uuid(object, "device_id", &mut field_errors).flatten();
        let source = parse_optional_enum(object, "source", &PRINT_MANUAL_SOURCES, &mut field_errors)
            .unwrap_or_else(|| "manual_web".to_owned());

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            file_name: file_name.expect("checked"),
            file_mime: file_mime.expect("checked"),
            file_size_bytes: file_size_bytes.expect("checked"),
            file_object_key: file_object_key.expect("checked"),
            detected_page_count,
            customer_name,
            customer_phone,
            customer_note,
            paper_size,
            color_mode,
            quality,
            copies,
            orientation,
            fit,
            borderless,
            duplex,
            page_range,
            discount_amount,
            auto_approve,
            auto_post_finance,
            finance_account_id,
            device_id,
            source,
        })
    }
}
