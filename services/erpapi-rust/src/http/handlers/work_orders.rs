use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, AnyTransaction};
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

use super::finance_pos::{POS_PAYMENT_METHODS, SaleActor, SaleDraft, SaleLine, book_sale, listed_sale, sale_actor};
use super::print_jobs::{
    parse_optional_bool, parse_optional_i32_range, parse_optional_nullable_string, parse_optional_rupiah,
    parse_patch_uuid, parse_required_string,
};
use super::rbac_employees_input::{body_of, invalid, parse_uuid_field};
use super::service_pricing;
use crate::actions::finance::{into_rejected_response, parse_required_enum, rejected};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

const OPEN_STATUSES: [&str; 3] = ["pending_diagnosis", "in_progress", "ready"];
const STATUSES: [&str; 5] = ["pending_diagnosis", "in_progress", "ready", "invoiced", "cancelled"];
/// Where an open order may go next when nothing is charged.
const NEXT_STATUSES: [&str; 3] = ["in_progress", "ready", "cancelled"];
/// What the cashier can take a job in as.
const TAKEN_AS: [&str; 2] = ["in_progress", "pending_diagnosis"];

#[laravel::query]
pub struct WorkOrderQuery {
    pub status: Option<String>,
    pub limit: Option<String>,
    pub offset: Option<String>,
}

/// `GET /api/finance/pos/work-orders`: the repair orders taken in, newest first.
pub async fn index(
    Authenticated(_user): Authenticated<AuthenticatedEmployee>,
    Query(query): Query<WorkOrderQuery>,
) -> laravel::Result<Response> {
    let status = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|status| !status.is_empty());
    if let Some(status) = status
        && status != "open"
        && !STATUSES.contains(&status)
    {
        return Ok(invalid(
            json!({ "formErrors": [], "fieldErrors": { "status": ["Unknown status"] } }),
        ));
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
    let filter = status.map(str::to_owned);
    let mut rows = db::query!(
        "SELECT w.id, w.wo_number, w.status, w.customer_name, w.customer_phone, w.device_label,
                w.device_serial, w.complaint, w.received_with, w.technician_id,
                t.full_name AS technician_name, w.created_by, c.full_name AS created_by_name,
                w.estimate_min, w.estimate_max, w.sale_id, ps.sale_number, w.cancel_reason,
                w.created_at, w.updated_at, w.invoiced_at,
                COALESCE(sum(i.line_total), 0)::bigint AS total_amount,
                COALESCE(sum(i.minutes), 0)::int AS total_minutes,
                COALESCE(sum(i.difficulty_points), 0)::int AS difficulty_points
         FROM work_orders w
         LEFT JOIN employees t ON t.id = w.technician_id
         LEFT JOIN employees c ON c.id = w.created_by
         LEFT JOIN pos_sales ps ON ps.id = w.sale_id
         LEFT JOIN work_order_items i ON i.work_order_id = w.id
         WHERE ({filter}::text IS NULL
                OR ({filter}::text = 'open' AND w.status IN ('pending_diagnosis', 'in_progress', 'ready'))
                OR w.status = {filter}::text)
         GROUP BY w.id, t.full_name, c.full_name, ps.sale_number
         ORDER BY w.created_at DESC, w.id DESC
         LIMIT {fetch} OFFSET {offset}"
    )
    .select_as::<WorkOrderRow>()
    .await?;

    let has_more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    Ok(no_store(
        StatusCode::OK,
        json!({
            "work_orders": rows.iter().map(WorkOrderRow::to_json).collect::<Vec<_>>(),
            "has_more": has_more,
        }),
    ))
}

/// `GET /api/finance/pos/work-orders/{id}`: one order with its lines and the options priced on them.
pub async fn show(
    Authenticated(_user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid work order id UUID.")));
    };
    let order = db::transaction(async |tx| load_work_order(tx, id).await).await?;
    match order {
        Some(order) => Ok(no_store(StatusCode::OK, json!({ "work_order": order }))),
        None => into_rejected_response(rejected(StatusCode::NOT_FOUND, "Work order tidak ditemukan.")),
    }
}

