use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

use crate::actions::finance::{
    into_rejected_response, parse_required_positive_rupiah, rejected, unique_constraint_name,
};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{
    parse_optional_bool, parse_optional_enum, parse_optional_i32_range, parse_optional_nullable_string,
    parse_optional_rupiah, parse_patch_uuid, parse_required_string,
};
use crate::http::handlers::rbac_employees_input::{body_of, invalid};
use crate::models::print_device::parse_uuid;

const ITEM_TYPES: [&str; 2] = ["product", "service"];

fn forbidden(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": message }))).into_response()
}

fn require_owner(user: &AuthenticatedEmployee) -> Result<(), Response> {
    if user.role.code == "owner" {
        Ok(())
    } else {
        Err(forbidden(
            "Hanya role Owner yang dapat mengelola katalog produk dan jasa POS.",
        ))
    }
}

fn generate_sku(item_type: &str) -> String {
    let prefix = if item_type == "service" { "SVC" } else { "PRD" };
    let mut bytes = [0u8; 3];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should provide 3 bytes");
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut suffix = String::with_capacity(6);
    for byte in bytes {
        suffix.push(HEX[usize::from(byte >> 4)] as char);
        suffix.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    format!("{prefix}-{suffix}")
}

fn parse_optional_sku(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else if !(2..=64).contains(&trimmed.chars().count()) {
                field_errors.insert(key.into(), json!(["Expected 2..=64 characters"]));
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            None
        }
    }
}

