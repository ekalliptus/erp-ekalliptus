use laravel::prelude::*;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::{delete_object_optional, touch_print_signal};
use crate::actions::print_jobs::enqueue_wa_outbox_in_tx;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{invalid_job_id_response, job_not_found_response, parse_required_string};
use crate::models::PrintJob;
use crate::models::print_device::parse_uuid;
use crate::models::print_job::is_safe_print_object_key;

/// `POST /api/print/jobs/{id}/reject`: rejects a pending or queued job and queues WA notice.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(job_id) = parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let reason = match read_reason(&request) {
        Ok(reason) => reason,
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
            return Ok(Err(RejectError::NotFound));
        };

        if existing.status != "pending_approval" && existing.status != "queued" && existing.status != "printing" {
            return Ok(Err(RejectError::BadRequest(format!(
                "Job {} tidak dapat ditolak dari status {}.",
                existing.job_code, existing.status
            ))));
        }

        let delete_key = (existing.file_deleted_at.is_none() && is_safe_print_object_key(&existing.file_object_key))
            .then(|| existing.file_object_key.clone());
        let next_file_deleted_at = if delete_key.is_some() {
            Some(now)
        } else {
            existing.file_deleted_at
        };

        let row = db::query!(
            tx,
            "UPDATE print_jobs
             SET status = 'rejected',
                 reject_reason = {reason},
                 file_deleted_at = {next_file_deleted_at},
                 updated_at = {now}
             WHERE id = {job_id}
             RETURNING *"
        )
        .update_returning_as::<PrintJob>()
        .await?
        .expect("rejected job must be returned");

        enqueue_wa_outbox_in_tx(tx, &row, "rejected").await?;

        let before_data = json!({ "status": existing.status });
        let after_data = json!({
            "status": row.status,
            "reject_reason": row.reject_reason,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'reject_job', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "job_id": row.id,
            "job_code": row.job_code,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "job_rejected", &event).await?;

        Ok(Ok((row, delete_key)))
    })
    .await?;

    match outcome {
        Ok((job, delete_key)) => {
            if let Some(key) = delete_key {
                delete_object_optional(&key).await;
            }
            touch_print_signal("job_rejected", job.device_id).await;
            Ok(Json(json!({ "job": job.to_json() })).into_response())
        }
        Err(RejectError::NotFound) => Ok(job_not_found_response()),
        Err(RejectError::BadRequest(msg)) => {
            Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response())
        }
    }
}

enum RejectError {
    NotFound,
    BadRequest(String),
}

fn read_reason(request: &Request) -> Result<String, Value> {
    let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
    let Some(object) = body.as_object() else {
        return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
    };

    let mut field_errors = Map::new();
    let reason = parse_required_string(object, "reason", 2, 400, &mut field_errors);
    if !field_errors.is_empty() {
        return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
    }

    Ok(reason.expect("checked"))
}