/// `POST /api/finance/pos/work-orders`: takes a repair in, and charges it when its price is known.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreateWorkOrder::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };
    let actor = sale_actor(&user);
    let outcome = db::transaction(async |tx| {
        if let Some(request_id) = input.request_id
            && let Some(existing) = find_by_request(tx, request_id).await?
        {
            // Sent again: answered with the order it already made, unless it now asks for another.
            if !same_details(tx, existing, &input).await? {
                return Err(rejected(
                    StatusCode::CONFLICT,
                    "Permintaan ini sudah dipakai untuk work order lain.",
                ));
            }
            let order = load_work_order(tx, existing)
                .await?
                .expect("order found by its request id");
            let sale = match order["sale_id"].as_str().and_then(parse_uuid) {
                Some(sale_id) => listed_sale(tx, sale_id).await?,
                None => None,
            };
            return Ok((
                StatusCode::OK,
                json!({ "work_order": order, "sale": sale, "low_stock_alerts": [] }),
            ));
        }

        if let Some(technician) = input.intake.technician_id {
            let known = db::query!("SELECT id FROM employees WHERE id = {technician} AND is_active")
                .select_one_as::<Uuid>()
                .await?;
            if known.is_none() {
                return Err(rejected(StatusCode::NOT_FOUND, "Teknisi tidak ditemukan."));
            }
        }

        let priced = price_lines(tx, &input.lines).await?;
        let totals = totals(&priced);
        if let Some(checkout) = &input.checkout {
            ensure_same_price(checkout.expected_total, totals.total)?;
        }

        let pending = input.status == "pending_diagnosis";
        // A job that turns out free is settled on the spot: there is nothing left to collect.
        let settled = input.checkout.is_some() || (!pending && totals.total == 0);
        let status = input.status.as_str();
        let (estimate_min, estimate_max) = if pending {
            (totals.lowest, totals.highest)
        } else {
            (totals.total, totals.total)
        };

        let wo_number = build_wo_number();
        let created_by = actor.id;
        let request_id = input.request_id;
        let Intake {
            customer_name,
            customer_phone,
            device_label,
            device_serial,
            complaint,
            received_with,
            technician_id,
        } = &input.intake;
        let order = db::query!(
            "INSERT INTO work_orders (
                wo_number, request_id, status, customer_name, customer_phone, device_label, device_serial,
                complaint, received_with, technician_id, estimate_min, estimate_max, created_by
             ) VALUES (
                {wo_number}, {request_id}, {status}, {customer_name}, {customer_phone}, {device_label},
                {device_serial}, {complaint}, {received_with}, {technician_id}, {estimate_min}, {estimate_max},
                {created_by}
             )
             RETURNING id"
        )
        .insert_returning_as::<Uuid>()
        .await?
        .expect("inserted work order must be returned");

        let written = write_lines(tx, order, &priced).await?;
        let booked = match &input.checkout {
            Some(checkout) => charge(tx, &actor, &input.intake.customer_name, &wo_number, &written, checkout).await?,
            None => None,
        };
        if settled {
            close_order(
                tx,
                order,
                booked.as_ref().and_then(|booked| id_of(&booked.sale)),
                estimate_min,
                estimate_max,
            )
            .await?;
        }
        audit(
            tx,
            &actor,
            "work_order_created",
            order,
            Value::Null,
            json!({ "wo_number": wo_number, "status": status }),
        )
        .await?;

        Ok((StatusCode::CREATED, answer(tx, order, booked).await?))
    })
    .await;

    match outcome {
        Ok((status, payload)) => Ok(no_store(status, payload)),
        Err(error) => into_rejected_response(error).or_else(price_changed),
    }
}

/// `POST /api/finance/pos/work-orders/{id}/invoice`: prices the job as it turned out and charges it.
pub async fn invoice(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid work order id UUID.")));
    };
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let lines = read_lines(object, &mut field_errors);
    let checkout = read_checkout(object, &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let actor = sale_actor(&user);
    let outcome = db::transaction(async |tx| {
        if !OPEN_STATUSES.contains(&lock_order(tx, id).await?.as_str()) {
            return Err(rejected(StatusCode::CONFLICT, "Work order ini sudah ditutup."));
        }
        let customer_name = customer_name_of(tx, id).await?;
        let wo_number = wo_number_of(tx, id).await?;

        let priced = price_lines(tx, &lines).await?;
        let totals = totals(&priced);
        if totals.total > 0 && checkout.is_none() {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "Total lebih dari Rp 0 harus dibayar.",
            ));
        }
        if let Some(checkout) = &checkout {
            ensure_same_price(checkout.expected_total, totals.total)?;
        }

        // The job is priced afresh from what the technician found; the first guess gives way to it.
        db::query!(tx, "DELETE FROM work_order_items WHERE work_order_id = {id}")
            .delete()
            .await?;
        let written = write_lines(tx, id, &priced).await?;
        let booked = match &checkout {
            Some(checkout) => charge(tx, &actor, &customer_name, &wo_number, &written, checkout).await?,
            None => None,
        };
        close_order(
            tx,
            id,
            booked.as_ref().and_then(|booked| id_of(&booked.sale)),
            totals.total,
            totals.total,
        )
        .await?;
        audit(
            tx,
            &actor,
            "work_order_invoiced",
            id,
            Value::Null,
            json!({ "total_amount": totals.total.to_string() }),
        )
        .await?;

        Ok((StatusCode::OK, answer(tx, id, booked).await?))
    })
    .await;

    match outcome {
        Ok((status, payload)) => Ok(no_store(status, payload)),
        Err(error) => into_rejected_response(error).or_else(price_changed),
    }
}

/// `POST /api/finance/pos/work-orders/{id}/status`: moves an open order along, or cancels it.
pub async fn status(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid work order id UUID.")));
    };
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };
    let mut field_errors = Map::new();
    let next = parse_required_enum(object, "status", &NEXT_STATUSES, &mut field_errors);
    let reason = parse_optional_nullable_string(object, "cancel_reason", 300, &mut field_errors);
    if next.as_deref() == Some("cancelled") && reason.as_deref().is_none_or(|reason| reason.chars().count() < 3) {
        field_errors.insert("cancel_reason".into(), json!(["Expected 3..=300 characters"]));
    }
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (next, reason) = (next.expect("validated"), reason);

    let actor = sale_actor(&user);
    let outcome = db::transaction(async |tx| {
        let current = lock_order(tx, id).await?;
        if !OPEN_STATUSES.contains(&current.as_str()) {
            return Err(rejected(StatusCode::CONFLICT, "Work order ini sudah ditutup."));
        }
        db::query!(
            tx,
            "UPDATE work_orders SET status = {next}, cancel_reason = {reason}, updated_at = now() WHERE id = {id}"
        )
        .update()
        .await?;
        let action = if next == "cancelled" {
            "work_order_cancelled"
        } else {
            "work_order_status_changed"
        };
        audit(
            tx,
            &actor,
            action,
            id,
            json!({ "status": current }),
            json!({ "status": next }),
        )
        .await?;
        let order = load_work_order(tx, id).await?.expect("work order just written");
        Ok(no_store(StatusCode::OK, json!({ "work_order": order })))
    })
    .await;

    outcome.or_else(into_rejected_response)
}

struct PartInput {
    inventory_item_id: Uuid,
    qty: i32,
}

/// One job on the device: the service and the options the cashier picked for it.
struct LaborInput {
    service_id: Uuid,
    option_ids: Vec<Uuid>,
    customer_supplied_part: bool,
    technician_note: Option<String>,
    parts: Vec<PartInput>,
}