fn parse_optional_positive_rupiah(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<i64> {
    if !object.contains_key(key) {
        return None;
    }
    parse_required_positive_rupiah(object, key, field_errors)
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
            } else if trimmed.is_empty() {
                Some(None)
            } else {
                Some(Some(trimmed.to_owned()))
            }
        }
        _ => {
            field_errors.insert(key.into(), json!(["Expected string or null"]));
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

/// `POST /api/finance/pos/catalog/items`: Owner-only creation of a POS product or service.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    if let Err(resp) = require_owner(&user) {
        return Ok(resp);
    }

    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let name = parse_required_string(object, "name", 2, 140, &mut field_errors);
    let item_type =
        parse_optional_enum(object, "item_type", &ITEM_TYPES, &mut field_errors).unwrap_or_else(|| "product".into());
    let sell_price = parse_required_positive_rupiah(object, "sell_price", &mut field_errors);
    let cost_price = parse_optional_rupiah(object, "cost_price", &mut field_errors).unwrap_or(0);
    let unit = if object.contains_key("unit") {
        parse_required_string(object, "unit", 1, 32, &mut field_errors)
    } else {
        Some(if item_type == "service" { "jasa" } else { "pcs" }.to_owned())
    };
    let allow_custom_price =
        parse_optional_bool(object, "allow_custom_price", &mut field_errors).unwrap_or_else(|| item_type == "service");
    let sku = parse_optional_sku(object, "sku", &mut field_errors);
    let barcode = parse_optional_nullable_string(object, "barcode", 64, &mut field_errors).filter(|s| !s.is_empty());
    let min_stock_input = parse_optional_i32_range(object, "min_stock", 0, i32::MAX, &mut field_errors).unwrap_or(0);
    let initial_stock_input =
        parse_optional_i32_range(object, "initial_stock", 0, i32::MAX, &mut field_errors).unwrap_or(0);
    let warehouse_id = parse_patch_uuid(object, "warehouse_id", &mut field_errors).flatten();

    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let name = name.expect("validated");
    let unit = unit.expect("validated");
    let sell_price = sell_price.expect("validated");
    let sku = sku.unwrap_or_else(|| generate_sku(&item_type));
    let is_service = item_type == "service";
    let min_stock = if is_service { 0 } else { min_stock_input };
    let initial_stock = if is_service { 0 } else { initial_stock_input };
    let barcode_ref = barcode.as_deref();
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let resolved_wh = if let Some(wh_id) = warehouse_id {
            let Some(wh) = db::query!(tx, "SELECT id, name FROM warehouses WHERE id = {wh_id} LIMIT 1")
                .select_one_as::<WhRef>()
                .await?
            else {
                return Err(rejected(StatusCode::NOT_FOUND, "Gudang tidak ditemukan."));
            };
            Some(wh)
        } else if !is_service && initial_stock > 0 {
            let Some(wh) = db::query!(
                tx,
                "SELECT id, name FROM warehouses ORDER BY is_default DESC, name ASC LIMIT 1"
            )
            .select_one_as::<WhRef>()
            .await?
            else {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    "Belum ada gudang terdaftar untuk mencatat stok awal produk.",
                ));
            };
            Some(wh)
        } else {
            None
        };

        let item = db::query!(
            tx,
            "INSERT INTO inventory_items (
                sku, barcode, name, unit, cost_price, sell_price, min_stock, item_type, allow_custom_price, created_at
             ) VALUES (
                {sku}, {barcode_ref}, {name}, {unit}, {cost_price}, {sell_price}, {min_stock}, {item_type}, {allow_custom_price}, {now}
             )
             RETURNING id, sku, barcode, name, unit, cost_price, sell_price, min_stock, image_object_key, is_active, item_type, allow_custom_price, created_at"
        )
        .insert_returning_as::<CatalogItemRow>()
        .await
        .map_err(map_item_unique_error)?
        .expect("inserted catalog item must be returned");

        let mut stocks_by_warehouse = Map::new();
        if !is_service && let Some(ref wh) = resolved_wh {
            db::query!(
                tx,
                "INSERT INTO inventory_stocks (item_id, warehouse_id, qty)
                 VALUES ({item.id}, {wh.id}, {initial_stock})
                 ON CONFLICT (item_id, warehouse_id) DO UPDATE SET qty = EXCLUDED.qty"
            )
            .insert()
            .await?;
            stocks_by_warehouse.insert(wh.id.to_string(), json!(initial_stock));

            if initial_stock > 0 {
                let note = "Stok awal dari Katalog POS";
                db::query!(
                    tx,
                    "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
                     VALUES ({item.id}, {wh.id}, 'in', {initial_stock}, {cost_price}, {note}, {actor}, {now})"
                )
                .insert()
                .await?;
            }
        }

        let entity = item.id.to_string();
        let after_data = item.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'finance', 'pos_catalog_item_created', {entity}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "item_id": item.id,
            "item_type": item.item_type,
            "name": item.name,
        });
        emit_erp_event_in_tx(tx, "erp:finance", "pos_catalog_item_created", &event_payload).await?;
        emit_erp_event_in_tx(tx, "erp:inventory", "pos_catalog_item_created", &event_payload).await?;

        Ok((item, stocks_by_warehouse, initial_stock))
    })
    .await;

    let (item, stocks_by_warehouse, total_stock) = match outcome {
        Ok(res) => res,
        Err(error) => return into_rejected_response(error),
    };

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "item": item.to_json(),
            "stocks_by_warehouse": stocks_by_warehouse,
            "total_stock": total_stock,
        })),
    )
        .into_response())
}

