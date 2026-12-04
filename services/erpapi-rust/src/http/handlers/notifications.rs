use laravel::db;
use laravel::http::{Method, Next, Request, middleware};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use super::print_jobs::parse_required_string;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::parse_required_enum;
use crate::actions::notifications::{dispatch_pending, is_fcm_configured};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

const PLATFORMS: [&str; 2] = ["web", "flutter"];

/// Dispatches newly created notifications to FCM after successful write requests.
#[middleware]
pub async fn dispatch_after_mutation(request: Request, next: Next) -> Response {
    let should_dispatch = !matches!(request.method(), &Method::GET | &Method::HEAD | &Method::OPTIONS);
    let response = next.run(request).await;
    if should_dispatch && response.status().as_u16() < 400 && is_fcm_configured() {
        let _ = dispatch_pending().await;
    }
    response
}

/// `POST /api/notifications/tokens`: registers or rebinds an FCM push token for the signed-in user.
pub async fn register_token(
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
    let token = parse_required_string(object, "token", 32, 4096, &mut field_errors);
    let platform = parse_required_enum(object, "platform", &PLATFORMS, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let (token, platform) = (token.expect("validated"), platform.expect("validated"));
    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");
    let now = laravel::now().timestamp();

    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform, created_at, updated_at)
         VALUES ({auth_user_id}, {token}, {platform}, {now}, {now})
         ON CONFLICT (token) DO UPDATE
         SET auth_user_id = EXCLUDED.auth_user_id,
             platform = EXCLUDED.platform,
             updated_at = EXCLUDED.updated_at"
    )
    .insert()
    .await?;

    Ok(Json(json!({ "registered": true })).into_response())
}

/// `POST /api/notifications/tokens/unregister`: removes one push token owned by the signed-in user.
pub async fn unregister_token(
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
    let token = parse_required_string(object, "token", 32, 4096, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let token = token.expect("validated");
    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");

    let deleted = db::query!("DELETE FROM device_tokens WHERE token = {token} AND auth_user_id = {auth_user_id}")
        .delete()
        .await?;

    Ok(Json(json!({ "unregistered": deleted })).into_response())
}

#[laravel::query]
pub struct NotificationQuery {
    pub limit: Option<String>,
}

/// `GET /api/notifications`: returns the caller's newest notifications and total unread count.
pub async fn index(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Query(query): Query<NotificationQuery>,
) -> laravel::Result<Json<Value>> {
    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");
    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .map_or(30, |n| n.clamp(1, 50));

    let rows = db::query!(
        "SELECT id, recipient_auth_user_id, actor_employee_id, module, event_type,
                title, body, entity_id, payload, pushed_at, read_at, created_at
         FROM notifications
         WHERE recipient_auth_user_id = {auth_user_id}
         ORDER BY created_at DESC
         LIMIT {limit}"
    )
    .select_as::<NotificationRow>()
    .await?;

    let unread = db::query!(
        "SELECT count(*)::int FROM notifications WHERE recipient_auth_user_id = {auth_user_id} AND read_at IS NULL"
    )
    .scalar::<i32>()
    .await?
    .unwrap_or(0);

    Ok(Json(json!({
        "notifications": rows.iter().map(NotificationRow::to_json).collect::<Vec<_>>(),
        "unread": unread,
    })))
}

/// `GET /api/notifications/unread-count`: returns the caller's unread notification count.
pub async fn unread_count(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Json<Value>> {
    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");
    let unread = db::query!(
        "SELECT count(*)::int FROM notifications WHERE recipient_auth_user_id = {auth_user_id} AND read_at IS NULL"
    )
    .scalar::<i32>()
    .await?
    .unwrap_or(0);

    Ok(Json(json!({ "unread": unread })))
}

/// `POST /api/notifications/read-all`: marks all unread notifications for the caller as read.
pub async fn read_all(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Json<Value>> {
    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");
    let now = laravel::now().timestamp();
    let marked = db::query!(
        "UPDATE notifications
         SET read_at = {now}
         WHERE recipient_auth_user_id = {auth_user_id} AND read_at IS NULL"
    )
    .update()
    .await?;

    Ok(Json(json!({ "marked": marked })))
}

/// `POST /api/notifications/{id}/read`: marks a single notification owned by the caller as read.
pub async fn mark_read(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(notification_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid notification id UUID.")));
    };

    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");
    let now = laravel::now().timestamp();
    let marked = db::query!(
        "UPDATE notifications
         SET read_at = {now}
         WHERE id = {notification_id} AND recipient_auth_user_id = {auth_user_id}"
    )
    .update()
    .await?;

    if marked == 0 {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Notification not found." })),
        )
            .into_response());
    }

    Ok(Json(json!({ "marked": marked })).into_response())
}

#[derive(db::FromRow)]
struct NotificationRow {
    id: Uuid,
    recipient_auth_user_id: String,
    actor_employee_id: Option<Uuid>,
    module: String,
    event_type: String,
    title: String,
    body: String,
    entity_id: Option<String>,
    #[db(json)]
    payload: Option<Value>,
    pushed_at: Option<Timestamp>,
    read_at: Option<Timestamp>,
    created_at: Timestamp,
}

impl NotificationRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "recipient_auth_user_id": self.recipient_auth_user_id,
            "actor_employee_id": self.actor_employee_id,
            "module": self.module,
            "event_type": self.event_type,
            "title": self.title,
            "body": self.body,
            "entity_id": self.entity_id,
            "payload": self.payload,
            "pushed_at": self.pushed_at.map(|ts| format!("{ts:.3}")),
            "read_at": self.read_at.map(|ts| format!("{ts:.3}")),
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}