struct LinesInput {
    lines: Vec<LaborInput>,
    /// Products sold with the job that are not fitted on any one service.
    parts: Vec<PartInput>,
}

/// The device and who brought it in.
struct Intake {
    customer_name: String,
    customer_phone: Option<String>,
    device_label: String,
    device_serial: Option<String>,
    complaint: String,
    received_with: Option<String>,
    technician_id: Option<Uuid>,
}

struct Checkout {
    account_id: Uuid,
    payment_method: String,
    paid_amount: Option<i64>,
    warehouse_id: Option<Uuid>,
    /// The total the cashier saw; the server answers 409 when it computes another.
    expected_total: i64,
    /// The QRIS payment the customer paid, when the order is paid by QRIS.
    qris_payment_id: Option<Uuid>,
}

struct CreateWorkOrder {
    request_id: Option<Uuid>,
    status: String,
    intake: Intake,
    lines: LinesInput,
    checkout: Option<Checkout>,
}

impl CreateWorkOrder {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let request_id = parse_patch_uuid(object, "request_id", &mut field_errors).flatten();
        let status = parse_required_enum(object, "status", &TAKEN_AS, &mut field_errors);
        let customer_name = parse_required_string(object, "customer_name", 2, 120, &mut field_errors);
        let customer_phone = parse_optional_nullable_string(object, "customer_phone", 32, &mut field_errors);
        let device_label = parse_required_string(object, "device_label", 2, 120, &mut field_errors);
        let device_serial = parse_optional_nullable_string(object, "device_serial", 80, &mut field_errors);
        let complaint = parse_required_string(object, "complaint", 3, 1000, &mut field_errors);
        let received_with = parse_optional_nullable_string(object, "received_with", 300, &mut field_errors);
        let technician_id = parse_patch_uuid(object, "technician_id", &mut field_errors).flatten();
        let lines = read_lines(object, &mut field_errors);
        let checkout = read_checkout(object, &mut field_errors);
        if status.as_deref() == Some("pending_diagnosis") && checkout.is_some() {
            field_errors.insert(
                "checkout".into(),
                json!(["A job that waits for diagnosis is not paid yet"]),
            );
        }

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }
        let field = |value: Option<String>| value.expect("validated");
        Ok(Self {
            request_id,
            status: field(status),
            intake: Intake {
                customer_name: field(customer_name),
                customer_phone,
                device_label: field(device_label),
                device_serial,
                complaint: field(complaint),
                received_with,
                technician_id,
            },
            lines,
            checkout,
        })
    }
}