/// `PATCH /api/finance/pos/catalog/items/{id}`: Owner-only partial update of a POS product or service.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    if let Err(resp) = require_owner(&user) {
        return Ok(resp);
    }

    let Some(item_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid catalog item id UUID.")));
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
    let item_type = parse_optional_enum(object, "item_type", &ITEM_TYPES, &mut field_errors);
    let sku = if object.contains_key("sku") {
        parse_required_string(object, "sku", 2, 64, &mut field_errors)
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
    let sell_price = parse_optional_positive_rupiah(object, "sell_price", &mut field_errors);
    let min_stock = parse_optional_i32_range(object, "min_stock", 0, i32::MAX, &mut field_errors);
    let allow_custom_price = parse_optional_bool(object, "allow_custom_price", &mut field_errors);
    let is_active = parse_optional_bool(object, "is_active", &mut field_errors);
    let stock_qty = parse_optional_i32_range(object, "stock_qty", 0, i32::MAX, &mut field_errors);
    let warehouse_id = parse_patch_uuid(object, "warehouse_id", &mut field_errors).flatten();

    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let Some(before) = db::query!(
            tx,
            "SELECT id, sku, barcode, name, unit, cost_price, sell_price, min_stock, image_object_key, is_active, item_type, allow_custom_price, created_at
             FROM inventory_items WHERE id = {item_id} LIMIT 1 FOR UPDATE"
        )
        .select_one_as::<CatalogItemRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Item katalog tidak ditemukan."));
        };

        let next_name = name.unwrap_or_else(|| before.name.clone());
        let next_item_type = item_type.unwrap_or_else(|| before.item_type.clone());
        let next_sku = sku.unwrap_or_else(|| before.sku.clone());
        let next_barcode = barcode.unwrap_or_else(|| before.barcode.clone());
        let next_unit = unit.unwrap_or_else(|| before.unit.clone());
        let next_cost_price = cost_price.unwrap_or(before.cost_price);
        let next_sell_price = sell_price.unwrap_or(before.sell_price);
        let next_min_stock = if next_item_type == "service" {
            0
        } else {
            min_stock.unwrap_or(before.min_stock)
        };
        let next_allow_custom_price = allow_custom_price.unwrap_or(before.allow_custom_price);
        let next_is_active = is_active.unwrap_or(before.is_active);
        let next_barcode_ref = next_barcode.as_deref();

        let updated = db::query!(
            tx,
            "UPDATE inventory_items
             SET sku = {next_sku},
                 barcode = {next_barcode_ref},
                 name = {next_name},
                 unit = {next_unit},
                 cost_price = {next_cost_price},
                 sell_price = {next_sell_price},
                 min_stock = {next_min_stock},
                 item_type = {next_item_type},
                 allow_custom_price = {next_allow_custom_price},
                 is_active = {next_is_active}
             WHERE id = {item_id}
             RETURNING id, sku, barcode, name, unit, cost_price, sell_price, min_stock, image_object_key, is_active, item_type, allow_custom_price, created_at"
        )
        .update_returning_as::<CatalogItemRow>()
        .await
        .map_err(map_item_unique_error)?
        .expect("locked catalog item must update");

        if updated.item_type == "product"
            && let Some(target_qty) = stock_qty
        {
            let wh = if let Some(wh_id) = warehouse_id {
                let Some(wh) = db::query!(tx, "SELECT id, name FROM warehouses WHERE id = {wh_id} LIMIT 1")
                    .select_one_as::<WhRef>()
                    .await?
                else {
                    return Err(rejected(StatusCode::NOT_FOUND, "Gudang tidak ditemukan."));
                };
                wh
            } else {
                let Some(wh) = db::query!(
                    tx,
                    "SELECT id, name FROM warehouses ORDER BY is_default DESC, name ASC LIMIT 1"
                )
                .select_one_as::<WhRef>()
                .await?
                else {
                    return Err(rejected(
                        StatusCode::BAD_REQUEST,
                        "Belum ada gudang terdaftar untuk mengubah stok produk.",
                    ));
                };
                wh
            };

            db::query!(
                tx,
                "INSERT INTO inventory_stocks (item_id, warehouse_id, qty)
                 VALUES ({item_id}, {wh.id}, 0)
                 ON CONFLICT (item_id, warehouse_id) DO NOTHING"
            )
            .insert()
            .await?;

            let current_qty = db::query!(
                tx,
                "SELECT qty FROM inventory_stocks WHERE item_id = {item_id} AND warehouse_id = {wh.id} FOR UPDATE"
            )
            .scalar::<i32>()
            .await?
            .unwrap_or(0);

            db::query!(
                tx,
                "UPDATE inventory_stocks SET qty = {target_qty} WHERE item_id = {item_id} AND warehouse_id = {wh.id}"
            )
            .update()
            .await?;

            let delta = target_qty - current_qty;
            if delta != 0 {
                let note = "Penyesuaian stok dari Katalog POS";
                let unit_cost = updated.cost_price;
                db::query!(
                    tx,
                    "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
                     VALUES ({item_id}, {wh.id}, 'adjustment', {delta}, {unit_cost}, {note}, {actor}, {now})"
                )
                .insert()
                .await?;
            }
        }

        let stock_rows = db::query!(
            tx,
            "SELECT item_id, warehouse_id, qty FROM inventory_stocks WHERE item_id = {item_id}"
        )
        .select_as::<StockRow>()
        .await?;
        let mut stocks_by_warehouse = Map::new();
        let mut total_stock = 0i64;
        for s in stock_rows {
            stocks_by_warehouse.insert(s.warehouse_id.to_string(), json!(s.qty));
            total_stock += i64::from(s.qty);
        }

        let entity = item_id.to_string();
        let before_data = before.to_json();
        let after_data = updated.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'pos_catalog_item_updated', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "item_id": updated.id,
            "item_type": updated.item_type,
            "name": updated.name,
        });
        emit_erp_event_in_tx(tx, "erp:finance", "pos_catalog_item_updated", &event_payload).await?;
        emit_erp_event_in_tx(tx, "erp:inventory", "pos_catalog_item_updated", &event_payload).await?;

        Ok((updated, stocks_by_warehouse, total_stock))
    })
    .await;

    let (updated, stocks_by_warehouse, total_stock) = match outcome {
        Ok(res) => res,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({
        "item": updated.to_json(),
        "stocks_by_warehouse": stocks_by_warehouse,
        "total_stock": total_stock,
    }))
    .into_response())
}

