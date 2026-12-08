use laravel::prelude::*;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use crate::actions::print_jobs::resolve_pricing_for_spec;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{
    invalid_job_id_response, job_not_found_response, parse_optional_bool, parse_optional_enum,
    parse_optional_i32_range, parse_optional_rupiah, parse_patch_page_range,
};
use crate::models::PrintJob;
use crate::models::print_device::parse_uuid;
use crate::models::print_job::{
    PRINT_COLOR_MODES, PRINT_FITS, PRINT_ORIENTATIONS, PRINT_PAPER_SIZES, PRINT_QUALITIES, calculate_print_job_pricing,
    parse_page_range_count,
};

/// `PATCH /api/print/jobs/{id}/options`: updates print options on a pending job and recalculates price.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(job_id) = parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let input = match UpdateJobOptionsInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()),
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let Some(existing) = db::query!(tx, "SELECT * FROM print_jobs WHERE id = {job_id} FOR UPDATE")
            .select_one_as::<PrintJob>()
            .await?
        else {
            return Ok(Err(JobError::NotFound));
        };

        if existing.status != "pending_approval" && existing.status != "failed" {
            return Ok(Err(JobError::BadRequest(
                "Opsi cetak hanya bisa diubah saat status menunggu persetujuan atau gagal.".to_owned(),
            )));
        }

        let paper_size = input.paper_size.unwrap_or_else(|| existing.paper_size.clone());
        let color_mode = input.color_mode.unwrap_or_else(|| existing.color_mode.clone());
        let quality = input.quality.unwrap_or_else(|| existing.quality.clone());
        let copies = input.copies.unwrap_or(existing.copies);
        let orientation = input.orientation.unwrap_or_else(|| existing.orientation.clone());
        let fit = input.fit.unwrap_or_else(|| existing.fit.clone());
        let borderless = input.borderless.unwrap_or(existing.borderless);
        let duplex = input.duplex.unwrap_or(existing.duplex);
        let page_range = match input.page_range {
            Some(override_val) => override_val,
            None => existing.page_range.clone(),
        };
        let discount_amount = input.discount_amount.unwrap_or(existing.discount_amount);
        let detected_pages = input.detected_page_count.unwrap_or(existing.detected_page_count);

        let pages_to_print = match parse_page_range_count(page_range.as_deref(), detected_pages) {
            Ok(pages) => pages,
            Err(message) => return Ok(Err(JobError::BadRequest(message))),
        };

        let (price_per_page, duplex_discount) = resolve_pricing_for_spec(tx, &paper_size, &color_mode).await?;
        let (unit_price, total_price) = calculate_print_job_pricing(
            pages_to_print,
            copies,
            price_per_page,
            duplex,
            duplex_discount,
            discount_amount,
        );

        let row = db::query!(
            tx,
            "UPDATE print_jobs
             SET detected_page_count = {detected_pages},
                 paper_size = {paper_size},
                 color_mode = {color_mode},
                 quality = {quality},
                 copies = {copies},
                 orientation = {orientation},
                 fit = {fit},
                 borderless = {borderless},
                 duplex = {duplex},
                 page_range = {page_range},
                 pages_to_print = {pages_to_print},
                 unit_price_per_page = {unit_price},
                 discount_amount = {discount_amount},
                 total_price = {total_price},
                 updated_at = {now}
             WHERE id = {job_id}
             RETURNING *"
        )
        .update_returning_as::<PrintJob>()
        .await?
        .expect("updated job must be returned");

        let before_data = existing.to_json();
        let after_data = row.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'update_job_options', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "job_id": row.id,
            "job_code": row.job_code,
            "total_price": row.total_price.to_string(),
        });
        emit_erp_event_in_tx(tx, "erp:printer", "job_options_updated", &event).await?;

        Ok(Ok(row))
    })
    .await?;

    match outcome {
        Ok(job) => Ok(Json(json!({ "job": job.to_json() })).into_response()),
        Err(JobError::NotFound) => Ok(job_not_found_response()),
        Err(JobError::BadRequest(msg)) => Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response()),
    }
}

enum JobError {
    NotFound,
    BadRequest(String),
}

struct UpdateJobOptionsInput {
    paper_size: Option<String>,
    color_mode: Option<String>,
    quality: Option<String>,
    copies: Option<i32>,
    orientation: Option<String>,
    fit: Option<String>,
    borderless: Option<bool>,
    duplex: Option<bool>,
    page_range: Option<Option<String>>,
    discount_amount: Option<i64>,
    detected_page_count: Option<i32>,
}

impl UpdateJobOptionsInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let paper_size = parse_optional_enum(object, "paper_size", &PRINT_PAPER_SIZES, &mut field_errors);
        let color_mode = parse_optional_enum(object, "color_mode", &PRINT_COLOR_MODES, &mut field_errors);
        let quality = parse_optional_enum(object, "quality", &PRINT_QUALITIES, &mut field_errors);
        let copies = parse_optional_i32_range(object, "copies", 1, 99, &mut field_errors);
        let orientation = parse_optional_enum(object, "orientation", &PRINT_ORIENTATIONS, &mut field_errors);
        let fit = parse_optional_enum(object, "fit", &PRINT_FITS, &mut field_errors);
        let borderless = parse_optional_bool(object, "borderless", &mut field_errors);
        let duplex = parse_optional_bool(object, "duplex", &mut field_errors);
        let page_range = parse_patch_page_range(object, &mut field_errors);
        let discount_amount = parse_optional_rupiah(object, "discount_amount", &mut field_errors);
        let detected_page_count = parse_optional_i32_range(object, "detected_page_count", 1, 2000, &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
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
            detected_page_count,
        })
    }
}