fn read_lines(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> LinesInput {
    let mut lines = Vec::new();
    match object.get("lines") {
        Some(Value::Array(entries)) if !entries.is_empty() && entries.len() <= 20 => {
            for (index, entry) in entries.iter().enumerate() {
                let Some(line) = entry.as_object() else {
                    field_errors.insert(format!("lines.{index}"), json!(["Expected an object"]));
                    continue;
                };
                let mut errors = Map::new();
                let service_id = parse_uuid_field(line, "service_id", &mut errors);
                let option_ids = read_option_ids(line, &mut errors);
                let customer_supplied_part =
                    parse_optional_bool(line, "customer_supplied_part", &mut errors).unwrap_or(false);
                let technician_note = parse_optional_nullable_string(line, "technician_note", 500, &mut errors);
                let parts = read_parts(line, &mut errors);
                if customer_supplied_part && parts.as_deref().is_some_and(|parts| !parts.is_empty()) {
                    errors.insert(
                        "parts".into(),
                        json!(["The customer brings the part, so the shop adds none"]),
                    );
                }
                for (field, error) in errors {
                    field_errors.insert(format!("lines.{index}.{field}"), error);
                }
                lines.push(LaborInput {
                    service_id: service_id.unwrap_or_else(Uuid::nil),
                    option_ids: option_ids.unwrap_or_default(),
                    customer_supplied_part,
                    technician_note,
                    parts: parts.unwrap_or_default(),
                });
            }
        }
        _ => {
            field_errors.insert("lines".into(), json!(["Expected 1..=20 lines"]));
        }
    }
    LinesInput {
        lines,
        parts: read_parts(object, field_errors).unwrap_or_default(),
    }
}

fn read_option_ids(line: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<Vec<Uuid>> {
    let ids = match line.get("option_ids") {
        None => Some(Vec::new()),
        Some(Value::Array(ids)) => ids.iter().map(|id| id.as_str().and_then(parse_uuid)).collect(),
        Some(_) => None,
    };
    if ids.is_none() {
        field_errors.insert("option_ids".into(), json!(["Expected an array of UUID"]));
    }
    ids
}

fn read_parts(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<Vec<PartInput>> {
    let entries = match object.get("parts") {
        None | Some(Value::Null) => return Some(Vec::new()),
        Some(Value::Array(entries)) if entries.len() <= 50 => entries,
        Some(Value::Array(_)) => {
            field_errors.insert("parts".into(), json!(["Expected at most 50 parts"]));
            return None;
        }
        Some(_) => {
            field_errors.insert("parts".into(), json!(["Expected an array"]));
            return None;
        }
    };

    let mut parts = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(part) = entry.as_object() else {
            field_errors.insert(format!("parts.{index}"), json!(["Expected an object"]));
            continue;
        };
        let mut errors = Map::new();
        let inventory_item_id = parse_uuid_field(part, "inventory_item_id", &mut errors);
        // One of a part unless the cashier says how many.
        let qty = match part.get("qty") {
            None => Some(1),
            Some(_) => parse_optional_i32_range(part, "qty", 1, 9999, &mut errors),
        };
        if let (Some(inventory_item_id), Some(qty)) = (inventory_item_id, qty) {
            parts.push(PartInput { inventory_item_id, qty });
        }
        for (field, error) in errors {
            field_errors.insert(format!("parts.{index}.{field}"), error);
        }
    }
    Some(parts)
}

fn read_checkout(object: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<Checkout> {
    let checkout = match object.get("checkout") {
        None | Some(Value::Null) => return None,
        Some(Value::Object(checkout)) => checkout,
        Some(_) => {
            field_errors.insert("checkout".into(), json!(["Expected an object"]));
            return None;
        }
    };

    let mut errors = Map::new();
    let account_id = parse_uuid_field(checkout, "account_id", &mut errors);
    let payment_method = parse_required_enum(checkout, "payment_method", &PAYMENT_METHODS, &mut errors);
    // Cash needs the amount handed over; the other methods are settled for exactly the total.
    let paid_amount = match checkout.get("paid_amount") {
        Some(Value::Null) => None,
        _ => parse_optional_rupiah(checkout, "paid_amount", &mut errors),
    };
    let warehouse_id = parse_patch_uuid(checkout, "warehouse_id", &mut errors).flatten();
    let qris_payment_id = parse_patch_uuid(checkout, "qris_payment_id", &mut errors).flatten();
    let expected_total = parse_optional_rupiah(checkout, "expected_total", &mut errors);
    if !checkout.contains_key("expected_total") {
        errors.insert("expected_total".into(), json!(["Required"]));
    }
    for (field, error) in errors {
        field_errors.insert(format!("checkout.{field}"), error);
    }

    Some(Checkout {
        account_id: account_id?,
        payment_method: payment_method?,
        paid_amount,
        warehouse_id,
        expected_total: expected_total?,
        qris_payment_id,
    })
}

const PAYMENT_METHODS: [&str; 4] = POS_PAYMENT_METHODS;

struct PricedPart {
    inventory_item_id: Uuid,
    sku: String,
    name: String,
    unit: String,
    unit_price: i64,
    qty: i32,
    line_total: i64,
}

/// A job with the price its options give, and the parts fitted on it.
struct PricedLabor {
    service_id: Uuid,
    sku: String,
    name: String,
    unit: String,
    base_price: i64,
    unit_price: i64,
    minutes: i32,
    difficulty_points: i32,
    /// What the job comes to with the cheapest and with the dearest choice of options.
    lowest: i64,
    highest: i64,
    customer_supplied_part: bool,
    technician_note: Option<String>,
    modifiers: Vec<Value>,
    parts: Vec<PricedPart>,
}

struct Priced {
    labor: Vec<PricedLabor>,
    parts: Vec<PricedPart>,
}

struct Totals {
    total: i64,
    lowest: i64,
    highest: i64,
}

fn totals(priced: &Priced) -> Totals {
    // Every part counts in each total: the ones fitted on a job, and the ones sold on their own.
    let loose: i128 = priced.parts.iter().map(|part| i128::from(part.line_total)).sum();
    let sum = |of: fn(&PricedLabor) -> i64| -> i64 {
        let labor: i128 = priced
            .labor
            .iter()
            .map(|labor| {
                i128::from(of(labor)) + labor.parts.iter().map(|part| i128::from(part.line_total)).sum::<i128>()
            })
            .sum();
        i64::try_from(labor + loose).unwrap_or(i64::MAX)
    };
    Totals {
        total: sum(|labor| labor.unit_price),
        lowest: sum(|labor| labor.lowest),
        highest: sum(|labor| labor.highest),
    }
}
/// Prices every job from the catalog as it is now, and refuses what cannot be sold.
async fn price_lines(tx: &mut AnyTransaction<'_>, lines: &LinesInput) -> laravel::Result<Priced> {
    let part_ids: BTreeSet<Uuid> = lines
        .parts
        .iter()
        .chain(lines.lines.iter().flat_map(|line| line.parts.iter()))
        .map(|part| part.inventory_item_id)
        .collect();
    let mut catalog = BTreeMap::new();
    if !part_ids.is_empty() {
        let ids_csv = part_ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
        for row in db::query!(
            tx,
            "SELECT id, sku, name, unit, sell_price, base_minutes, difficulty_points, is_active, item_type
             FROM inventory_items
             WHERE id = ANY(string_to_array({ids_csv}, ',')::uuid[])"
        )
        .select_as::<CatalogRow>()
        .await?
        {
            catalog.insert(row.id, row);
        }
    }

    let price_part = |part: &PartInput| -> laravel::Result<PricedPart> {
        let Some(row) = catalog.get(&part.inventory_item_id) else {
            return Err(rejected(StatusCode::NOT_FOUND, "Sparepart tidak ditemukan."));
        };
        if !row.is_active {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Sparepart {} sedang dinonaktifkan.", row.name),
            ));
        }
        if row.item_type != "product" {
            return Err(rejected(StatusCode::BAD_REQUEST, format!("{} bukan produk.", row.name)));
        }
        Ok(PricedPart {
            inventory_item_id: row.id,
            sku: row.sku.clone(),
            name: row.name.clone(),
            unit: row.unit.clone(),
            unit_price: row.sell_price,
            qty: part.qty,
            line_total: row.sell_price * i64::from(part.qty),
        })
    };

    let mut labor = Vec::new();
    for line in &lines.lines {
        let service_id = line.service_id;
        let Some(service) = db::query!(
            tx,
            "SELECT id, sku, name, unit, sell_price, base_minutes, difficulty_points, is_active, item_type
             FROM inventory_items
             WHERE id = {service_id}"
        )
        .select_one_as::<CatalogRow>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Layanan tidak ditemukan."));
        };
        if !service.is_active {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("Layanan {} sedang dinonaktifkan.", service.name),
            ));
        }
        if service.item_type != "service" {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                format!("{} bukan jasa.", service.name),
            ));
        }

        let groups = service_pricing::groups(tx, Some(service.id), false).await?;
        let option_ids: Vec<String> = line.option_ids.iter().map(ToString::to_string).collect();
        let priced = service_pricing::price(
            service.sell_price,
            service.base_minutes,
            service.difficulty_points,
            &groups,
            &option_ids,
        )?;
        let (lowest, highest) = service_pricing::range(service.sell_price, &groups);
        let parts = line.parts.iter().map(price_part).collect::<laravel::Result<Vec<_>>>()?;
        labor.push(PricedLabor {
            service_id: service.id,
            sku: service.sku,
            name: service.name,
            unit: service.unit,
            base_price: service.sell_price,
            unit_price: money(&priced["unit_price"]),
            minutes: count(&priced["minutes"]),
            difficulty_points: count(&priced["difficulty_points"]),
            lowest,
            highest,
            customer_supplied_part: line.customer_supplied_part,
            technician_note: line.technician_note.clone(),
            modifiers: priced["modifiers"].as_array().cloned().unwrap_or_default(),
            parts,
        });
    }

    let parts = lines
        .parts
        .iter()
        .map(price_part)
        .collect::<laravel::Result<Vec<_>>>()?;
    Ok(Priced { labor, parts })
}