/// `DELETE /api/finance/pos/catalog/items/{id}`: Owner-only hard delete if unreferenced, else soft-archive (`is_active = false`).
pub async fn destroy(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    if let Err(resp) = require_owner(&user) {
        return Ok(resp);
    }

    let Some(item_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid catalog item id UUID.")));
    };

    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(before) = db::query!(
            tx,
            "SELECT id, sku, barcode, name, unit, cost_price, sell_price, min_stock, image_object_key, is_active, item_type, allow_custom_price, created_at
             FROM inventory_items WHERE id = {item_id} LIMIT 1 FOR UPDATE"
        )
        .select_one_as::<CatalogItemRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Item katalog tidak ditemukan."));
        };

        let ref_count = db::query!(
            tx,
            "SELECT (
                (SELECT count(*)::bigint FROM pos_sale_items WHERE inventory_item_id = {item_id}) +
                (SELECT count(*)::bigint FROM stock_movements WHERE item_id = {item_id})
             )::bigint"
        )
        .scalar::<i64>()
        .await?
        .unwrap_or(0);

        let mode = if ref_count == 0 {
            db::query!(tx, "DELETE FROM inventory_stocks WHERE item_id = {item_id}")
                .delete()
                .await?;
            db::query!(tx, "DELETE FROM inventory_items WHERE id = {item_id}")
                .delete()
                .await?;
            "hard"
        } else {
            db::query!(
                tx,
                "UPDATE inventory_items SET is_active = false WHERE id = {item_id}"
            )
            .update()
            .await?;
            "archived"
        };

        let entity = item_id.to_string();
        let before_data = before.to_json();
        let after_data = json!({ "mode": mode, "is_active": false });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'pos_catalog_item_deleted', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "item_id": item_id,
            "mode": mode,
        });
        emit_erp_event_in_tx(tx, "erp:finance", "pos_catalog_item_deleted", &event_payload).await?;
        emit_erp_event_in_tx(tx, "erp:inventory", "pos_catalog_item_deleted", &event_payload).await?;

        Ok((item_id, mode))
    })
    .await;

    let (id, mode) = match outcome {
        Ok(res) => res,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({
        "deleted": true,
        "mode": mode,
        "id": id,
    }))
    .into_response())
}

#[derive(db::FromRow)]
struct WhRef {
    id: Uuid,
    #[allow(dead_code)]
    name: String,
}

#[derive(db::FromRow)]
struct StockRow {
    #[allow(dead_code)]
    item_id: Uuid,
    warehouse_id: Uuid,
    qty: i32,
}

#[derive(db::FromRow)]
struct CatalogItemRow {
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

impl CatalogItemRow {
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
