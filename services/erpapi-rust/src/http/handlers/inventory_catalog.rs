use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use crate::actions::finance::{into_rejected_response, rejected, unique_constraint_name};
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{
    parse_optional_bool, parse_optional_i32_range, parse_optional_nullable_string, parse_optional_rupiah,
    parse_required_rupiah, parse_required_string,
};
use crate::http::handlers::rbac_employees_input::{body_of, invalid};
use crate::models::print_device::parse_uuid;

/// `GET /api/inventory/warehouses`: lists warehouses ordered by name.
pub async fn warehouses_index() -> laravel::Result<Json<Value>> {
    let rows = db::query!("SELECT id, name, address, is_default FROM warehouses ORDER BY name ASC")
        .select_as::<WarehouseRow>()
        .await?;

    Ok(Json(json!({ "warehouses": rows })))
}

/// `POST /api/inventory/warehouses`: creates a warehouse and records an audit log.
pub async fn warehouses_store(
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
    let name = parse_required_string(object, "name", 2, 100, &mut field_errors);
    let address = parse_optional_nullable_string(object, "address", 250, &mut field_errors);
    let is_default = parse_optional_bool(object, "is_default", &mut field_errors).unwrap_or(false);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let name = name.expect("validated");
    let address_ref = address.as_deref();
    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let wh = db::query!(
            tx,
            "INSERT INTO warehouses (name, address, is_default)
             VALUES ({name}, {address_ref}, {is_default})
             RETURNING id, name, address, is_default"
        )
        .insert_returning_as::<WarehouseRow>()
        .await
        .map_err(|error| {
            if unique_constraint_name(&error).as_deref() == Some("warehouses_name_unique") {
                return rejected(StatusCode::CONFLICT, "Nama gudang sudah digunakan.");
            }
            error
        })?
        .expect("inserted warehouse must be returned");

        let entity = wh.id.to_string();
        let after_data = json!(wh);
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'inventory', 'create_warehouse', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok(wh)
    })
    .await;

    let wh = match outcome {
        Ok(wh) => wh,
        Err(error) => return into_rejected_response(error),
    };

    Ok((StatusCode::CREATED, Json(json!({ "warehouse": wh }))).into_response())
}