/// Writes the lines on the order with a copy of every option, and hands back each line as a sale line.
async fn write_lines(
    tx: &mut AnyTransaction<'_>,
    order: Uuid,
    priced: &Priced,
) -> laravel::Result<Vec<(Uuid, SaleLine)>> {
    let mut written = Vec::new();
    let mut sort_order = 0;
    for labor in &priced.labor {
        let (service_id, sku, name) = (labor.service_id, labor.sku.as_str(), labor.name.as_str());
        let (base_price, unit_price) = (labor.base_price, labor.unit_price);
        let (customer_supplied_part, minutes, difficulty_points) =
            (labor.customer_supplied_part, labor.minutes, labor.difficulty_points);
        let technician_note = labor.technician_note.as_deref();
        let item = db::query!(
            tx,
            "INSERT INTO work_order_items (
                work_order_id, line_kind, inventory_item_id, sku, item_name, base_price, unit_price,
                line_total, customer_supplied_part, minutes, difficulty_points, technician_note, sort_order
             ) VALUES (
                {order}, 'service_labor', {service_id}, {sku}, {name}, {base_price}, {unit_price},
                {unit_price}, {customer_supplied_part}, {minutes}, {difficulty_points}, {technician_note},
                {sort_order}
             )
             RETURNING id"
        )
        .insert_returning_as::<Uuid>()
        .await?
        .expect("inserted work order line must be returned");
        sort_order += 1;

        write_modifiers(tx, item, &labor.modifiers).await?;
        written.push((
            item,
            SaleLine {
                inventory_item_id: Some(labor.service_id),
                sku: Some(labor.sku.clone()),
                item_name: labor.name.clone(),
                unit: Some(labor.unit.clone()),
                qty: 1,
                unit_price: labor.unit_price,
                work_order_item_id: Some(item),
                modifiers: api_modifiers(&labor.modifiers),
            },
        ));
        written.extend(write_parts(tx, order, Some(item), &labor.parts, &mut sort_order).await?);
    }
    written.extend(write_parts(tx, order, None, &priced.parts, &mut sort_order).await?);
    Ok(written)
}

async fn write_parts(
    tx: &mut AnyTransaction<'_>,
    order: Uuid,
    labor_item: Option<Uuid>,
    parts: &[PricedPart],
    sort_order: &mut i32,
) -> laravel::Result<Vec<(Uuid, SaleLine)>> {
    let mut written = Vec::new();
    for part in parts {
        let (inventory_item_id, qty) = (part.inventory_item_id, part.qty);
        let (sku, name) = (part.sku.as_str(), part.name.as_str());
        let (unit_price, line_total) = (part.unit_price, part.line_total);
        let position = *sort_order;
        let item = db::query!(
            tx,
            "INSERT INTO work_order_items (
                work_order_id, line_kind, inventory_item_id, labor_item_id, sku, item_name, qty,
                unit_price, line_total, sort_order
             ) VALUES (
                {order}, 'sparepart', {inventory_item_id}, {labor_item}, {sku}, {name}, {qty},
                {unit_price}, {line_total}, {position}
             )
             RETURNING id"
        )
        .insert_returning_as::<Uuid>()
        .await?
        .expect("inserted work order part must be returned");
        *sort_order += 1;
        written.push((
            item,
            SaleLine {
                inventory_item_id: Some(part.inventory_item_id),
                sku: Some(part.sku.clone()),
                item_name: part.name.clone(),
                unit: Some(part.unit.clone()),
                qty: part.qty,
                unit_price: part.unit_price,
                work_order_item_id: Some(item),
                modifiers: Vec::new(),
            },
        ));
    }
    Ok(written)
}

async fn write_modifiers(tx: &mut AnyTransaction<'_>, item: Uuid, modifiers: &[Value]) -> laravel::Result<()> {
    for (index, modifier) in modifiers.iter().enumerate() {
        let text = |field: &str| modifier[field].as_str().unwrap_or_default().to_owned();
        let option_id = text("modifier_option_id");
        let group_name = text("group_name");
        let option_name = text("option_name");
        let adjustment_type = text("adjustment_type");
        let (amount, price_delta) = (money(&modifier["amount"]), money(&modifier["price_delta"]));
        let (extra_minutes, difficulty_points) =
            (count(&modifier["extra_minutes"]), count(&modifier["difficulty_points"]));
        let percent_bp = count(&modifier["percent_bp"]);
        let sort_order = i32::try_from(index).unwrap_or(i32::MAX);
        db::query!(
            tx,
            "INSERT INTO work_order_item_modifiers (
                work_order_item_id, modifier_option_id, group_name, option_name, adjustment_type,
                amount, percent_bp, price_delta, extra_minutes, difficulty_points, sort_order
             ) VALUES (
                {item}, {option_id}::uuid, {group_name}, {option_name}, {adjustment_type},
                {amount}, {percent_bp}, {price_delta}, {extra_minutes}, {difficulty_points}, {sort_order}
             )"
        )
        .insert()
        .await?;
    }
    Ok(())
}

