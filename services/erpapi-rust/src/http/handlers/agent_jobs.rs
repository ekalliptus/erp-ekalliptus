use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::touch_print_signal;
use crate::actions::print_jobs::{
    ApproverNotice, enqueue_wa_outbox_in_tx, notify_printer_approvers_in_tx, post_print_job_finance_in_tx,
    resolve_pricing_for_spec,
};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::handlers::print_jobs::{
    invalid_job_id_response, parse_optional_bool, parse_optional_enum, parse_optional_i32_range,
    parse_optional_nullable_string, parse_patch_page_range, parse_required_rupiah, parse_required_string,
};
use crate::models::print_device::parse_uuid;
use crate::models::print_job::{
    MAX_PRINT_FILE_BYTES, PRINT_COLOR_MODES, PRINT_FITS, PRINT_ORIENTATIONS, PRINT_PAPER_SIZES, PRINT_QUALITIES,
    calculate_print_job_pricing, format_rupiah, generate_print_job_code, is_safe_print_object_key,
    parse_page_range_count,
};
use crate::models::{PrintDevice, PrintJob};

const DEFAULT_FAILURE: &str = "Printer menolak atau gagal memproses job.";

enum Ingested {
    Duplicate(PrintJob),
    Created(PrintJob),
}

/// `POST /api/print-agent/jobs/ingest`: a WhatsApp file the bridge received, queued for an operator's approval.
pub async fn ingest(Authenticated(device): Authenticated<PrintDevice>, request: Request) -> laravel::Result<Response> {
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let wa_message_id = parse_required_string(object, "wa_message_id", 1, 180, &mut field_errors);
    let wa_chat_id = parse_required_string(object, "wa_chat_id", 3, 120, &mut field_errors);
    let customer_name = parse_optional_nullable_string(object, "customer_name", 120, &mut field_errors);
    let customer_phone = parse_optional_nullable_string(object, "customer_phone", 64, &mut field_errors);
    let customer_note = parse_optional_nullable_string(object, "customer_note", 500, &mut field_errors);
    let file_name = parse_required_string(object, "file_name", 1, 200, &mut field_errors);
    let file_mime = parse_required_string(object, "file_mime", 3, 120, &mut field_errors);
    let file_size_bytes = parse_required_rupiah(object, "file_size_bytes", &mut field_errors);
    let file_object_key = parse_required_string(object, "file_object_key", 5, 255, &mut field_errors);
    let detected_page_count = parse_optional_i32_range(object, "detected_page_count", 1, 2000, &mut field_errors);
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
    let confirmed_by_customer =
        parse_optional_bool(object, "confirmed_by_customer", &mut field_errors).unwrap_or(false);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (file_name, file_mime, file_object_key, wa_message_id, wa_chat_id) = (
        file_name.expect("validated"),
        file_mime.expect("validated"),
        file_object_key.expect("validated"),
        wa_message_id.expect("validated"),
        wa_chat_id.expect("validated"),
    );
    let file_size_bytes = file_size_bytes.expect("validated");
    let detected_pages = detected_page_count.unwrap_or(1).max(1);
    let pages_to_print = match parse_page_range_count(page_range.as_deref(), detected_pages) {
        Ok(count) => count,
        Err(message) => {
            field_errors.insert("page_range".into(), json!([message]));
            return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
        }
    };

    if !is_safe_print_object_key(&file_object_key) {
        return Ok(invalid(json!("file_object_key tidak valid.")));
    }
    if file_size_bytes > MAX_PRINT_FILE_BYTES {
        return Ok(invalid(json!("Ukuran file melebihi batas 25 MB.")));
    }

    if let Some(existing) = job_by_message(&wa_message_id).await? {
        return Ok(duplicate_response(&device, existing));
    }

    let outcome = db::transaction(async |tx| {
        if let Some(existing) = db::query!(tx, "SELECT * FROM print_jobs WHERE wa_message_id = {wa_message_id} LIMIT 1")
            .select_one_as::<PrintJob>()
            .await?
        {
            return Ok(Ingested::Duplicate(existing));
        }

        let job_code = generate_print_job_code();
        let initial_status = if confirmed_by_customer { "queued" } else { "pending_approval" };
        let (price_per_page, duplex_discount_per_page) =
            resolve_pricing_for_spec(tx, &paper_size, &color_mode).await?;
        let (unit_price_per_page, total_price) = calculate_print_job_pricing(
            pages_to_print,
            copies,
            price_per_page,
            duplex,
            duplex_discount_per_page,
            0,
        );
        let job = db::query!(
            tx,
            "INSERT INTO print_jobs (
                job_code, source, device_id, wa_message_id, wa_chat_id, customer_name, customer_phone,
                customer_note, file_name, file_mime, file_size_bytes, file_object_key, detected_page_count,
                paper_size, color_mode, quality, copies, orientation, fit, borderless, duplex, page_range,
                pages_to_print, unit_price_per_page, total_price, status
             ) VALUES (
                {job_code}, 'whatsapp', {device.id}, {wa_message_id}, {wa_chat_id}, {customer_name}, {customer_phone},
                {customer_note}, {file_name}, {file_mime}, {file_size_bytes}, {file_object_key}, {detected_pages},
                {paper_size}, {color_mode}, {quality}, {copies}, {orientation}, {fit}, {borderless}, {duplex}, {page_range},
                {pages_to_print}, {unit_price_per_page}, {total_price}, {initial_status}
             )
             RETURNING *"
        )
        .insert_returning_as::<PrintJob>()
        .await?
        .expect("insert returning returns the new job");

        if !confirmed_by_customer {
            enqueue_wa_outbox_in_tx(tx, &job, "received").await?;
        }

        let (entity, price, pages) = (job.id.to_string(), job.total_price.to_string(), job.pages_to_print);
        let after = json!({
            "job_code": job.job_code,
            "device_id": device.id,
            "file_name": job.file_name,
            "pages": pages,
            "copies": job.copies,
            "paper_size": job.paper_size,
            "color_mode": job.color_mode,
            "status": job.status,
            "total_price": price,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES (NULL, 'system', 'printer', 'ingest_whatsapp_job', {entity}, {after})"
        )
        .insert()
        .await?;

        let event = json!({ "job_id": job.id, "job_code": job.job_code, "source": "whatsapp", "customer_name": job.customer_name });
        emit_erp_event_in_tx(tx, "erp:printer", "job_ingested", &event).await?;

        let notice_title = if confirmed_by_customer {
            format!("Cetak WA Otomatis: {}", job.job_code)
        } else {
            format!("Dokumen Print Baru via WA: {}", job.job_code)
        };
        notify_printer_approvers_in_tx(
            tx,
            ApproverNotice {
                event_type: "print_job_received",
                title: &notice_title,
                body: &format!(
                    "{} mengirim \"{}\" ({} hal x {}, {}).",
                    job.customer_name.clone().or_else(|| job.customer_phone.clone()).unwrap_or_else(|| "Pelanggan".to_owned()),
                    job.file_name,
                    job.pages_to_print,
                    job.copies,
                    format_rupiah(job.total_price)
                ),
                exclude_auth_user_id: None,
                actor_employee_id: None,
                entity_id: &entity,
                payload: json!({ "job_id": job.id, "job_code": job.job_code }),
            },
        )
        .await?;

        Ok(Ingested::Created(job))
    })
    .await?;

    match outcome {
        Ingested::Duplicate(existing) => Ok(duplicate_response(&device, existing)),
        Ingested::Created(job) => {
            let signal = if job.status == "queued" {
                "wa_queued"
            } else {
                "wa_ingested"
            };
            touch_print_signal(signal, Some(device.id)).await;
            Ok((
                StatusCode::CREATED,
                Json(json!({ "job": job.to_json(), "deduplicated": false })),
            )
                .into_response())
        }
    }
}

