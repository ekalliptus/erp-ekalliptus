use laravel::config::cors::{Allowed, Cors};
use laravel::db;
use laravel::http::Request;
use laravel::http::sse::{Event, EventStream};
use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};

use super::payroll_runs::can_view_all;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::parse_required_enum;
use crate::actions::realtime::{RealtimeErpEvent, RealtimeHub};
use crate::http::guards::{AuthenticatedEmployee, SseTicketStore};

const ALLOWED_FEEDS: [&str; 10] = [
    "erp:finance",
    "erp:inventory",
    "erp:attendance",
    "erp:printer",
    "erp:blog",
    "erp:portfolio",
    "finance_accounts",
    "finance_transactions",
    "inventory_stocks",
    "attendances",
];

const ALLOWED_CHANNELS: [&str; 6] = [
    "erp:finance",
    "erp:inventory",
    "erp:attendance",
    "erp:printer",
    "erp:blog",
    "erp:portfolio",
];

#[laravel::query]
pub struct RealtimeEventsQuery {
    pub channel: Option<String>,
    pub after_id: Option<String>,
}

/// `POST /api/realtime/seal`: authorizes feed subscription and resolves its canonical SSE channel.
pub async fn seal(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = serde_json::Map::new();
    let feed = parse_required_enum(object, "feed", &ALLOWED_FEEDS, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let feed = feed.expect("validated");

    let (required_module, channel) = match feed.as_str() {
        "erp:finance" | "finance_accounts" | "finance_transactions" => ("finance", "erp:finance"),
        "erp:inventory" | "inventory_stocks" => ("inventory", "erp:inventory"),
        "erp:printer" => ("printer", "erp:printer"),
        "erp:blog" => ("blog", "erp:blog"),
        "erp:portfolio" => ("portfolio", "erp:portfolio"),
        _ => ("attendance", "erp:attendance"),
    };

    let permission = format!("{required_module}:view");
    if !user.permissions.contains(&permission) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": format!("Forbidden: {permission} required.") })),
        )
            .into_response());
    }

    let auth_user_id = user.employee.auth_user_id.as_deref().unwrap_or("");
    let store = laravel::resolve::<SseTicketStore>().await?;
    let ticket = store.issue(auth_user_id, channel);

    Ok(Json(json!({
        "mode": "sse",
        "channel": channel,
        "stream_path": "/api/realtime/events",
        "ticket": ticket,
        "expires_in": 60,
    }))
    .into_response())
}

/// `GET /api/realtime/events`: streams SSE initial state, optional `after_id` replay, and live `pg_notify` updates.
pub async fn events(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Query(query): Query<RealtimeEventsQuery>,
    request: Request,
) -> laravel::Result<Response> {
    let channel = query
        .channel
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("erp:finance");
    if !ALLOWED_CHANNELS.contains(&channel) {
        return Ok(invalid(json!("Invalid channel.")));
    }

    let required_module = match channel {
        "erp:finance" => "finance",
        "erp:inventory" => "inventory",
        "erp:printer" => "printer",
        "erp:blog" => "blog",
        "erp:portfolio" => "portfolio",
        _ => "attendance",
    };
    let permission = format!("{required_module}:view");
    if !user.permissions.contains(&permission) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": format!("Forbidden: {permission} required.") })),
        )
            .into_response());
    }

    let scoped_employee_id =
        (channel == "erp:attendance" && !can_view_all(&user.role.code)).then(|| user.employee.id.to_string());

    let hub = laravel::resolve::<RealtimeHub>().await?;
    hub.ensure_listening().await;
    let mut sub = hub.subscribe();

    let raw_after_id = query.after_id.as_deref().map(str::trim).unwrap_or("");
    let parsed_after_id = (!raw_after_id.is_empty() && raw_after_id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| raw_after_id.parse::<i64>().ok())
        .flatten();

    let (initial_after_id, replay_missed) = match parsed_after_id {
        Some(after_id) => (after_id, true),
        None => {
            let max_id = db::query!(
                "SELECT coalesce(max(id), 0)::bigint
                 FROM erp_events
                 WHERE channel = {channel}"
            )
            .scalar::<i64>()
            .await?
            .unwrap_or(0);
            (max_id, false)
        }
    };

    let replayed_events = if replay_missed {
        let scope_ref = scoped_employee_id.as_deref();
        db::query!(
            "SELECT id, channel, event_type, payload, created_at
             FROM erp_events
             WHERE channel = {channel}
               AND id > {initial_after_id}
               AND ({scope_ref}::text IS NULL OR payload->>'employee_id' = {scope_ref}::text)
             ORDER BY id ASC
             LIMIT 50"
        )
        .select_as::<StoredErpEventRow>()
        .await?
        .into_iter()
        .map(StoredErpEventRow::into_pair)
        .collect()
    } else {
        Vec::new()
    };

    let allow_origin = resolve_sse_allow_origin(&request);
    let channel_owned = channel.to_owned();

    let stream = EventStream::channel(async move |sender| {
        sender
            .send(Event::new(
                "connected",
                Json(json!({
                    "channel": channel_owned,
                    "after_id": initial_after_id.to_string(),
                })),
            ))
            .await?;

        let mut last_id = initial_after_id;
        for (row_id, ev) in replayed_events {
            last_id = row_id;
            let ev_id = ev.id.clone();
            sender.send(Event::message(Json(ev)).id(ev_id)).await?;
        }

        while let Some(ev) = sub.recv().await {
            if ev.channel != channel_owned {
                continue;
            }
            if let Some(emp_id) = scoped_employee_id.as_deref()
                && ev.payload.get("employee_id").and_then(Value::as_str) != Some(emp_id)
            {
                continue;
            }
            if let Ok(ev_id) = ev.id.parse::<i64>() {
                if ev_id <= last_id {
                    continue;
                }
                last_id = ev_id;
            }
            let ev_id = ev.id.clone();
            sender.send(Event::message(Json(ev)).id(ev_id)).await?;
        }

        Ok(())
    })
    .without_end_event()
    .keep_alive(25.seconds())
    .with_header("cache-control", "no-cache, no-transform")
    .with_header("access-control-allow-origin", allow_origin)
    .with_header("vary", "Origin");

    Ok(stream.into_response())
}

#[derive(db::FromRow)]
struct StoredErpEventRow {
    id: i64,
    channel: String,
    event_type: String,
    #[db(json)]
    payload: Value,
    created_at: Timestamp,
}

impl StoredErpEventRow {
    fn into_pair(self) -> (i64, RealtimeErpEvent) {
        let ev = RealtimeErpEvent {
            id: self.id.to_string(),
            channel: self.channel,
            event_type: self.event_type,
            payload: self.payload,
            created_at: format!("{:.3}", self.created_at),
        };
        (self.id, ev)
    }
}

fn resolve_sse_allow_origin(request: &Request) -> String {
    let config = laravel::config();
    let cors = config.section::<Cors>();
    let req_origin = request.header("origin").map(str::trim).filter(|s| !s.is_empty());

    let allowed: Vec<String> = match &cors.origins {
        Allowed::Only(values) => values
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(str::to_owned)
            .collect(),
        Allowed::Any => Vec::new(),
    };

    if let Some(origin) = req_origin
        && allowed.iter().any(|item| item == origin)
    {
        return origin.to_owned();
    }

    allowed
        .into_iter()
        .next()
        .unwrap_or_else(|| "https://my.ekalliptus.com".to_owned())
}