struct Booked {
    sale: Value,
    low_stock_alerts: Value,
}

/// Charges the order through the cashier's sale, the one place money of a checkout is counted.
async fn charge(
    tx: &mut AnyTransaction<'_>,
    actor: &SaleActor<'_>,
    customer_name: &str,
    wo_number: &str,
    written: &[(Uuid, SaleLine)],
    checkout: &Checkout,
) -> laravel::Result<Option<Booked>> {
    // Lines worth nothing stay on the order; a sale only holds what is charged for.
    let items: Vec<SaleLine> = written
        .iter()
        .filter(|(_, line)| line.unit_price > 0)
        .map(|(_, line)| line.clone())
        .collect();
    if items.is_empty() {
        return Ok(None);
    }
    let payload = book_sale(
        tx,
        actor,
        SaleDraft {
            warehouse_id: checkout.warehouse_id,
            account_id: checkout.account_id,
            customer_name: Some(customer_name.to_owned()),
            payment_method: checkout.payment_method.clone(),
            discount_type: "none".to_owned(),
            discount_value: 0,
            tax_percent: 0,
            paid_amount: checkout.paid_amount,
            note: Some(format!("Work order {wo_number}")),
            items,
            qris_payment_id: checkout.qris_payment_id,
        },
    )
    .await?;
    Ok(Some(Booked {
        sale: payload["sale"].clone(),
        low_stock_alerts: payload["low_stock_alerts"].clone(),
    }))
}

async fn answer(tx: &mut AnyTransaction<'_>, order: Uuid, booked: Option<Booked>) -> laravel::Result<Value> {
    let (sale, low_stock_alerts) = match booked {
        Some(booked) => (Some(booked.sale), booked.low_stock_alerts),
        None => (None, json!([])),
    };
    Ok(json!({
        "work_order": load_work_order(tx, order).await?.expect("work order just written"),
        "sale": sale,
        "low_stock_alerts": low_stock_alerts,
    }))
}

async fn close_order(
    tx: &mut AnyTransaction<'_>,
    order: Uuid,
    sale_id: Option<Uuid>,
    estimate_min: i64,
    estimate_max: i64,
) -> laravel::Result<()> {
    db::query!(
        tx,
        "UPDATE work_orders
         SET status = 'invoiced', sale_id = {sale_id}, estimate_min = {estimate_min},
             estimate_max = {estimate_max}, updated_at = now(), invoiced_at = now()
         WHERE id = {order}"
    )
    .update()
    .await?;
    Ok(())
}

async fn audit(
    tx: &mut AnyTransaction<'_>,
    actor: &SaleActor<'_>,
    action: &str,
    order: Uuid,
    before: Value,
    after: Value,
) -> laravel::Result<()> {
    let (actor_id, platform) = (actor.id, actor.platform);
    let entity = order.to_string();
    db::query!(
        tx,
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
         VALUES ({actor_id}, {platform}, 'finance', {action}, {entity}, {before}, {after})"
    )
    .insert()
    .await?;
    Ok(())
}

async fn lock_order(tx: &mut AnyTransaction<'_>, order: Uuid) -> laravel::Result<String> {
    db::query!(tx, "SELECT status FROM work_orders WHERE id = {order} FOR UPDATE")
        .select_one_as::<String>()
        .await?
        .ok_or_else(|| rejected(StatusCode::NOT_FOUND, "Work order tidak ditemukan."))
}

async fn customer_name_of(tx: &mut AnyTransaction<'_>, order: Uuid) -> laravel::Result<String> {
    Ok(
        db::query!(tx, "SELECT customer_name FROM work_orders WHERE id = {order}")
            .select_one_as::<String>()
            .await?
            .expect("work order locked a moment ago"),
    )
}

async fn wo_number_of(tx: &mut AnyTransaction<'_>, order: Uuid) -> laravel::Result<String> {
    Ok(db::query!(tx, "SELECT wo_number FROM work_orders WHERE id = {order}")
        .select_one_as::<String>()
        .await?
        .expect("work order locked a moment ago"))
}

async fn find_by_request(tx: &mut AnyTransaction<'_>, request_id: Uuid) -> laravel::Result<Option<Uuid>> {
    db::query!(tx, "SELECT id FROM work_orders WHERE request_id = {request_id}")
        .select_one_as::<Uuid>()
        .await
}

/// What an order was taken in as, without the status or the payment: those may change afterwards
/// while the order stays the same one.
#[derive(PartialEq)]
struct Details {
    intake: [Option<String>; 6],
    lines: Vec<LineDetails>,
    parts: Vec<(Uuid, i32)>,
}

#[derive(PartialEq)]
struct LineDetails {
    service_id: Uuid,
    option_ids: Vec<String>,
    customer_supplied_part: bool,
    technician_note: Option<String>,
    parts: Vec<(Uuid, i32)>,
}

