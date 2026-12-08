use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::agent_storage::delete_object_optional;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{invalid_job_id_response, job_not_found_response};
use crate::models::PrintJob;
use crate::models::print_device::parse_uuid;
use crate::models::print_job::is_safe_print_object_key;

/// `DELETE /api/print/jobs/{id}/file`: deletes the stored print file (best effort) and marks it deleted.
pub async fn destroy(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(job_id) = parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let Some(existing) = db::query!(tx, "SELECT * FROM print_jobs WHERE id = {job_id} LIMIT 1 FOR UPDATE")
            .select_one_as::<PrintJob>()
            .await?
        else {
            return Ok(None);
        };
        if existing.status == "queued" || existing.status == "printing" {
            return Ok(Some(Err(
                "File tidak dapat dihapus saat job sedang antre atau dicetak.",
            )));
        }

        let should_delete = existing.file_deleted_at.is_none() && is_safe_print_object_key(&existing.file_object_key);
        let next_deleted_at = existing.file_deleted_at.unwrap_or(now);
        let row = db::query!(
            tx,
            "UPDATE print_jobs
             SET file_deleted_at = {next_deleted_at},
                 updated_at = {now}
             WHERE id = {job_id}
             RETURNING *"
        )
        .update_returning_as::<PrintJob>()
        .await?
        .expect("updated job must be returned");

        let before_data: Option<Value> = None;
        let after_data = json!({
            "file_object_key": existing.file_object_key,
            "deleted": true,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'delete_job_file', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event = json!({
            "job_id": id,
            "job_code": existing.job_code,
        });
        emit_erp_event_in_tx(tx, "erp:printer", "job_file_deleted", &event).await?;

        Ok(Some(Ok((row, should_delete))))
    })
    .await?;

    match outcome {
        Some(Ok((job, should_delete))) => {
            if should_delete {
                delete_object_optional(&job.file_object_key).await;
            }
            Ok(Json(json!({ "job": job.to_json() })).into_response())
        }
        Some(Err(msg)) => Ok((StatusCode::CONFLICT, Json(json!({ "error": msg }))).into_response()),
        None => Ok(job_not_found_response()),
    }
}
