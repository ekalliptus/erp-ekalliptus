use laravel::db;
use laravel::prelude::*;
use laravel::{http::Request, str::Uuid};
use serde_json::{Value, json};

use super::agent_storage::touch_print_signal;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{invalid_job_id_response, job_not_found_response};
use crate::models::PrintJob;
use crate::models::print_device::parse_uuid;

/// `POST /api/print/jobs/{id}/reprint`: requeues a printed, failed, or stuck printing job whose file still exists.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(job_id) = parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |b| b)).unwrap_or(Value::Null);
    let requested_device_id: Option<Uuid> = match body.get("device_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => match parse_uuid(raw.trim()) {
            Some(uid) => Some(uid),
            None => {
                return Ok((
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "device_id tidak valid." })),
                )
                    .into_response());
            }
        },
        Some(_) => {
            return Ok((
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "device_id harus berupa UUID valid." })),
            )
                .into_response());
        }
    };

    if let Some(dev_id) = requested_device_id {
        let active = db::query!("SELECT is_active FROM print_devices WHERE id = {dev_id} LIMIT 1")
            .scalar::<bool>()
            .await?;
        if active != Some(true) {
            return Ok((
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Perangkat bridge tujuan tidak ditemukan atau nonaktif." })),
            )
                .into_response());
        }
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let Some(existing) = db::query!(tx, "SELECT * FROM print_jobs WHERE id = {job_id} FOR UPDATE")
            .select_one_as::<PrintJob>()
            .await?
        else {
            return Ok(Err(ReprintError::NotFound));
        };

        if existing.status != "printed" && existing.status != "failed" && existing.status != "printing" {
            return Ok(Err(ReprintError::BadRequest(
                "Hanya job printed, failed, atau printing macet yang dapat dicetak ulang.".to_owned(),
            )));
        }
        if existing.file_deleted_at.is_some() {
            return Ok(Err(ReprintError::BadRequest(
                "File dokumen sudah dihapus sehingga tidak bisa dicetak ulang.".to_owned(),
            )));
        }

        let next_device_id = requested_device_id.or(existing.device_id);
        let row = db::query!(
            tx,
            "UPDATE print_jobs
             SET status = 'queued',
                 device_id = {next_device_id},
                 error_message = NULL,
                 updated_at = {now}
             WHERE id = {job_id}
             RETURNING *"
        )
        .update_returning_as::<PrintJob>()
        .await?
        .expect("reprinted job must be returned");

        let before_data = json!({ "status": existing.status, "device_id": existing.device_id });
        let after_data = json!({ "status": row.status, "device_id": row.device_id });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'reprint_job', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "job_id": row.id,
            "job_code": row.job_code,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "job_requeued", &event).await?;

        Ok(Ok(row))
    })
    .await?;

    match outcome {
        Ok(job) => {
            touch_print_signal("job_requeued", job.device_id).await;
            Ok(Json(json!({ "job": job.to_json() })).into_response())
        }
        Err(ReprintError::NotFound) => Ok(job_not_found_response()),
        Err(ReprintError::BadRequest(msg)) => {
            Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response())
        }
    }
}

enum ReprintError {
    NotFound,
    BadRequest(String),
}