/// Whether the request on hand is the one this order was made from.
async fn same_details(tx: &mut AnyTransaction<'_>, order: Uuid, input: &CreateWorkOrder) -> laravel::Result<bool> {
    let intake = db::query!(
        tx,
        "SELECT customer_name, customer_phone, device_label, device_serial, complaint, received_with
         FROM work_orders WHERE id = {order}"
    )
    .select_one_as::<StoredIntake>()
    .await?
    .expect("order found by its request id");
    let rows = db::query!(
        tx,
        "SELECT i.id, i.line_kind, i.inventory_item_id, i.labor_item_id, i.customer_supplied_part,
                i.technician_note, i.qty,
                (SELECT string_agg(m.modifier_option_id::text, ',' ORDER BY m.modifier_option_id::text)
                 FROM work_order_item_modifiers m WHERE m.work_order_item_id = i.id) AS option_ids
         FROM work_order_items i
         WHERE i.work_order_id = {order}
         ORDER BY i.sort_order, i.id"
    )
    .select_as::<StoredLine>()
    .await?;

    let sorted = |mut parts: Vec<(Uuid, i32)>| {
        parts.sort();
        parts
    };
    let mut fitted: BTreeMap<Uuid, Vec<(Uuid, i32)>> = BTreeMap::new();
    for row in rows.iter().filter(|row| row.line_kind == "sparepart") {
        let part = (row.inventory_item_id.unwrap_or_default(), row.qty);
        if let Some(labor) = row.labor_item_id {
            fitted.entry(labor).or_default().push(part);
        }
    }
    let stored = Details {
        intake: [
            Some(intake.customer_name.clone()),
            intake.customer_phone.clone(),
            Some(intake.device_label.clone()),
            intake.device_serial.clone(),
            Some(intake.complaint.clone()),
            intake.received_with.clone(),
        ],
        lines: rows
            .iter()
            .filter(|row| row.line_kind == "service_labor")
            .map(|row| LineDetails {
                service_id: row.inventory_item_id.unwrap_or_default(),
                option_ids: row
                    .option_ids
                    .clone()
                    .map(|ids| ids.split(',').map(str::to_owned).collect())
                    .unwrap_or_default(),
                customer_supplied_part: row.customer_supplied_part,
                technician_note: row.technician_note.clone(),
                parts: sorted(fitted.get(&row.id).cloned().unwrap_or_default()),
            })
            .collect(),
        parts: sorted(
            rows.iter()
                .filter(|row| row.line_kind == "sparepart" && row.labor_item_id.is_none())
                .map(|row| (row.inventory_item_id.unwrap_or_default(), row.qty))
                .collect(),
        ),
    };
    let Intake {
        customer_name,
        customer_phone,
        device_label,
        device_serial,
        complaint,
        received_with,
        technician_id: _,
    } = &input.intake;
    let requested = Details {
        intake: [
            Some(customer_name.clone()),
            customer_phone.clone(),
            Some(device_label.clone()),
            device_serial.clone(),
            Some(complaint.clone()),
            received_with.clone(),
        ],
        lines: input
            .lines
            .lines
            .iter()
            .map(|line| LineDetails {
                service_id: line.service_id,
                option_ids: {
                    let mut ids: Vec<String> = line.option_ids.iter().map(ToString::to_string).collect();
                    ids.sort();
                    ids
                },
                customer_supplied_part: line.customer_supplied_part,
                technician_note: line.technician_note.clone(),
                parts: sorted(
                    line.parts
                        .iter()
                        .map(|part| (part.inventory_item_id, part.qty))
                        .collect(),
                ),
            })
            .collect(),
        parts: sorted(
            input
                .lines
                .parts
                .iter()
                .map(|part| (part.inventory_item_id, part.qty))
                .collect(),
        ),
    };
    Ok(stored == requested)
}

/// Set when the cashier's total no longer matches the catalog, so the page reloads the catalog.
#[derive(Debug)]
struct PriceChanged {
    expected_total: i64,
    actual_total: i64,
}

impl std::fmt::Display for PriceChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Harga berubah sejak dihitung.")
    }
}

impl std::error::Error for PriceChanged {}

fn ensure_same_price(expected: i64, actual: i64) -> laravel::Result<()> {
    if expected == actual {
        Ok(())
    } else {
        Err(laravel::Error::new(
            StatusCode::CONFLICT,
            PriceChanged {
                expected_total: expected,
                actual_total: actual,
            },
        ))
    }
}

/// Answers a changed price with both totals, so the cashier can see how far off the page was.
fn price_changed(error: laravel::Error) -> Result<Response, laravel::Error> {
    // The totals are copied out first: the error itself is handed on when it is not this one.
    let changed = error
        .chain()
        .next()
        .and_then(|cause| cause.downcast_ref::<PriceChanged>())
        .map(|changed| (changed.expected_total, changed.actual_total));
    match changed {
        Some((expected_total, actual_total)) => Ok(no_store(
            StatusCode::CONFLICT,
            json!({
                "error": "Harga berubah sejak dihitung. Muat ulang katalog.",
                "expected_total": expected_total,
                "actual_total": actual_total,
            }),
        )),
        None => Err(error),
    }
}
fn id_of(value: &Value) -> Option<Uuid> {
    value["id"].as_str().and_then(parse_uuid)
}

fn build_wo_number() -> String {
    let ymd = laravel::now()
        .in_tz("Asia/Jakarta")
        .expect("Asia/Jakarta timezone should exist")
        .format("%y%m%d");
    let mut bytes = [0u8; 2];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should provide 2 bytes");
    let suffix: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    format!("WO-{ymd}-{suffix}")
}

fn money(value: &Value) -> i64 {
    value.as_i64().unwrap_or_default()
}

fn count(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap_or_default()).unwrap_or_default()
}

/// The options as the API prints them: money in strings.
fn api_modifiers(modifiers: &[Value]) -> Vec<Value> {
    modifiers
        .iter()
        .map(|modifier| {
            let mut modifier = modifier.clone();
            modifier["amount"] = json!(money(&modifier["amount"]).to_string());
            modifier["price_delta"] = json!(money(&modifier["price_delta"]).to_string());
            modifier
        })
        .collect()
}

fn no_store(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().expect("valid cache-control header"));
    response
}

