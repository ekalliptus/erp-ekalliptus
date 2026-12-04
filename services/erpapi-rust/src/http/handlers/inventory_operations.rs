use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

use crate::actions::finance::{
    ModuleNotice, into_rejected_response, notify_module_viewers_in_tx, parse_required_enum,
    parse_required_positive_rupiah, rejected, unique_constraint_name,
};
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{parse_optional_nullable_string, parse_optional_rupiah, parse_patch_uuid};
use crate::http::handlers::rbac_employees_input::{body_of, invalid, parse_uuid_field};
use crate::models::print_device::parse_uuid;

const MOVEMENT_TYPES: [&str; 4] = ["in", "out", "adjustment", "transfer"];

#[laravel::query]
pub struct MovementQuery {
    pub limit: Option<i64>,
}

/// `GET /api/inventory/movements`: lists stock movements newest first.
pub async fn movements_index(Query(query): Query<MovementQuery>) -> laravel::Result<Json<Value>> {
    let limit = query.limit.filter(|&l| l > 0).unwrap_or(100).min(300);

    let rows = db::query!(
        "SELECT m.id, m.item_id, i.name AS item_name, i.sku, m.warehouse_id, w.name AS warehouse_name,
                m.movement_type, m.qty_delta, m.unit_cost, m.note, m.created_by, m.created_at
         FROM stock_movements m
         JOIN inventory_items i ON i.id = m.item_id
         JOIN warehouses w ON w.id = m.warehouse_id
         ORDER BY m.created_at DESC
         LIMIT {limit}"
    )
    .select_as::<ListedMovementRow>()
    .await?;

    Ok(Json(
        json!({ "movements": rows.iter().map(ListedMovementRow::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /api/inventory/movements`: records `in`, `out`, `adjustment`, or paired `transfer` stock movements.
pub async fn movements_store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreateMovementInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let actor = user.employee.id;
    let auth_user_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(item) = db::query!(
            tx,
            "SELECT id, sku, name, cost_price, min_stock FROM inventory_items WHERE id = {input.item_id} LIMIT 1"
        )
        .select_one_as::<MovementItemMeta>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Inventory item not found."));
        };

        let Some(wh) = db::query!(
            tx,
            "SELECT id, name FROM warehouses WHERE id = {input.warehouse_id} LIMIT 1"
        )
        .select_one_as::<WhNameRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Warehouse not found."));
        };

        let unit_cost = input.unit_cost.unwrap_or(item.cost_price);
        let now = laravel::now().timestamp();

        if input.movement_type == "transfer"
            && let Some(target_wh_id) = input.target_warehouse_id
        {
            let Some(target_wh) = db::query!(
                tx,
                "SELECT id, name FROM warehouses WHERE id = {target_wh_id} LIMIT 1"
            )
            .select_one_as::<WhNameRow>()
            .await?
            else {
                return Err(rejected(StatusCode::NOT_FOUND, "Target warehouse not found."));
            };

            db::query!(
                tx,
                "INSERT INTO inventory_stocks (item_id, warehouse_id, qty)
                 VALUES ({input.item_id}, {wh.id}, 0), ({input.item_id}, {target_wh.id}, 0)
                 ON CONFLICT (item_id, warehouse_id) DO NOTHING"
            )
            .insert()
            .await?;

            // Lock both warehouse rows in deterministic UUID string order to prevent deadlocks.
            let (first_wh, second_wh) = if wh.id.to_string() <= target_wh.id.to_string() {
                (wh.id, target_wh.id)
            } else {
                (target_wh.id, wh.id)
            };
            let first_qty = db::query!(
                tx,
                "SELECT qty FROM inventory_stocks WHERE item_id = {input.item_id} AND warehouse_id = {first_wh} FOR UPDATE"
            )
            .scalar::<i32>()
            .await?
            .unwrap_or(0);
            let second_qty = db::query!(
                tx,
                "SELECT qty FROM inventory_stocks WHERE item_id = {input.item_id} AND warehouse_id = {second_wh} FOR UPDATE"
            )
            .scalar::<i32>()
            .await?
            .unwrap_or(0);

            let (current_qty, target_qty) = if first_wh == wh.id {
                (first_qty, second_qty)
            } else {
                (second_qty, first_qty)
            };

            if current_qty < input.qty {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    format!("Insufficient stock in {} ({current_qty} < {}).", wh.name, input.qty),
                ));
            }

            let next_source_qty = current_qty - input.qty;
            let next_target_qty = target_qty + input.qty;
            db::query!(
                tx,
                "UPDATE inventory_stocks SET qty = {next_source_qty}
                 WHERE item_id = {input.item_id} AND warehouse_id = {wh.id}"
            )
            .update()
            .await?;
            db::query!(
                tx,
                "UPDATE inventory_stocks SET qty = {next_target_qty}
                 WHERE item_id = {input.item_id} AND warehouse_id = {target_wh.id}"
            )
            .update()
            .await?;

            let out_delta = -input.qty;
            let out_note = input
                .note
                .clone()
                .unwrap_or_else(|| format!("Transfer ke {}", target_wh.name));
            let in_note = input.note.unwrap_or_else(|| format!("Transfer dari {}", wh.name));

            let out_move = db::query!(
                tx,
                "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
                 VALUES ({input.item_id}, {wh.id}, 'transfer', {out_delta}, {unit_cost}, {out_note}, {actor}, {now})
                 RETURNING *"
            )
            .insert_returning_as::<StockMovementRow>()
            .await?
            .expect("inserted out movement must be returned");

            let in_move = db::query!(
                tx,
                "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
                 VALUES ({input.item_id}, {target_wh.id}, 'transfer', {input.qty}, {unit_cost}, {in_note}, {actor}, {now})
                 RETURNING *"
            )
            .insert_returning_as::<StockMovementRow>()
            .await?
            .expect("inserted in movement must be returned");

            let is_low = next_source_qty <= item.min_stock;
            let entity = out_move.id.to_string();
            let before_data = json!({ "source_qty": current_qty, "target_qty": target_qty });
            let after_data = json!({
                "source_qty": next_source_qty,
                "target_qty": next_target_qty,
                "movement": out_move.to_json(),
            });
            db::query!(
                tx,
                "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
                 VALUES ({actor}, {platform}, 'inventory', 'transfer_stock', {entity}, {before_data}, {after_data})"
            )
            .insert()
            .await?;

            let event_type = if is_low {
                "low_stock_alert"
            } else {
                "stock_transferred"
            };
            let event_payload = json!({
                "item_id": item.id,
                "sku": item.sku,
                "warehouse_id": wh.id,
                "qty": next_source_qty,
                "min_stock": item.min_stock,
                "low_stock": is_low,
            });
            emit_erp_event_in_tx(tx, "erp:inventory", event_type, &event_payload).await?;

            let low_suffix = if is_low {
                format!(" Stok sumber menipis ({next_source_qty}).")
            } else {
                String::new()
            };
            let notice_body = format!(
                "{} ({}): {} unit dari {} ke {}.{low_suffix}",
                item.name, item.sku, input.qty, wh.name, target_wh.name
            );
            notify_module_viewers_in_tx(
                tx,
                "inventory",
                ModuleNotice {
                    event_type: "stock_transferred",
                    title: "Stok dipindahkan",
                    body: &notice_body,
                    exclude_auth_user_id: auth_user_id,
                    actor_employee_id: Some(actor),
                    entity_id: Some(&entity),
                },
            )
            .await?;

            return Ok(json!({
                "movement": out_move.to_json(),
                "paired": in_move.to_json(),
                "qty": next_source_qty,
                "low_stock_alert": is_low,
            }));
        }

        db::query!(
            tx,
            "INSERT INTO inventory_stocks (item_id, warehouse_id, qty)
             VALUES ({input.item_id}, {wh.id}, 0)
             ON CONFLICT (item_id, warehouse_id) DO NOTHING"
        )
        .insert()
        .await?;

        let current_qty = db::query!(
            tx,
            "SELECT qty FROM inventory_stocks WHERE item_id = {input.item_id} AND warehouse_id = {wh.id} FOR UPDATE"
        )
        .scalar::<i32>()
        .await?
        .unwrap_or(0);

        let delta = match input.movement_type.as_str() {
            "out" => -input.qty,
            _ => input.qty,
        };
        let next_qty = current_qty + delta;
        if next_qty < 0 {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Insufficient stock in {} ({current_qty} + {delta} < 0).", wh.name),
            ));
        }

        db::query!(
            tx,
            "UPDATE inventory_stocks SET qty = {next_qty}
             WHERE item_id = {input.item_id} AND warehouse_id = {wh.id}"
        )
        .update()
        .await?;

        let note_ref = input.note.as_deref();
        let movement = db::query!(
            tx,
            "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
             VALUES ({input.item_id}, {wh.id}, {input.movement_type}, {delta}, {unit_cost}, {note_ref}, {actor}, {now})
             RETURNING *"
        )
        .insert_returning_as::<StockMovementRow>()
        .await?
        .expect("inserted movement must be returned");

        let is_low = next_qty <= item.min_stock;
        let entity = movement.id.to_string();
        let action = format!("stock_{}", input.movement_type);
        let before_data = json!({ "qty": current_qty });
        let after_data = json!({ "qty": next_qty, "movement": movement.to_json() });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'inventory', {action}, {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_type = if is_low { "low_stock_alert" } else { "stock_updated" };
        let event_payload = json!({
            "item_id": item.id,
            "sku": item.sku,
            "name": item.name,
            "warehouse_id": wh.id,
            "qty": next_qty,
            "min_stock": item.min_stock,
            "low_stock": is_low,
        });
        emit_erp_event_in_tx(tx, "erp:inventory", event_type, &event_payload).await?;

        let title = match input.movement_type.as_str() {
            "in" => "Stok masuk dicatat",
            "out" => "Stok keluar dicatat",
            _ => "Penyesuaian stok dicatat",
        };
        let low_suffix = if is_low {
            format!(" Menyentuh batas minimum ({}).", item.min_stock)
        } else {
            String::new()
        };
        let notice_body = format!("{} ({}) di {}: {next_qty} unit.{low_suffix}", item.name, item.sku, wh.name);
        notify_module_viewers_in_tx(
            tx,
            "inventory",
            ModuleNotice {
                event_type,
                title,
                body: &notice_body,
                exclude_auth_user_id: auth_user_id,
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;

        Ok(json!({
            "movement": movement.to_json(),
            "qty": next_qty,
            "low_stock_alert": is_low,
        }))
    })
    .await;

    let payload = match outcome {
        Ok(payload) => payload,
        Err(error) => return into_rejected_response(error),
    };

    Ok((StatusCode::CREATED, Json(payload)).into_response())
}

/// `GET /api/inventory/suppliers`: lists suppliers ordered by name.
pub async fn suppliers_index() -> laravel::Result<Json<Value>> {
    let rows = db::query!("SELECT * FROM suppliers ORDER BY name ASC")
        .select_as::<SupplierRow>()
        .await?;

    Ok(Json(
        json!({ "suppliers": rows.iter().map(SupplierRow::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /api/inventory/suppliers`: creates a supplier and records an audit log.
pub async fn suppliers_store(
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
    let name = parse_required_trimmed(object, "name", 2, 120, &mut field_errors);
    let email = parse_optional_nullable_email(object, &mut field_errors);
    let phone = parse_optional_nullable_string(object, "phone", 32, &mut field_errors);
    let address = parse_optional_nullable_string(object, "address", 250, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let name = name.expect("validated");
    let email_ref = email.as_deref();
    let phone_ref = phone.as_deref();
    let address_ref = address.as_deref();
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let sup = db::transaction(async |tx| {
        let sup = db::query!(
            tx,
            "INSERT INTO suppliers (name, email, phone, address, created_at)
             VALUES ({name}, {email_ref}, {phone_ref}, {address_ref}, {now})
             RETURNING *"
        )
        .insert_returning_as::<SupplierRow>()
        .await?
        .expect("inserted supplier must be returned");

        let entity = sup.id.to_string();
        let after_data = sup.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'inventory', 'create_supplier', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok(sup)
    })
    .await?;

    Ok((StatusCode::CREATED, Json(json!({ "supplier": sup.to_json() }))).into_response())
}

/// `GET /api/inventory/purchase-orders`: lists purchase orders newest first with supplier and warehouse names.
pub async fn purchase_orders_index() -> laravel::Result<Json<Value>> {
    let rows = db::query!(
        "SELECT po.id, po.po_number, po.supplier_id, s.name AS supplier_name,
                po.warehouse_id, w.name AS warehouse_name, po.status, po.total_amount, po.note, po.created_at
         FROM purchase_orders po
         JOIN suppliers s ON s.id = po.supplier_id
         JOIN warehouses w ON w.id = po.warehouse_id
         ORDER BY po.created_at DESC"
    )
    .select_as::<ListedPurchaseOrderRow>()
    .await?;

    Ok(Json(
        json!({ "purchase_orders": rows.iter().map(ListedPurchaseOrderRow::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /api/inventory/purchase-orders`: creates an ordered purchase order and records an audit log.
pub async fn purchase_orders_store(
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
    let po_number = if let Some(raw) = object.get("po_number") {
        match raw {
            Value::Null => None,
            Value::String(s) => {
                let t = s.trim();
                if (3..=64).contains(&t.chars().count()) {
                    Some(t.to_owned())
                } else {
                    field_errors.insert("po_number".into(), json!(["Expected 3..=64 characters"]));
                    None
                }
            }
            _ => {
                field_errors.insert("po_number".into(), json!(["Expected string"]));
                None
            }
        }
    } else {
        None
    };
    let supplier_id = parse_uuid_field(object, "supplier_id", &mut field_errors);
    let warehouse_id = parse_uuid_field(object, "warehouse_id", &mut field_errors);
    let total_amount = parse_required_positive_rupiah(object, "total_amount", &mut field_errors);
    let note = parse_optional_nullable_string(object, "note", 400, &mut field_errors);
    if object.contains_key("items") {
        let _ = parse_po_receive_items(object, "items", &mut field_errors);
    }
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let (supplier_id, warehouse_id, total_amount) = (
        supplier_id.expect("validated"),
        warehouse_id.expect("validated"),
        total_amount.expect("validated"),
    );
    let po_number = po_number.unwrap_or_else(generate_po_number);
    let note_ref = note.as_deref();
    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let po = db::query!(
            tx,
            "INSERT INTO purchase_orders (po_number, supplier_id, warehouse_id, status, total_amount, note, created_by, created_at)
             VALUES ({po_number}, {supplier_id}, {warehouse_id}, 'ordered', {total_amount}, {note_ref}, {actor}, {now})
             RETURNING *"
        )
        .insert_returning_as::<PurchaseOrderRow>()
        .await
        .map_err(|error| {
            if unique_constraint_name(&error).as_deref() == Some("purchase_orders_po_number_unique") {
                return rejected(StatusCode::CONFLICT, "Nomor PO sudah digunakan.");
            }
            error
        })?
        .expect("inserted purchase order must be returned");

        let entity = po.id.to_string();
        let after_data = po.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor}, {platform}, 'inventory', 'create_purchase_order', {entity}, {after_data})"
        )
        .insert()
        .await?;

        Ok(po)
    })
    .await;

    let po = match outcome {
        Ok(po) => po,
        Err(error) => return into_rejected_response(error),
    };

    Ok((StatusCode::CREATED, Json(json!({ "purchase_order": po.to_json() }))).into_response())
}

/// `POST /api/inventory/purchase-orders/{id}/receive`: marks a PO received, increments stocks, audits, and notifies.
pub async fn purchase_orders_receive(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(po_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid purchase order id UUID.")));
    };

    let raw = request.content().map_or(&[][..], |b| b);
    let body = if raw.iter().all(|b| b.is_ascii_whitespace()) {
        json!({})
    } else {
        serde_json::from_slice::<Value>(raw).unwrap_or(Value::Null)
    };
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let items = if object.contains_key("items") {
        parse_po_receive_items(object, "items", &mut field_errors).unwrap_or_default()
    } else {
        Vec::new()
    };
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let actor = user.employee.id;
    let auth_user_id = user.employee.auth_user_id.as_deref();
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let outcome = db::transaction(async |tx| {
        let Some(po) = db::query!(tx, "SELECT * FROM purchase_orders WHERE id = {po_id} FOR UPDATE")
            .select_one_as::<PurchaseOrderRow>()
            .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Purchase order not found."));
        };

        if po.status == "received" || po.status == "cancelled" {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Purchase order is already {}.", po.status),
            ));
        }

        for line in &items {
            let Some(item_cost) = db::query!(
                tx,
                "SELECT cost_price FROM inventory_items WHERE id = {line.item_id} LIMIT 1"
            )
            .scalar::<i64>()
            .await?
            else {
                return Err(rejected(
                    StatusCode::NOT_FOUND,
                    format!("Item {} not found.", line.item_id),
                ));
            };

            db::query!(
                tx,
                "INSERT INTO inventory_stocks (item_id, warehouse_id, qty)
                 VALUES ({line.item_id}, {po.warehouse_id}, 0)
                 ON CONFLICT (item_id, warehouse_id) DO NOTHING"
            )
            .insert()
            .await?;

            let current_qty = db::query!(
                tx,
                "SELECT qty FROM inventory_stocks WHERE item_id = {line.item_id} AND warehouse_id = {po.warehouse_id} FOR UPDATE"
            )
            .scalar::<i32>()
            .await?
            .unwrap_or(0);

            let next_qty = current_qty + line.qty;
            db::query!(
                tx,
                "UPDATE inventory_stocks SET qty = {next_qty}
                 WHERE item_id = {line.item_id} AND warehouse_id = {po.warehouse_id}"
            )
            .update()
            .await?;

            let unit_cost = line.unit_cost.unwrap_or(item_cost);
            let move_note = format!("Penerimaan PO {}", po.po_number);
            db::query!(
                tx,
                "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
                 VALUES ({line.item_id}, {po.warehouse_id}, 'in', {line.qty}, {unit_cost}, {move_note}, {actor}, {now})"
            )
            .insert()
            .await?;
        }

        let updated_po = db::query!(
            tx,
            "UPDATE purchase_orders SET status = 'received' WHERE id = {po.id} RETURNING *"
        )
        .update_returning_as::<PurchaseOrderRow>()
        .await?
        .expect("locked purchase order must update");

        let entity = po.id.to_string();
        let before_data = po.to_json();
        let after_data = updated_po.to_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'inventory', 'receive_purchase_order', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({
            "po_id": po.id,
            "po_number": po.po_number,
            "items_count": items.len(),
        });
        emit_erp_event_in_tx(tx, "erp:inventory", "po_received", &event_payload).await?;

        let notice_body = format!("Purchase order {} diterima ({} item).", po.po_number, items.len());
        notify_module_viewers_in_tx(
            tx,
            "inventory",
            ModuleNotice {
                event_type: "po_received",
                title: "PO diterima",
                body: &notice_body,
                exclude_auth_user_id: auth_user_id,
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;

        Ok(updated_po)
    })
    .await;

    let received = match outcome {
        Ok(po) => po,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "purchase_order": received.to_json() })).into_response())
}

struct CreateMovementInput {
    item_id: Uuid,
    warehouse_id: Uuid,
    target_warehouse_id: Option<Uuid>,
    movement_type: String,
    qty: i32,
    unit_cost: Option<i64>,
    note: Option<String>,
}

impl CreateMovementInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let item_id = parse_uuid_field(object, "item_id", &mut field_errors);
        let warehouse_id = parse_uuid_field(object, "warehouse_id", &mut field_errors);
        let target_warehouse_id = parse_patch_uuid(object, "target_warehouse_id", &mut field_errors).flatten();
        let movement_type = parse_required_enum(object, "movement_type", &MOVEMENT_TYPES, &mut field_errors);
        let qty = match object
            .get("qty")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
        {
            Some(q) => Some(q),
            None => {
                field_errors.insert("qty".into(), json!(["Expected integer"]));
                None
            }
        };
        let unit_cost = parse_optional_rupiah(object, "unit_cost", &mut field_errors);
        let note = parse_optional_nullable_string(object, "note", 300, &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        let (item_id, warehouse_id, movement_type, qty) = (
            item_id.expect("validated"),
            warehouse_id.expect("validated"),
            movement_type.expect("validated"),
            qty.expect("validated"),
        );

        let valid_qty = match movement_type.as_str() {
            "adjustment" => qty != 0,
            "transfer" => qty > 0 && target_warehouse_id.is_some() && target_warehouse_id != Some(warehouse_id),
            _ => qty > 0,
        };
        if !valid_qty {
            return Err(json!({
                "formErrors": ["Invalid movement quantity or target warehouse."],
                "fieldErrors": {},
            }));
        }

        Ok(Self {
            item_id,
            warehouse_id,
            target_warehouse_id,
            movement_type,
            qty,
            unit_cost,
            note,
        })
    }
}

struct PoReceiveItem {
    item_id: Uuid,
    qty: i32,
    unit_cost: Option<i64>,
}

fn parse_po_receive_items(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<Vec<PoReceiveItem>> {
    let Some(arr) = object.get(key).and_then(Value::as_array) else {
        field_errors.insert(key.into(), json!(["Expected array of items"]));
        return None;
    };

    let mut items = Vec::with_capacity(arr.len());
    for (idx, entry) in arr.iter().enumerate() {
        let Some(item_obj) = entry.as_object() else {
            field_errors.insert(key.into(), json!([format!("items[{idx}] must be an object")]));
            return None;
        };
        let mut item_err = Map::new();
        let item_id = parse_uuid_field(item_obj, "item_id", &mut item_err);
        let qty = match item_obj
            .get("qty")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .filter(|&q| q > 0)
        {
            Some(q) => Some(q),
            None => {
                item_err.insert("qty".into(), json!(["Expected positive integer"]));
                None
            }
        };
        let unit_cost = parse_optional_rupiah(item_obj, "unit_cost", &mut item_err);
        if !item_err.is_empty() {
            field_errors.insert(key.into(), json!([format!("Invalid item at index {idx}")]));
            return None;
        }
        items.push(PoReceiveItem {
            item_id: item_id.expect("validated"),
            qty: qty.expect("validated"),
            unit_cost,
        });
    }
    Some(items)
}

fn parse_required_trimmed(
    object: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key).and_then(Value::as_str) {
        Some(raw) => {
            let t = raw.trim();
            let c = t.chars().count();
            if (min..=max).contains(&c) {
                Some(t.to_owned())
            } else {
                field_errors.insert(key.into(), json!([format!("Expected {min}..={max} characters")]));
                None
            }
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

fn parse_optional_nullable_email(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<String> {
    match object.get("email") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let email = raw.trim().to_ascii_lowercase();
            let valid = !email.is_empty()
                && !email.contains(char::is_whitespace)
                && match email.split_once('@') {
                    Some((local, domain)) => {
                        !local.is_empty()
                            && !domain.is_empty()
                            && !domain.starts_with('.')
                            && !domain.ends_with('.')
                            && !domain.contains("..")
                            && domain
                                .rsplit_once('.')
                                .is_some_and(|(host, _)| !host.is_empty() && !host.contains('@'))
                    }
                    None => false,
                };
            if valid {
                Some(email)
            } else {
                field_errors.insert("email".into(), json!(["Expected an email address"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert("email".into(), json!(["Expected an email address"]));
            None
        }
    }
}

fn generate_po_number() -> String {
    let date_part = laravel::now().format("%Y%m%d");
    let mut bytes = [0u8; 2];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should provide 2 bytes");
    let num = 1000 + (u16::from_be_bytes(bytes) % 9000);
    format!("PO-{date_part}-{num}")
}

#[derive(db::FromRow)]
struct MovementItemMeta {
    id: Uuid,
    sku: String,
    name: String,
    cost_price: i64,
    min_stock: i32,
}

#[derive(db::FromRow)]
struct WhNameRow {
    id: Uuid,
    name: String,
}

#[derive(db::FromRow)]
struct StockMovementRow {
    id: Uuid,
    item_id: Uuid,
    warehouse_id: Uuid,
    movement_type: String,
    qty_delta: i32,
    unit_cost: i64,
    note: Option<String>,
    created_by: Uuid,
    created_at: Timestamp,
}

impl StockMovementRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "item_id": self.item_id,
            "warehouse_id": self.warehouse_id,
            "movement_type": self.movement_type,
            "qty_delta": self.qty_delta,
            "unit_cost": self.unit_cost.to_string(),
            "note": self.note,
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct ListedMovementRow {
    id: Uuid,
    item_id: Uuid,
    item_name: String,
    sku: String,
    warehouse_id: Uuid,
    warehouse_name: String,
    movement_type: String,
    qty_delta: i32,
    unit_cost: i64,
    note: Option<String>,
    created_by: Uuid,
    created_at: Timestamp,
}

impl ListedMovementRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "item_id": self.item_id,
            "item_name": self.item_name,
            "sku": self.sku,
            "warehouse_id": self.warehouse_id,
            "warehouse_name": self.warehouse_name,
            "movement_type": self.movement_type,
            "qty_delta": self.qty_delta,
            "unit_cost": self.unit_cost.to_string(),
            "note": self.note,
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct SupplierRow {
    id: Uuid,
    name: String,
    email: Option<String>,
    phone: Option<String>,
    address: Option<String>,
    is_active: bool,
    created_at: Timestamp,
}

impl SupplierRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "email": self.email,
            "phone": self.phone,
            "address": self.address,
            "is_active": self.is_active,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct PurchaseOrderRow {
    id: Uuid,
    po_number: String,
    supplier_id: Uuid,
    warehouse_id: Uuid,
    status: String,
    total_amount: i64,
    note: Option<String>,
    created_by: Uuid,
    created_at: Timestamp,
}

impl PurchaseOrderRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "po_number": self.po_number,
            "supplier_id": self.supplier_id,
            "warehouse_id": self.warehouse_id,
            "status": self.status,
            "total_amount": self.total_amount.to_string(),
            "note": self.note,
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct ListedPurchaseOrderRow {
    id: Uuid,
    po_number: String,
    supplier_id: Uuid,
    supplier_name: String,
    warehouse_id: Uuid,
    warehouse_name: String,
    status: String,
    total_amount: i64,
    note: Option<String>,
    created_at: Timestamp,
}

impl ListedPurchaseOrderRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "po_number": self.po_number,
            "supplier_id": self.supplier_id,
            "supplier_name": self.supplier_name,
            "warehouse_id": self.warehouse_id,
            "warehouse_name": self.warehouse_name,
            "status": self.status,
            "total_amount": self.total_amount.to_string(),
            "note": self.note,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}