/// `POST /api/print-agent/jobs/{id}/result`: what the bridge's printer did with the job it claimed.
pub async fn result(
    Authenticated(device): Authenticated<PrintDevice>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(job_id) = parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let status = match object.get("status").and_then(Value::as_str) {
        Some(status @ ("printed" | "failed")) => Some(status.to_owned()),
        _ => {
            field_errors.insert("status".into(), json!(["Expected printed or failed"]));
            None
        }
    };
    let ipp_job_id = optional_nullable_i32(object, "ipp_job_id", 0, i32::MAX as i64, &mut field_errors);
    let error_message = parse_optional_nullable_string(object, "error_message", 500, &mut field_errors);
    let _rendered_pages = optional_nullable_i32(object, "rendered_pages", 1, i32::MAX as i64, &mut field_errors);
    let dry_run = parse_optional_bool(object, "dry_run", &mut field_errors).unwrap_or(false);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let status = status.expect("validated");
    let printed = status == "printed";
    let outcome = db::transaction(async |tx| {
        let existing = db::query!(tx, "SELECT * FROM print_jobs WHERE id = {job_id} LIMIT 1 FOR UPDATE")
            .select_one_as::<PrintJob>()
            .await?;
        let Some(existing) = existing else {
            return Err(rejected(StatusCode::NOT_FOUND, "Print job tidak ditemukan."));
        };
        if existing.status != "printing" {
            return Err(rejected(
                StatusCode::CONFLICT,
                &format!("Print job tidak sedang dicetak (status saat ini: {}).", existing.status),
            ));
        }
        if existing.device_id != Some(device.id) {
            return Err(rejected(StatusCode::FORBIDDEN, "Print job sedang dipegang oleh perangkat bridge lain."));
        }

        let now = laravel::now().timestamp();
        let ipp_job_id = ipp_job_id.unwrap_or(existing.ipp_job_id);
        let error_message = if printed {
            None
        } else {
            Some(error_message.filter(|message| !message.is_empty()).unwrap_or_else(|| DEFAULT_FAILURE.to_owned()))
        };
        let mut job = db::query!(
            tx,
            "UPDATE print_jobs
             SET status = {status}, device_id = {device.id}, ipp_job_id = {ipp_job_id}, error_message = {error_message},
                 printed_at = CASE WHEN {printed} THEN {now} ELSE printed_at END, updated_at = {now}
             WHERE id = {job_id}
             RETURNING *"
        )
        .update_returning_as::<PrintJob>()
        .await?
        .expect("a locked job updates");

        let mut transaction = None;
        let mut finance_error: Option<String> = None;
        if !dry_run {
            if let Some(account_id) =
                job.finance_account_id
                    .filter(|_| printed && job.finance_transaction_id.is_none() && job.total_price > 0)
            {
                match post_print_job_finance_in_tx(tx, job.id, account_id, job.approved_by.or(job.created_by), "system")
                    .await?
                {
                    Ok(posted) => {
                        transaction = Some(posted.transaction);
                        job = posted.job;
                    }
                    Err((_status, message)) => {
                        tracing::warn!(job_id = %job.id, %message, "[print] Auto-post finance gagal setelah cetak; status printed tetap disimpan");
                        finance_error = Some(message);
                    }
                }
            }

            enqueue_wa_outbox_in_tx(tx, &job, if printed { "printed" } else { "failed" }).await?;
        }

        let entity = job.id.to_string();
        let before = json!({ "status": existing.status });
        let after = json!({
            "status": job.status,
            "ipp_job_id": job.ipp_job_id,
            "dry_run": dry_run,
            "error_message": job.error_message,
            "finance_transaction_id": job.finance_transaction_id,
            "finance_error": finance_error,
        });
        let action = if printed { "complete_job_printed" } else { "complete_job_failed" };
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES (NULL, 'system', 'printer', {action}, {entity}, {before}, {after})"
        )
        .insert()
        .await?;

        let event = json!({ "job_id": job.id, "job_code": job.job_code, "status": job.status, "total_price": job.total_price.to_string() });
        let event_type = if printed { "job_printed" } else { "job_failed" };
        emit_erp_event_in_tx(tx, "erp:printer", event_type, &event).await?;

        if let Some(recipient) = approver_to_notify(tx, job.approved_by).await? {
            let (title, body) = if printed {
                (format!("Cetak Selesai: {}", job.job_code), format!("{} selesai dicetak ({} hal x {}).", job.file_name, job.pages_to_print, job.copies))
            } else {
                let reason = job.error_message.clone().filter(|reason| !reason.is_empty()).unwrap_or_else(|| "Cek printer Wi-Fi".to_owned());
                (format!("Cetak Gagal: {}", job.job_code), format!("{} gagal: {reason}.", job.file_name))
            };
            let notice_type = if printed { "print_job_printed" } else { "print_job_failed" };
            let event_payload = json!({ "job_id": job.id, "job_code": job.job_code });
            db::query!(
                tx,
                "INSERT INTO notifications (recipient_auth_user_id, actor_employee_id, module, event_type, title, body, entity_id, payload)
                 VALUES ({recipient}, NULL, 'printer', {notice_type}, {title}, {body}, {entity}, {event_payload})"
            )
            .insert()
            .await?;
        }

        Ok((job, transaction, finance_error))
    })
    .await;

    let (job, transaction, finance_error) = match outcome {
        Ok(outcome) => outcome,
        Err(error) if error.type_name() == std::any::type_name::<Rejected>() => {
            let message = error.chain().next().map(|cause| cause.to_string()).unwrap_or_default();
            return Ok((error.status(), Json(json!({ "error": message }))).into_response());
        }
        Err(error) => return Err(error),
    };

    Ok(Json(json!({
        "job": job.to_json(),
        "finance_transaction": transaction.map(|transaction| transaction.to_json()),
        "finance_error": finance_error,
    }))
    .into_response())
}

