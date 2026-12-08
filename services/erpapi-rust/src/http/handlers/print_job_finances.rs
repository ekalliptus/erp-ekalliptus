use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use crate::actions::print_jobs::post_print_job_finance_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::invalid_job_id_response;
use crate::models::print_device::parse_uuid;

/// `POST /api/print/jobs/{id}/post-finance`: records a printed job's income into finance_transactions.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(job_id) = parse_uuid(&id) else {
        return Ok(invalid_job_id_response());
    };

    let can_post = user.role.code == "owner"
        || user.permissions.contains("finance:create")
        || user.permissions.contains("finance:approve");
    if !can_post {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Forbidden: memerlukan izin finance:create atau finance:approve." })),
        )
            .into_response());
    }

    let account_id = match read_finance_account_id(&request) {
        Ok(account_id) => account_id,
        Err(error) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()),
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let result =
        db::transaction(async |tx| post_print_job_finance_in_tx(tx, job_id, account_id, Some(actor), platform).await)
            .await?;

    match result {
        Ok(outcome) => Ok(Json(json!({
            "job": outcome.job.to_json(),
            "finance_transaction": outcome.transaction.to_json(),
            "account_balance": outcome.account_balance.to_string(),
        }))
        .into_response()),
        Err((status, msg)) => Ok((status, Json(json!({ "error": msg }))).into_response()),
    }
}

fn read_finance_account_id(request: &Request) -> Result<Uuid, Value> {
    let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
    let Some(object) = body.as_object() else {
        return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
    };

    match object
        .get("finance_account_id")
        .and_then(Value::as_str)
        .and_then(parse_uuid)
    {
        Some(account_id) => Ok(account_id),
        None => {
            let mut field_errors = Map::new();
            field_errors.insert("finance_account_id".into(), json!(["Expected valid UUID"]));
            Err(json!({ "formErrors": [], "fieldErrors": field_errors }))
        }
    }
}
