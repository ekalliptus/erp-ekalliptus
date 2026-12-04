use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;

const PAPER_SIZES: [&str; 7] = ["a4", "f4", "legal", "letter", "a5", "4x6", "5x7"];
const COLOR_MODES: [&str; 2] = ["color", "mono"];

#[derive(db::FromRow)]
struct Price {
    id: Uuid,
    paper_size: String,
    color_mode: String,
    price_per_page: String,
    duplex_discount_per_page: String,
    currency: String,
    is_active: bool,
    updated_by: Option<Uuid>,
    updated_at: Timestamp,
}

impl Price {
    /// The rule as clients receive it, with rupiah as strings so no digit is lost.
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "paper_size": self.paper_size,
            "color_mode": self.color_mode,
            "price_per_page": self.price_per_page,
            "duplex_discount_per_page": self.duplex_discount_per_page,
            "currency": self.currency,
            "is_active": self.is_active,
            "updated_by": self.updated_by,
            "updated_at": format!("{:.3}", self.updated_at),
        })
    }
}

/// `GET /api/print/pricing`: every price rule, by paper size then color mode.
pub async fn index() -> laravel::Result<Json<Value>> {
    let rules = db::query!("SELECT id, paper_size, color_mode, price_per_page::text AS price_per_page, duplex_discount_per_page::text AS duplex_discount_per_page, currency, is_active, updated_by, updated_at FROM print_pricing_rules ORDER BY paper_size, color_mode")
        .select_as::<Price>()
        .await?;

    Ok(Json(
        json!({ "pricing_rules": rules.iter().map(Price::to_json).collect::<Vec<_>>() }),
    ))
}

/// `PUT /api/print/pricing`: sets the price of one paper size and color mode, recording who changed it from what.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match PriceInput::read(&request) {
        Ok(input) => input,
        Err(error) => {
            return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response());
        }
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let saved = db::transaction(async |tx| {
        let before = rule(tx, &input.paper_size, &input.color_mode).await?;
        let before = before.as_ref().map(Price::to_json);

        db::query!(
            tx,
            "INSERT INTO print_pricing_rules (paper_size, color_mode, price_per_page, duplex_discount_per_page, is_active, currency, updated_by, updated_at)
             VALUES ({input.paper_size}, {input.color_mode}, {input.price_per_page}, {input.duplex_discount_per_page}, {input.is_active}, 'IDR', {actor}, now())
             ON CONFLICT (paper_size, color_mode) DO UPDATE SET
                price_per_page = excluded.price_per_page,
                duplex_discount_per_page = excluded.duplex_discount_per_page,
                is_active = excluded.is_active,
                updated_by = excluded.updated_by,
                updated_at = now()"
        )
        .insert()
        .await?;

        let saved = rule(tx, &input.paper_size, &input.color_mode)
            .await?
            .expect("the price rule was just written")
            .to_json();
        let entity = saved["id"].as_str().expect("a saved rule has an id");
        let event = json!({
            "paper_size": input.paper_size,
            "color_mode": input.color_mode,
            "price_per_page": input.price_per_page.to_string(),
        });

        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'printer', 'update_pricing_rule', {entity}, {before}, {saved})"
        )
        .insert()
        .await?;

        emit_erp_event_in_tx(tx, "erp:printer", "pricing_updated", &event).await?;

        Ok(saved)
    })
    .await?;

    Ok(Json(json!({ "pricing_rule": saved })).into_response())
}

async fn rule(
    tx: &mut laravel::db::AnyTransaction<'_>,
    paper_size: &str,
    color_mode: &str,
) -> laravel::Result<Option<Price>> {
    db::query!(
        tx,
        "SELECT id, paper_size, color_mode, price_per_page::text AS price_per_page, duplex_discount_per_page::text AS duplex_discount_per_page, currency, is_active, updated_by, updated_at FROM print_pricing_rules WHERE paper_size = {paper_size} AND color_mode = {color_mode} LIMIT 1"
    )
    .select_one_as()
    .await
}

struct PriceInput {
    paper_size: String,
    color_mode: String,
    price_per_page: i64,
    duplex_discount_per_page: i64,
    is_active: bool,
}

impl PriceInput {
    /// Reads the body the way the Node.js service's schema did. The error is the `error` object of a `400`.
    fn read(request: &Request) -> Result<Self, Value> {
        let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let paper_size = one_of(object, "paper_size", &PAPER_SIZES, &mut field_errors);
        let color_mode = one_of(object, "color_mode", &COLOR_MODES, &mut field_errors);
        let price_per_page = rupiah(object, "price_per_page", &mut field_errors);
        let duplex_discount_per_page = match object.get("duplex_discount_per_page") {
            None => Some(0),
            Some(_) => rupiah(object, "duplex_discount_per_page", &mut field_errors),
        };
        let is_active = match object.get("is_active") {
            None => Some(true),
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => {
                field_errors.insert("is_active".into(), json!(["Expected true or false"]));
                None
            }
        };

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            paper_size: paper_size.expect("checked"),
            color_mode: color_mode.expect("checked"),
            price_per_page: price_per_page.expect("checked"),
            duplex_discount_per_page: duplex_discount_per_page.expect("checked"),
            is_active: is_active.expect("checked"),
        })
    }
}

fn one_of(
    object: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| allowed.contains(value))
    {
        Some(value) => Some(value.to_owned()),
        None => {
            field_errors.insert(key.into(), json!([format!("Expected one of {}", allowed.join(", "))]));
            None
        }
    }
}

/// Whole rupiah: a non-negative integer, sent as a number or as a digit string so no digit is lost.
fn rupiah(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<i64> {
    let parsed = match object.get(key) {
        Some(Value::Number(number)) => number.as_i64(),
        Some(Value::String(text)) if text.trim().bytes().all(|byte| byte.is_ascii_digit()) => text.trim().parse().ok(),
        _ => None,
    };
    match parsed {
        Some(value) if value >= 0 => Some(value),
        _ => {
            field_errors.insert(key.into(), json!(["Must be a whole, non-negative number of rupiah"]));
            None
        }
    }
}
