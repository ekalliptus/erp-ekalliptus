use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::{Timestamp, ToSpan};
use serde::Serialize;
use serde_json::{Value, json};

use super::agent_storage;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::models::print_device::parse_uuid;
use crate::models::{PrintDevice, PrintJob};

#[derive(db::FromRow)]
struct CandidateJobRow {
    id: Uuid,
    device_id: Option<Uuid>,
}

/// Gives the bridge the next queued job it may print, or nothing.
/// Releases stale printing jobs after 10 minutes, commits the DB claim before calling external storage,
/// rolls back the job cleanly if download signing fails, and emits audit/events once URL signing succeeds.
pub(super) async fn claim(device_id: Uuid) -> laravel::Result<(Option<PrintJob>, Option<String>)> {
    let claimed = db::transaction(async |tx| {
        let now_dt = laravel::now();
        let now = now_dt.timestamp();
        let stale_cutoff = now_dt.minus(10.minutes()).timestamp();
        db::query!(
            tx,
            "UPDATE print_jobs
             SET status = 'failed',
                 error_message = 'Timeout mencetak: bridge tidak mengirim hasil dalam 10 menit.',
                 updated_at = {now}
             WHERE status = 'printing' AND updated_at < {stale_cutoff}"
        )
        .update()
        .await?;

        let Some(candidate) = db::query!(
            tx,
            "SELECT id, device_id FROM print_jobs
             WHERE status = 'queued' AND (device_id IS NULL OR device_id = {device_id})
             ORDER BY created_at, id
             LIMIT 1
             FOR UPDATE SKIP LOCKED"
        )
        .select_one_as::<CandidateJobRow>()
        .await?
        else {
            return Ok(None);
        };

        let job = db::query!(
            tx,
            "UPDATE print_jobs
             SET status = 'printing', device_id = {device_id}, updated_at = {now}
             WHERE id = {candidate.id}
             RETURNING *"
        )
        .update_returning_as::<PrintJob>()
        .await?;
        let Some(job) = job else { return Ok(None) };

        Ok(Some((job, candidate.device_id)))
    })
    .await?;

    let Some((job, prev_device_id)) = claimed else {
        return Ok((None, None));
    };

    let download_url = match agent_storage::download(&job.file_object_key).await {
        Ok(download_url) => download_url,
        Err(err) => {
            let revert_now = laravel::now().timestamp();
            let _ = db::query!(
                "UPDATE print_jobs
                 SET status = 'queued', device_id = {prev_device_id}, updated_at = {revert_now}
                 WHERE id = {job.id} AND status = 'printing'"
            )
            .update()
            .await;
            return Err(err);
        }
    };

    db::transaction(async |tx| {
        let entity = job.id.to_string();
        let before = json!({ "status": "queued" });
        let after = json!({ "status": "printing", "device_id": device_id });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES (NULL, 'system', 'printer', 'claim_job', {entity}, {before}, {after})"
        )
        .insert()
        .await?;
        let event = json!({ "job_id": job.id, "job_code": job.job_code, "device_id": device_id });
        emit_erp_event_in_tx(tx, "erp:printer", "job_claimed", &event).await?;
        Ok(())
    })
    .await?;

    Ok((Some(job), Some(download_url)))
}

/// `POST /api/print-agent/jobs/claim-next`.
pub async fn claim_next(Authenticated(device): Authenticated<PrintDevice>) -> laravel::Result<Json<Value>> {
    // The bridge also asks for work directly; the same rule applies while maintenance runs.
    let (job, download_url) = if super::print_maintenance::has_active_run(device.id).await? {
        (None, None)
    } else {
        claim(device.id).await?
    };

    Ok(Json(
        json!({ "job": job.as_ref().map(PrintJob::to_json), "download_url": download_url }),
    ))
}

#[derive(db::FromRow, Serialize)]
struct OutboxMessage {
    id: Uuid,
    job_id: Option<Uuid>,
    device_id: Option<Uuid>,
    wa_chat_id: String,
    kind: String,
    message_text: String,
    status: String,
    attempt_count: i32,
    last_error: Option<String>,
    sent_at: Option<Timestamp>,
    created_at: Timestamp,
}

impl OutboxMessage {
    fn to_json(&self) -> Value {
        let mut value = json!(self);
        value["sent_at"] = json!(self.sent_at.map(|at| format!("{at:.3}")));
        value["created_at"] = json!(format!("{:.3}", self.created_at));
        value
    }
}

/// WhatsApp replies waiting for this bridge, oldest first, while they still have attempts left.
pub(super) async fn pending(device_id: Uuid) -> laravel::Result<Vec<Value>> {
    let rows = db::transaction(async |tx| {
        db::query!(
            tx,
            "SELECT * FROM print_wa_outbox
             WHERE status = 'pending' AND attempt_count < 5 AND (device_id = {device_id} OR device_id IS NULL)
             ORDER BY created_at, id
             LIMIT 20
             FOR UPDATE SKIP LOCKED"
        )
        .select_as::<OutboxMessage>()
        .await
    })
    .await?;

    Ok(rows.iter().map(OutboxMessage::to_json).collect())
}

/// `GET /api/print-agent/wa-outbox/pending`.
pub async fn pending_outbox(Authenticated(device): Authenticated<PrintDevice>) -> laravel::Result<Json<Value>> {
    Ok(Json(json!({ "messages": pending(device.id).await? })))
}

/// `PATCH`-like `POST /api/print-agent/wa-outbox/{id}/ack`: counts one delivery attempt for a reply.
pub async fn ack(
    Authenticated(device): Authenticated<PrintDevice>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(id) = parse_uuid(&id) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "ID pesan outbox tidak valid." })),
        )
            .into_response());
    };

    let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
    let mut field_errors = serde_json::Map::new();
    let sent = match body["status"].as_str() {
        Some("sent") => true,
        Some("failed") => false,
        _ => {
            field_errors.insert("status".into(), json!(["Expected sent or failed"]));
            false
        }
    };
    let error = match body.get("error_message") {
        None | Some(Value::Null) => None,
        Some(Value::String(message)) if message.trim().chars().count() <= 500 => Some(message.trim().to_owned()),
        Some(_) => {
            field_errors.insert(
                "error_message".into(),
                json!(["Expected a string of at most 500 characters"]),
            );
            None
        }
    };
    if !field_errors.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "formErrors": [], "fieldErrors": field_errors } })),
        )
            .into_response());
    }

    let last_error = error.unwrap_or("Gagal mengirim pesan WhatsApp".to_owned());
    let now = laravel::now().timestamp();
    let message = db::transaction(async |tx| {
        let visible = db::query!(
            tx,
            "SELECT id FROM print_wa_outbox WHERE id = {id} AND (device_id IS NULL OR device_id = {device.id}) FOR UPDATE"
        )
        .select_one()
        .await?;
        if visible.is_none() {
            return Ok(None);
        }

        db::query!(
            tx,
            "UPDATE print_wa_outbox
             SET attempt_count = attempt_count + 1,
                 status = CASE WHEN {sent} THEN 'sent' WHEN attempt_count >= 4 THEN 'failed' ELSE 'pending' END,
                 sent_at = CASE WHEN {sent} THEN {now} ELSE sent_at END,
                 last_error = CASE WHEN {sent} THEN NULL ELSE {last_error} END
             WHERE id = {id}
             RETURNING *"
        )
        .update_returning_as::<OutboxMessage>()
        .await
    })
    .await?;

    Ok(match message {
        Some(message) => Json(json!({ "message": message.to_json() })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Pesan outbox tidak ditemukan." })),
        )
            .into_response(),
    })
}