/// `GET /api/inventory/items`: lists inventory catalog items newest first.
pub async fn items_index() -> laravel::Result<Json<Value>> {
    let rows = db::query!("SELECT * FROM inventory_items ORDER BY created_at DESC")
        .select_as::<InventoryItemRow>()
        .await?;

    Ok(Json(
        json!({ "items": rows.iter().map(InventoryItemRow::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /api/inventory/items`: creates an inventory item and records an audit log.
pub async fn items_store(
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
    let sku = parse_required_string(object, "sku", 2, 64, &mut field_errors);
    let barcode = parse_optional_nullable_string(object, "barcode", 64, &mut field_errors);
    let name = parse_required_string(object, "name", 2, 140, &mut field_errors);
    let unit = if object.contains_key("unit") {
        parse_required_string(object, "unit", 1, 32, &mut field_errors)
    } else {
        Some("pcs".to_owned())
    };
    let cost_price = parse_required_rupiah(object, "cost_price", &mut field_errors);
    let sell_price = parse_required_rupiah(object, "sell_price", &mut field_errors);
    let min_stock = parse_optional_i32_range(object, "min_stock", 0, i32::MAX, &mut field_errors).unwrap_or(0);
    let image_object_key = parse_optional_nullable_string(object, "image_object_key", 255, &mut field_errors);
    if let Some(ref key) = image_object_key
        && !key.is_empty()
        && (!super::storage::is_safe_object_key(key) || !key.starts_with("product/"))
    {
        field_errors.insert(
            "image_object_key".into(),
            json!(["image_object_key tidak valid atau harus berawalan product/."]),
        );
    }
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let (sku, name, unit, cost_price, sell_price) = (
        sku.expect("validated"),
        name.expect("validated"),
        unit.expect("validated"),
        cost_price.expect("validated"),
        sell_price.expect("validated"),
    );
    let barcode_ref = barcode.as_deref();
    let image_ref = image_object_key.as_deref();
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let item = db::query!(
            tx,
            "INSERT INTO inventory_items (
                sku, barcode, name, unit, cost_price, sell_price, min_stock, image_object_key, created_at
             ) VALUES (
                {sku}, {barcode_ref}, {name}, {unit}, {cost_price}, {sell_price}, {min_stock}, {image_ref}, {now}
             )
             RETURNING *"
        )
        .insert_returning_as::<InventoryItemRow>()
        .await
        .map_err(map_item_unique_error)?
        .expect("inserted inventory item must be returned");

        let entity = item.id.to_string();
        let after_data = item.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'inventory', 'create_item', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok(item)
    })
    .await;

    let item = match outcome {
        Ok(item) => item,
        Err(error) => return into_rejected_response(error),
    };

    Ok((StatusCode::CREATED, Json(json!({ "item": item.to_json() }))).into_response())
}

/// `PATCH /api/inventory/items/{id}`: partially updates an item, supporting `null` on nullable columns.
pub async fn items_update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(item_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid item id UUID.")));
    };

    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let name = if object.contains_key("name") {
        parse_required_string(object, "name", 2, 140, &mut field_errors)
    } else {
        None
    };
    let barcode = parse_nullable_string_patch(object, "barcode", 64, &mut field_errors);
    let unit = if object.contains_key("unit") {
        parse_required_string(object, "unit", 1, 32, &mut field_errors)
    } else {
        None
    };
    let cost_price = parse_optional_rupiah(object, "cost_price", &mut field_errors);
    let sell_price = parse_optional_rupiah(object, "sell_price", &mut field_errors);
    let min_stock = parse_optional_i32_range(object, "min_stock", 0, i32::MAX, &mut field_errors);
    let image_object_key = parse_nullable_string_patch(object, "image_object_key", 255, &mut field_errors);
    if let Some(Some(ref key)) = image_object_key
        && !key.is_empty()
        && (!super::storage::is_safe_object_key(key) || !key.starts_with("product/"))
    {
        field_errors.insert(
            "image_object_key".into(),
            json!(["image_object_key tidak valid atau harus berawalan product/."]),
        );
    }
    let is_active = parse_optional_bool(object, "is_active", &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(before) = db::query!(
            tx,
            "SELECT * FROM inventory_items WHERE id = {item_id} LIMIT 1 FOR UPDATE"
        )
        .select_one_as::<InventoryItemRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Item not found."));
        };

        let next_name = name.unwrap_or_else(|| before.name.clone());
        let next_barcode = barcode.unwrap_or_else(|| before.barcode.clone());
        let next_unit = unit.unwrap_or_else(|| before.unit.clone());
        let next_cost_price = cost_price.unwrap_or(before.cost_price);
        let next_sell_price = sell_price.unwrap_or(before.sell_price);
        let next_min_stock = min_stock.unwrap_or(before.min_stock);
        let next_image_key = image_object_key.unwrap_or_else(|| before.image_object_key.clone());
        let next_is_active = is_active.unwrap_or(before.is_active);

        let next_barcode_ref = next_barcode.as_deref();
        let next_image_ref = next_image_key.as_deref();

        let updated = db::query!(
            tx,
            "UPDATE inventory_items
             SET name = {next_name},
                 barcode = {next_barcode_ref},
                 unit = {next_unit},
                 cost_price = {next_cost_price},
                 sell_price = {next_sell_price},
                 min_stock = {next_min_stock},
                 image_object_key = {next_image_ref},
                 is_active = {next_is_active}
             WHERE id = {item_id}
             RETURNING *"
        )
        .update_returning_as::<InventoryItemRow>()
        .await
        .map_err(map_item_unique_error)?
        .expect("locked inventory item must update");

        let entity = item_id.to_string();
        let before_data = before.to_json();
        let after_data = updated.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'inventory', 'update_item', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        Ok(updated)
    })
    .await;

    let updated = match outcome {
        Ok(updated) => updated,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "item": updated.to_json() })).into_response())
}

/// `GET /api/inventory/stocks`: lists joined item-warehouse quantities and low-stock flags.
pub async fn stocks_index() -> laravel::Result<Json<Value>> {
    let rows = db::query!(
        "SELECT i.id AS item_id, i.sku, i.barcode, i.name, i.unit, i.cost_price, i.sell_price,
                i.min_stock, i.image_object_key, i.is_active,
                w.id AS warehouse_id, w.name AS warehouse_name,
                coalesce(s.qty, 0)::int AS qty,
                (coalesce(s.qty, 0) <= i.min_stock) AS is_low_stock
         FROM inventory_items i
         JOIN inventory_stocks s ON s.item_id = i.id
         JOIN warehouses w ON w.id = s.warehouse_id
         ORDER BY i.name ASC"
    )
    .select_as::<StockJoinRow>()
    .await?;

    Ok(Json(
        json!({ "stocks": rows.iter().map(StockJoinRow::to_json).collect::<Vec<_>>() }),
    ))
}

fn parse_nullable_string_patch(
    object: &Map<String, Value>,
    key: &str,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match object.get(key)? {
        Value::Null => Some(None),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.chars().count() > max {
                field_errors.insert(key.into(), json!([format!("Expected at most {max} characters")]));
                None
            } else {
                Some(Some(trimmed.to_owned()))
            }
        }
        _ => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn map_item_unique_error(error: laravel::Error) -> laravel::Error {
    match unique_constraint_name(&error).as_deref() {
        Some("inventory_items_sku_unique") => rejected(StatusCode::CONFLICT, "SKU sudah digunakan."),
        Some("inventory_items_barcode_unique") => rejected(StatusCode::CONFLICT, "Barcode sudah digunakan."),
        _ => error,
    }
}

#[derive(db::FromRow, serde::Serialize)]
struct WarehouseRow {
    id: Uuid,
    name: String,
    address: Option<String>,
    is_default: bool,
}

#[derive(db::FromRow)]
struct InventoryItemRow {
    id: Uuid,
    sku: String,
    barcode: Option<String>,
    name: String,
    unit: String,
    cost_price: i64,
    sell_price: i64,
    min_stock: i32,
    image_object_key: Option<String>,
    is_active: bool,
    item_type: String,
    allow_custom_price: bool,
    created_at: Timestamp,
}

impl InventoryItemRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "sku": self.sku,
            "barcode": self.barcode,
            "name": self.name,
            "unit": self.unit,
            "cost_price": self.cost_price.to_string(),
            "sell_price": self.sell_price.to_string(),
            "min_stock": self.min_stock,
            "image_object_key": self.image_object_key,
            "is_active": self.is_active,
            "item_type": self.item_type,
            "allow_custom_price": self.allow_custom_price,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct StockJoinRow {
    item_id: Uuid,
    sku: String,
    barcode: Option<String>,
    name: String,
    unit: String,
    cost_price: i64,
    sell_price: i64,
    min_stock: i32,
    image_object_key: Option<String>,
    is_active: bool,
    warehouse_id: Uuid,
    warehouse_name: String,
    qty: i32,
    is_low_stock: bool,
}

impl StockJoinRow {
    fn to_json(&self) -> Value {
        json!({
            "item_id": self.item_id,
            "sku": self.sku,
            "barcode": self.barcode,
            "name": self.name,
            "unit": self.unit,
            "cost_price": self.cost_price.to_string(),
            "sell_price": self.sell_price.to_string(),
            "min_stock": self.min_stock,
            "image_object_key": self.image_object_key,
            "is_active": self.is_active,
            "warehouse_id": self.warehouse_id,
            "warehouse_name": self.warehouse_name,
            "qty": self.qty,
            "is_low_stock": self.is_low_stock,
        })
    }
}