async fn load_work_order(tx: &mut AnyTransaction<'_>, order: Uuid) -> laravel::Result<Option<Value>> {
    let Some(row) = db::query!(
        tx,
        "SELECT w.id, w.wo_number, w.status, w.customer_name, w.customer_phone, w.device_label,
                w.device_serial, w.complaint, w.received_with, w.technician_id,
                t.full_name AS technician_name, w.created_by, c.full_name AS created_by_name,
                w.estimate_min, w.estimate_max, w.sale_id, ps.sale_number, w.cancel_reason,
                w.created_at, w.updated_at, w.invoiced_at,
                COALESCE(sum(i.line_total), 0)::bigint AS total_amount,
                COALESCE(sum(i.minutes), 0)::int AS total_minutes,
                COALESCE(sum(i.difficulty_points), 0)::int AS difficulty_points
         FROM work_orders w
         LEFT JOIN employees t ON t.id = w.technician_id
         LEFT JOIN employees c ON c.id = w.created_by
         LEFT JOIN pos_sales ps ON ps.id = w.sale_id
         LEFT JOIN work_order_items i ON i.work_order_id = w.id
         WHERE w.id = {order}
         GROUP BY w.id, t.full_name, c.full_name, ps.sale_number"
    )
    .select_one_as::<WorkOrderRow>()
    .await?
    else {
        return Ok(None);
    };

    let items = db::query!(
        tx,
        "SELECT i.id, i.line_kind, i.inventory_item_id, i.labor_item_id, i.sku, i.item_name, i.qty,
                i.base_price, i.unit_price, i.line_total, i.customer_supplied_part, i.minutes,
                i.difficulty_points, i.technician_note,
                COALESCE(json_agg(json_build_object(
                    'modifier_option_id', m.modifier_option_id, 'group_name', m.group_name,
                    'option_name', m.option_name, 'adjustment_type', m.adjustment_type,
                    'amount', m.amount::text, 'percent_bp', m.percent_bp, 'price_delta', m.price_delta::text,
                    'extra_minutes', m.extra_minutes, 'difficulty_points', m.difficulty_points
                ) ORDER BY m.sort_order) FILTER (WHERE m.id IS NOT NULL), '[]'::json) AS modifiers
         FROM work_order_items i
         LEFT JOIN work_order_item_modifiers m ON m.work_order_item_id = i.id
         WHERE i.work_order_id = {order}
         GROUP BY i.id
         ORDER BY i.sort_order, i.id"
    )
    .select_as::<WorkOrderItemRow>()
    .await?;

    let mut json = row.to_json();
    json["items"] = Value::Array(items.iter().map(WorkOrderItemRow::to_json).collect());
    Ok(Some(json))
}

#[derive(db::FromRow)]
struct CatalogRow {
    id: Uuid,
    sku: String,
    name: String,
    unit: String,
    sell_price: i64,
    base_minutes: i32,
    difficulty_points: i32,
    is_active: bool,
    item_type: String,
}

#[derive(db::FromRow)]
struct StoredIntake {
    customer_name: String,
    customer_phone: Option<String>,
    device_label: String,
    device_serial: Option<String>,
    complaint: String,
    received_with: Option<String>,
}

#[derive(db::FromRow)]
struct StoredLine {
    id: Uuid,
    line_kind: String,
    inventory_item_id: Option<Uuid>,
    labor_item_id: Option<Uuid>,
    customer_supplied_part: bool,
    technician_note: Option<String>,
    qty: i32,
    option_ids: Option<String>,
}

#[derive(db::FromRow)]
struct WorkOrderRow {
    id: Uuid,
    wo_number: String,
    status: String,
    customer_name: String,
    customer_phone: Option<String>,
    device_label: String,
    device_serial: Option<String>,
    complaint: String,
    received_with: Option<String>,
    technician_id: Option<Uuid>,
    technician_name: Option<String>,
    created_by_name: Option<String>,
    estimate_min: i64,
    estimate_max: i64,
    total_amount: i64,
    total_minutes: i32,
    difficulty_points: i32,
    sale_id: Option<Uuid>,
    sale_number: Option<String>,
    cancel_reason: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
    invoiced_at: Option<Timestamp>,
}

impl WorkOrderRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "wo_number": self.wo_number,
            "status": self.status,
            "customer_name": self.customer_name,
            "customer_phone": self.customer_phone,
            "device_label": self.device_label,
            "device_serial": self.device_serial,
            "complaint": self.complaint,
            "received_with": self.received_with,
            "technician_id": self.technician_id,
            "technician_name": self.technician_name,
            "created_by_name": self.created_by_name,
            "estimate_min": self.estimate_min.to_string(),
            "estimate_max": self.estimate_max.to_string(),
            "total_amount": self.total_amount.to_string(),
            "total_minutes": self.total_minutes,
            "difficulty_points": self.difficulty_points,
            "sale_id": self.sale_id,
            "sale_number": self.sale_number,
            "cancel_reason": self.cancel_reason,
            "created_at": format!("{:.3}", self.created_at),
            "updated_at": format!("{:.3}", self.updated_at),
            "invoiced_at": self.invoiced_at.map(|at| format!("{at:.3}")),
        })
    }
}

#[derive(db::FromRow)]
struct WorkOrderItemRow {
    id: Uuid,
    line_kind: String,
    inventory_item_id: Option<Uuid>,
    labor_item_id: Option<Uuid>,
    sku: Option<String>,
    item_name: String,
    qty: i32,
    base_price: i64,
    unit_price: i64,
    line_total: i64,
    customer_supplied_part: bool,
    minutes: i32,
    difficulty_points: i32,
    technician_note: Option<String>,
    #[db(json)]
    modifiers: Vec<Value>,
}

impl WorkOrderItemRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "line_kind": self.line_kind,
            "inventory_item_id": self.inventory_item_id,
            "labor_item_id": self.labor_item_id,
            "sku": self.sku,
            "item_name": self.item_name,
            "qty": self.qty,
            "base_price": self.base_price.to_string(),
            "unit_price": self.unit_price.to_string(),
            "line_total": self.line_total.to_string(),
            "customer_supplied_part": self.customer_supplied_part,
            "minutes": self.minutes,
            "difficulty_points": self.difficulty_points,
            "technician_note": self.technician_note,
            "modifiers": self.modifiers,
        })
    }
}