/// Stops the surrounding transaction with an HTTP error, so that every write in it is rolled back.
fn rejected(status: StatusCode, message: &str) -> laravel::Error {
    laravel::Error::new(status, Rejected(message.to_owned()))
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Rejected(String);

async fn approver_to_notify(
    tx: &mut laravel::db::AnyTransaction<'_>,
    approver: Option<Uuid>,
) -> laravel::Result<Option<String>> {
    let Some(approver) = approver else { return Ok(None) };
    let recipient = db::query!(tx, "SELECT auth_user_id FROM employees WHERE id = {approver} LIMIT 1")
        .select_one()
        .await?
        .and_then(|row| row.try_get::<Option<String>>("auth_user_id").ok())
        .flatten()
        .filter(|recipient| !recipient.is_empty());

    Ok(recipient)
}

async fn job_by_message(wa_message_id: &str) -> laravel::Result<Option<PrintJob>> {
    db::query!("SELECT * FROM print_jobs WHERE wa_message_id = {wa_message_id} LIMIT 1")
        .select_one_as()
        .await
}

/// A job this message already produced, visible only to the bridge that ingested it.
fn duplicate_response(device: &PrintDevice, existing: PrintJob) -> Response {
    if existing.device_id != Some(device.id) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "Print job untuk pesan WhatsApp ini sudah ditangani perangkat bridge lain." })),
        )
            .into_response();
    }

    Json(json!({ "job": existing.to_json(), "deduplicated": true })).into_response()
}

/// An integer a client may also send as `null` to clear: the outer `None` means the field was absent.
fn optional_nullable_i32(
    object: &Map<String, Value>,
    key: &str,
    min: i64,
    max: i64,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<i32>> {
    match object.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => match value
            .as_i64()
            .filter(|value| *value >= min && *value <= max)
            .and_then(|value| i32::try_from(value).ok())
        {
            Some(value) => Some(Some(value)),
            None => {
                field_errors.insert(
                    key.into(),
                    json!([format!("Expected an integer between {min} and {max}")]),
                );
                None
            }
        },
    }
}

fn body_of(request: &Request) -> Value {
    serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null)
}

fn invalid(error: Value) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
}
