use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use super::rbac_employees::forbidden;
use crate::http::guards::AuthenticatedEmployee;

#[laravel::query]
pub struct WebsiteOrderQuery {
    pub limit: Option<String>,
    pub offset: Option<String>,
}

/// `GET /api/website-orders`: the newest orders from ekalliptus.com, for the Owner only.
pub async fn index(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Query(query): Query<WebsiteOrderQuery>,
) -> laravel::Result<Response> {
    if user.role.code != "owner" {
        return Ok(forbidden("Hanya role Owner yang dapat melihat pesanan website."));
    }

    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .map_or(30, |n| n.clamp(1, 100));
    let offset = query
        .offset
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0)
        .clamp(0, 100_000);

    // One row more than asked for tells whether another page follows.
    let fetch = limit + 1;
    let mut rows = db::query!(
        "SELECT id, customer_name, whatsapp, description, service_type, created_at
         FROM website_orders
         ORDER BY created_at DESC, id DESC
         LIMIT {fetch} OFFSET {offset}"
    )
    .select_as::<WebsiteOrderRow>()
    .await?;

    let has_more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);

    let mut response = (Json(json!({
        "orders": rows.iter().map(WebsiteOrderRow::to_json).collect::<Vec<_>>(),
        "has_more": has_more,
    })),)
        .into_response();
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().expect("valid cache-control header"));
    Ok(response)
}

/// An order as it is stored, without the id.
pub(super) struct WebsiteOrder {
    pub request_id: Option<String>,
    pub customer_name: String,
    pub whatsapp: String,
    pub description: String,
    pub service_type: String,
}

impl WebsiteOrder {
    fn to_json(&self) -> Value {
        json!({
            "request_id": self.request_id,
            "customer_name": self.customer_name,
            "whatsapp": self.whatsapp,
            "description": self.description,
            "service_type": self.service_type,
        })
    }

    fn same_details(&self, row: &WebsiteOrderRow) -> bool {
        self.customer_name == row.customer_name
            && self.whatsapp == row.whatsapp
            && self.description == row.description
            && self.service_type == row.service_type
    }
}

pub(super) enum Recorded {
    New(Uuid),
    Repeated(Uuid),
    Different,
}

/// Records the order, its audit entry, and a notification for every active Owner.
/// A `request_id` sent again is answered with the order it already made, unless its details changed.
pub(super) async fn record(order: &WebsiteOrder) -> laravel::Result<Recorded> {
    db::transaction(async |tx| {
        let request_id = order.request_id.as_deref();
        let (customer_name, whatsapp, description, service_type) = (
            &order.customer_name,
            &order.whatsapp,
            &order.description,
            &order.service_type,
        );

        let inserted = db::query!(
            tx,
            "INSERT INTO website_orders (request_id, customer_name, whatsapp, description, service_type)
             VALUES ({request_id}::uuid, {customer_name}, {whatsapp}, {description}, {service_type})
             ON CONFLICT (request_id) DO NOTHING
             RETURNING id"
        )
        .insert_returning_as::<Uuid>()
        .await?;

        let Some(id) = inserted else {
            let existing = db::query!(
                tx,
                "SELECT id, customer_name, whatsapp, description, service_type, created_at
                 FROM website_orders
                 WHERE request_id = {request_id}::uuid"
            )
            .select_one_as::<WebsiteOrderRow>()
            .await?;
            return Ok(match existing {
                Some(row) if order.same_details(&row) => Recorded::Repeated(row.id),
                _ => Recorded::Different,
            });
        };

        let entity_id = id.to_string();
        let after_data = order.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES (null, 'system', 'website_orders', 'create', {entity_id}, {after_data})"
        )
        .insert()
        .await?;

        // Contact details stay out of the notification: lock screens show its title and body.
        let title = "Pesanan baru dari website";
        let body = format!(
            "Seseorang mengirim pesanan {} lewat ekalliptus.com. Buka Pesanan Website untuk menghubunginya.",
            service_type_label(service_type)
        );
        let payload = json!({ "service_type": service_type });
        db::query!(
            tx,
            "INSERT INTO notifications (recipient_auth_user_id, module, event_type, title, body, entity_id, payload)
             SELECT e.auth_user_id, 'website_orders', 'website_order_created',
                    {title}, {body}, {entity_id}, {payload}
             FROM employees e
             JOIN roles r ON r.id = e.role_id
             WHERE r.code = 'owner' AND e.is_active AND e.auth_user_id IS NOT NULL"
        )
        .insert()
        .await?;

        Ok(Recorded::New(id))
    })
    .await
}

fn service_type_label(service_type: &str) -> &'static str {
    match service_type {
        "mobile" => "Aplikasi Mobile",
        "maintenance" => "Maintenance",
        _ => "Website",
    }
}

#[derive(db::FromRow)]
pub(super) struct WebsiteOrderRow {
    id: Uuid,
    customer_name: String,
    whatsapp: String,
    description: String,
    service_type: String,
    created_at: Timestamp,
}

impl WebsiteOrderRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "customer_name": self.customer_name,
            "whatsapp": self.whatsapp,
            "description": self.description,
            "service_type": self.service_type,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}
