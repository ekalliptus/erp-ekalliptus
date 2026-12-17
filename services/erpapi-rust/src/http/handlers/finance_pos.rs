use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{db, http::Request};
use serde_json::{Map, Value, json};

use super::agent_storage::upload_and_sign_download;
use super::finance_accounts::FinanceAccountRow;
use super::service_pricing;
use crate::actions::finance::{
    LockedAccount, ModuleNotice, build_pos_sale_number, compute_pos_discount, into_rejected_response,
    notify_module_viewers_in_tx, parse_optional_nullable_positive_rupiah, parse_positive_rupiah_value,
    parse_required_enum, rejected,
};
use crate::actions::finance_pdf::{PosReceiptItemInput, PosReceiptPdfInput, generate_pos_receipt_pdf};
use crate::actions::qris;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::config::services::Payments;
use crate::http::guards::AuthenticatedEmployee;
use crate::http::handlers::print_jobs::{
    parse_optional_enum, parse_optional_i32_range, parse_optional_nullable_string, parse_optional_rupiah,
    parse_patch_uuid,
};
use crate::http::handlers::rbac_employees_input::{body_of, invalid, parse_uuid_field};
use crate::models::print_device::parse_uuid;
use crate::models::print_job::format_rupiah;

pub(super) const POS_PAYMENT_METHODS: [&str; 4] = ["cash", "qris", "transfer", "ewallet"];
const POS_DISCOUNT_TYPES: [&str; 3] = ["none", "amount", "percent"];
const SIGNED_URL_TTL_SECONDS: i64 = 3600;

/// Payment method, how it is named to the cashier, the account kinds that can hold it (best
/// first), and how those kinds are named together.
///
/// The same rule as `accountFor` in `packages/contracts/src/pos.ts` and `accountIdFor` in the
/// Flutter app's `pos_catalog.dart`; keep the three alike.
const ACCOUNT_KINDS_FOR_METHOD: [(&str, &str, &[&str], &str); 4] = [
    ("cash", "tunai", &["cash"], "kas"),
    ("qris", "QRIS", &["qris", "bank"], "QRIS atau bank"),
    ("transfer", "transfer", &["bank"], "bank"),
    ("ewallet", "e-wallet", &["ewallet", "bank"], "e-wallet atau bank"),
];

fn account_kinds_for(method: &str) -> Option<(&'static str, &'static [&'static str], &'static str)> {
    ACCOUNT_KINDS_FOR_METHOD
        .iter()
        .find(|(candidate, ..)| *candidate == method)
        .map(|(_, named, kinds, kinds_named)| (*named, *kinds, *kinds_named))
}

#[derive(db::FromRow)]
struct AccountKind {
    #[db(rename = "type")]
    account_type: String,
}

#[derive(db::FromRow)]
struct QrisPaymentLock {
    amount: i64,
    unique_code: i32,
    status: String,
    sale_id: Option<Uuid>,
}

#[laravel::query]
pub struct PosSalesQuery {
    pub status: Option<String>,
    pub payment_method: Option<String>,
    pub limit: Option<i64>,
}

#[laravel::query]
pub struct PosQrisQuery {
    pub amount: Option<String>,
}

/// The largest bill a QRIS is made for; well above any sale, and short enough for tag 54.
const MAX_QRIS_AMOUNT: u64 = 10_000_000_000;

/// `GET /api/finance/pos/qris?amount=`: the shop's QRIS carrying the exact amount, so the customer's
/// wallet app fills it in. Nothing is recorded; the sale is booked as usual once the money is in.
pub async fn qris(Query(query): Query<PosQrisQuery>) -> laravel::Result<Response> {
    let amount = query
        .amount
        .as_deref()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|amount| (1..=MAX_QRIS_AMOUNT).contains(amount));
    let Some(amount) = amount else {
        return Ok(invalid(
            json!({ "formErrors": [], "fieldErrors": { "amount": ["Expected a whole rupiah from 1"] } }),
        ));
    };
    let config = laravel::config();
    let static_qris = config.section::<Payments>().static_qris.clone().unwrap_or_default();
    let dynamic = qris::validate_static(&static_qris).and_then(|()| qris::to_dynamic(&static_qris, amount));
    let Ok(dynamic) = dynamic else {
        return Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "QRIS toko belum diatur. Hubungi Owner." })),
        )
            .into_response());
    };
    let tags = qris::parse(&dynamic).unwrap_or_default();
    let tag = |wanted: &str| tags.iter().find(|(t, _)| t == wanted).map(|(_, v)| v.clone());
    Ok(Json(json!({
        "qris": dynamic,
        "amount": amount,
        "merchant_name": tag("59"),
        "merchant_city": tag("60"),
    }))
    .into_response())
}

/// `GET /api/finance/pos/catalog`: warehouses, active accounts, and active inventory products with per-warehouse stocks.
pub async fn catalog() -> laravel::Result<Json<Value>> {
    let wh_rows = db::query!("SELECT id, name, address, is_default FROM warehouses ORDER BY is_default DESC, name ASC")
        .select_as::<WarehouseRow>()
        .await?;

    let acc_rows = db::query!("SELECT * FROM finance_accounts WHERE is_active = true ORDER BY name ASC")
        .select_as::<FinanceAccountRow>()
        .await?;

    let item_rows = db::query!(
        "SELECT id, sku, barcode, name, unit, cost_price, sell_price, min_stock, image_object_key, is_active, item_type, allow_custom_price, created_at
         FROM inventory_items WHERE is_active = true ORDER BY name ASC"
    )
    .select_as::<InventoryItemRow>()
    .await?;

    let stock_rows = db::query!("SELECT item_id, warehouse_id, qty FROM inventory_stocks")
        .select_as::<InventoryStockRow>()
        .await?;

    let mut stock_map: BTreeMap<Uuid, Map<String, Value>> = BTreeMap::new();
    for row in stock_rows {
        stock_map
            .entry(row.item_id)
            .or_default()
            .insert(row.warehouse_id.to_string(), json!(row.qty));
    }

    let default_warehouse_id = wh_rows
        .iter()
        .find(|w| w.is_default)
        .or_else(|| wh_rows.first())
        .map(|w| w.id);

    let products: Vec<Value> = item_rows
        .iter()
        .map(|item| {
            let stocks_by_wh = stock_map.get(&item.id).cloned().unwrap_or_default();
            let total_stock: i64 = stocks_by_wh.values().filter_map(Value::as_i64).sum();
            let mut val = item.to_json();
            val["stocks_by_warehouse"] = Value::Object(stocks_by_wh);
            val["total_stock"] = json!(total_stock);
            val
        })
        .collect();
    let mut products = products;
    service_pricing::enrich_catalog(&mut products).await?;

    Ok(Json(json!({
        "warehouses": wh_rows,
        "default_warehouse_id": default_warehouse_id,
        "accounts": acc_rows.iter().map(FinanceAccountRow::to_json).collect::<Vec<_>>(),
        "products": products,
        "percent_basis": "base",
    })))
}

/// `GET /api/finance/pos/sales`: lists filtered POS sales with line items and Jakarta today report.
pub async fn sales_index(Query(query): Query<PosSalesQuery>) -> laravel::Result<Json<Value>> {
    let status_filter = query.status.as_deref().filter(|s| matches!(*s, "completed" | "void"));
    let method_filter = query
        .payment_method
        .as_deref()
        .filter(|s| POS_PAYMENT_METHODS.contains(s));
    let limit = query.limit.filter(|&l| l > 0).unwrap_or(80).min(200);

    let sales_rows = db::query!(
        "SELECT ps.id, ps.sale_number, ps.warehouse_id, w.name AS warehouse_name,
                ps.account_id, a.name AS account_name, ps.finance_transaction_id,
                ps.cashier_id, e.full_name AS cashier_name, ps.customer_name,
                ps.payment_method, ps.subtotal, ps.discount_type, ps.discount_value,
                ps.discount_amount, ps.tax_percent, ps.tax_amount, ps.total_amount,
                ps.paid_amount, ps.change_amount, ps.status, ps.note, ps.void_reason,
                ps.voided_at, ps.created_at
         FROM pos_sales ps
         JOIN employees e ON e.id = ps.cashier_id
         JOIN finance_accounts a ON a.id = ps.account_id
         LEFT JOIN warehouses w ON w.id = ps.warehouse_id
         WHERE ({status_filter}::text IS NULL OR ps.status = {status_filter}::text)
           AND ({method_filter}::text IS NULL OR ps.payment_method = {method_filter}::text)
         ORDER BY ps.created_at DESC
         LIMIT {limit}"
    )
    .select_as::<ListedPosSaleRow>()
    .await?;

    let mut items_by_sale: BTreeMap<Uuid, Vec<Value>> = BTreeMap::new();
    if !sales_rows.is_empty() {
        let ids_csv = sales_rows
            .iter()
            .map(|s| s.id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let item_rows =
            db::query!("SELECT * FROM pos_sale_items WHERE sale_id = ANY(string_to_array({ids_csv}, ',')::uuid[])")
                .select_as::<PosSaleItemRow>()
                .await?;
        let modifiers = sale_item_modifiers(&ids_csv).await?;

        for item in item_rows {
            let mut line = item.to_json();
            line["modifiers"] = Value::Array(modifiers.get(&item.id).cloned().unwrap_or_default());
            items_by_sale.entry(item.sale_id).or_default().push(line);
        }
    }

    let today_ymd = laravel::now()
        .in_tz("Asia/Jakarta")
        .expect("Asia/Jakarta timezone should exist")
        .format("%Y-%m-%d");

    let agg = db::query!(
        "SELECT
            coalesce(sum(CASE WHEN status = 'completed' AND to_char(created_at AT TIME ZONE 'Asia/Jakarta', 'YYYY-MM-DD') = {today_ymd} THEN total_amount ELSE 0 END), 0)::text AS today_revenue,
            count(*) FILTER (WHERE status = 'completed' AND to_char(created_at AT TIME ZONE 'Asia/Jakarta', 'YYYY-MM-DD') = {today_ymd})::int AS today_count,
            coalesce(sum(CASE WHEN status = 'completed' THEN total_amount ELSE 0 END), 0)::text AS period_revenue,
            count(*) FILTER (WHERE status = 'completed')::int AS period_count,
            coalesce(sum(CASE WHEN status = 'completed' THEN discount_amount ELSE 0 END), 0)::text AS period_discount_total,
            coalesce(sum(CASE WHEN status = 'completed' THEN tax_amount ELSE 0 END), 0)::text AS period_tax_total,
            count(*) FILTER (WHERE status = 'void')::int AS void_count
         FROM pos_sales"
    )
    .select_one_as::<PosAggRow>()
    .await?
    .unwrap_or_default();

    let method_rows = db::query!(
        "SELECT payment_method, count(*)::int AS tx_count, coalesce(sum(total_amount), 0)::text AS total_amount
         FROM pos_sales
         WHERE status = 'completed'
         GROUP BY payment_method"
    )
    .select_as::<PosMethodRow>()
    .await?;

    let top_products = db::query!(
        "SELECT coalesce(psi.sku, '') AS sku, psi.item_name, psi.unit,
                sum(psi.qty)::int AS qty_sold, coalesce(sum(psi.line_total), 0)::text AS revenue
         FROM pos_sale_items psi
         JOIN pos_sales ps ON ps.id = psi.sale_id
         WHERE ps.status = 'completed'
         GROUP BY coalesce(psi.sku, ''), psi.item_name, psi.unit
         ORDER BY sum(psi.line_total) DESC
         LIMIT 5"
    )
    .select_as::<TopProductRow>()
    .await?;

    let accounts = db::query!("SELECT * FROM finance_accounts WHERE is_active = true ORDER BY name ASC")
        .select_as::<FinanceAccountRow>()
        .await?;

    let today_rev: i128 = agg.today_revenue.parse().unwrap_or(0);
    let today_avg = if agg.today_count > 0 {
        today_rev / i128::from(agg.today_count)
    } else {
        0
    };

    let mut by_payment_method = Map::new();
    for method in POS_PAYMENT_METHODS {
        by_payment_method.insert(method.to_owned(), json!({ "count": 0, "total": "0" }));
    }
    for row in method_rows {
        if POS_PAYMENT_METHODS.contains(&row.payment_method.as_str()) {
            by_payment_method.insert(
                row.payment_method,
                json!({ "count": row.tx_count, "total": row.total_amount }),
            );
        }
    }

    let enriched_sales: Vec<Value> = sales_rows
        .iter()
        .map(|s| {
            let mut val = s.to_json();
            val["items"] = Value::Array(items_by_sale.remove(&s.id).unwrap_or_default());
            val
        })
        .collect();

    Ok(Json(json!({
        "sales": enriched_sales,
        "report": {
            "today_revenue": today_rev.to_string(),
            "today_count": agg.today_count,
            "today_avg_ticket": today_avg.to_string(),
            "period_revenue": agg.period_revenue,
            "period_count": agg.period_count,
            "period_discount_total": agg.period_discount_total,
            "period_tax_total": agg.period_tax_total,
            "void_count": agg.void_count,
            "by_payment_method": by_payment_method,
            "top_products": top_products,
            "accounts": accounts.iter().map(FinanceAccountRow::to_json).collect::<Vec<_>>(),
        }
    })))
}

/// `POST /api/finance/pos/sales`: records a POS checkout, deducts stocks, credits cash account, and emits events.
pub async fn sales_store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreatePosSaleInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let actor = sale_actor(&user);
    let outcome = db::transaction(async |tx| book_sale(tx, &actor, input.into_draft()).await).await;

    let payload = match outcome {
        Ok(payload) => payload,
        Err(error) => return into_rejected_response(error),
    };

    Ok((StatusCode::CREATED, Json(payload)).into_response())
}

/// One line of a checkout as `book_sale` takes it. A line of a work order carries the job it
/// belongs to and the options it was priced with; any other line carries neither.
#[derive(Clone)]
pub(super) struct SaleLine {
    pub inventory_item_id: Option<Uuid>,
    pub sku: Option<String>,
    pub item_name: String,
    pub unit: Option<String>,
    pub qty: i32,
    pub unit_price: i64,
    pub work_order_item_id: Option<Uuid>,
    pub modifiers: Vec<Value>,
}

pub(super) struct SaleDraft {
    pub warehouse_id: Option<Uuid>,
    pub account_id: Uuid,
    pub customer_name: Option<String>,
    pub payment_method: String,
    pub discount_type: String,
    pub discount_value: i64,
    pub tax_percent: i32,
    pub paid_amount: Option<i64>,
    pub note: Option<String>,
    pub items: Vec<SaleLine>,
    /// The QRIS payment that pays this sale; its unique code is taken off as a discount.
    pub qris_payment_id: Option<Uuid>,
}

/// Who books a sale: for the stock movements, the finance journal, and the audit trail.
#[derive(Clone, Copy)]
pub(super) struct SaleActor<'a> {
    pub id: Uuid,
    pub full_name: &'a str,
    pub auth_user_id: Option<&'a str>,
    pub platform: &'a str,
    pub can_override_price: bool,
}

pub(super) fn sale_actor(user: &AuthenticatedEmployee) -> SaleActor<'_> {
    SaleActor {
        id: user.employee.id,
        full_name: user.employee.full_name.as_str(),
        auth_user_id: user.employee.auth_user_id.as_deref(),
        platform: user.platform.as_str(),
        can_override_price: user.permissions.contains("finance:approve"),
    }
}

/// Records a sale inside the caller's transaction: locks the till, takes stock, books the money,
/// and tells the other users. The one place the money of a checkout is counted, for the cashier
/// and for work orders alike.
pub(super) async fn book_sale(
    tx: &mut laravel::db::AnyTransaction<'_>,
    actor: &SaleActor<'_>,
    input: SaleDraft,
) -> laravel::Result<Value> {
    let SaleActor {
        id: actor,
        full_name: cashier_name,
        auth_user_id,
        platform,
        can_override_price,
    } = *actor;
    let Some(acc) = db::query!(
        tx,
        "SELECT id, name, balance, is_active FROM finance_accounts WHERE id = {input.account_id} FOR UPDATE"
    )
    .select_one_as::<LockedAccount>()
    .await?
    else {
        return Err(rejected(StatusCode::NOT_FOUND, "Akun kas pembayaran tidak ditemukan."));
    };

    if !acc.is_active {
        return Err(rejected(
            StatusCode::BAD_REQUEST,
            format!("Akun kas {} sedang nonaktif.", acc.name),
        ));
    }

    // Money must land in an account of a kind that can hold it: a QRIS sale in the till
    // would make the cash drawer wrong.
    let Some(kind) = db::query!(tx, "SELECT type FROM finance_accounts WHERE id = {acc.id}")
        .select_one_as::<AccountKind>()
        .await?
    else {
        return Err(rejected(StatusCode::NOT_FOUND, "Akun kas pembayaran tidak ditemukan."));
    };
    let Some((named, kinds, kinds_named)) = account_kinds_for(&input.payment_method) else {
        return Err(rejected(StatusCode::BAD_REQUEST, "Metode bayar POS tidak dikenal."));
    };
    if !kinds.contains(&kind.account_type.as_str()) {
        return Err(rejected(
            StatusCode::BAD_REQUEST,
            format!("Metode bayar {named} hanya dapat dicatat ke akun {kinds_named}."),
        ));
    }

    let mut referenced_ids: BTreeMap<String, Uuid> = BTreeMap::new();
    for item in &input.items {
        if let Some(item_id) = item.inventory_item_id {
            referenced_ids.insert(item_id.to_string(), item_id);
        }
    }

    let mut item_meta_map: BTreeMap<Uuid, InvMetaRow> = BTreeMap::new();
    if !referenced_ids.is_empty() {
        let ids_csv = referenced_ids.keys().cloned().collect::<Vec<_>>().join(",");
        let inv_rows = db::query!(
            tx,
            "SELECT id, sku, name, unit, cost_price, sell_price, min_stock, is_active, item_type, allow_custom_price
                 FROM inventory_items
                 WHERE id = ANY(string_to_array({ids_csv}, ',')::uuid[])"
        )
        .select_as::<InvMetaRow>()
        .await?;

        for row in inv_rows {
            if !row.is_active {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    format!("Produk {} sedang dinonaktifkan.", row.name),
                ));
            }
            item_meta_map.insert(row.id, row);
        }
    }

    // A job with options is priced by them on its work order. Sold here by its base price alone,
    // the shop would charge a fraction of the work.
    let job_ids = input
        .items
        .iter()
        .filter(|line| line.work_order_item_id.is_none())
        .filter_map(|line| line.inventory_item_id)
        .filter(|id| item_meta_map.get(id).is_some_and(|meta| meta.item_type == "service"))
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    if !job_ids.is_empty()
        && let Some(job) = db::query!(
            tx,
            "SELECT i.name FROM inventory_items i
                 JOIN service_modifier_groups sm ON sm.service_id = i.id
                 WHERE i.id = ANY(string_to_array({job_ids}, ',')::uuid[])
                 LIMIT 1"
        )
        .select_one_as::<NamedRow>()
        .await?
    {
        return Err(rejected(
            StatusCode::BAD_REQUEST,
            format!("Layanan {} dijual lewat work order.", job.name),
        ));
    }

    let mut qty_needed_by_item: BTreeMap<String, (Uuid, i32)> = BTreeMap::new();
    for item in &input.items {
        if let Some(item_id) = item.inventory_item_id {
            let Some(meta) = item_meta_map.get(&item_id) else {
                return Err(rejected(
                    StatusCode::NOT_FOUND,
                    format!("Produk inventaris {item_id} tidak ditemukan."),
                ));
            };
            if meta.item_type == "product" {
                qty_needed_by_item
                    .entry(item_id.to_string())
                    .and_modify(|(_, q)| *q += item.qty)
                    .or_insert((item_id, item.qty));
            }
        }
    }

    let needs_warehouse = !qty_needed_by_item.is_empty();
    let resolved_wh: Option<WhRef> = if let Some(wh_id) = input.warehouse_id {
        let Some(wh) = db::query!(tx, "SELECT id, name FROM warehouses WHERE id = {wh_id} LIMIT 1")
            .select_one_as::<WhRef>()
            .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Gudang outlet tidak ditemukan."));
        };
        Some(wh)
    } else if needs_warehouse {
        let Some(wh) = db::query!(
            tx,
            "SELECT id, name FROM warehouses ORDER BY is_default DESC, name ASC LIMIT 1"
        )
        .select_one_as::<WhRef>()
        .await?
        else {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "Belum ada gudang terdaftar untuk memotong stok inventaris.",
            ));
        };
        Some(wh)
    } else {
        None
    };

    let sale_number = build_pos_sale_number();
    let mut low_stock_alerts: Vec<Value> = Vec::new();
    let now = laravel::now().timestamp();

    if !qty_needed_by_item.is_empty()
        && let Some(ref wh) = resolved_wh
    {
        for &(item_id, need_qty) in qty_needed_by_item.values() {
            let item_meta = item_meta_map.get(&item_id).expect("product metadata verified above");

            db::query!(
                tx,
                "INSERT INTO inventory_stocks (item_id, warehouse_id, qty)
                     VALUES ({item_id}, {wh.id}, 0)
                     ON CONFLICT (item_id, warehouse_id) DO NOTHING"
            )
            .insert()
            .await?;

            let avail = db::query!(
                tx,
                "SELECT qty FROM inventory_stocks WHERE item_id = {item_id} AND warehouse_id = {wh.id} FOR UPDATE"
            )
            .scalar::<i32>()
            .await?
            .unwrap_or(0);

            if avail < need_qty {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    format!(
                        "Stok {} di {} tidak mencukupi (tersisa {avail}, diminta {need_qty}).",
                        item_meta.name, wh.name
                    ),
                ));
            }

            let next_qty = avail - need_qty;
            db::query!(
                tx,
                "UPDATE inventory_stocks SET qty = {next_qty} WHERE item_id = {item_id} AND warehouse_id = {wh.id}"
            )
            .update()
            .await?;

            let qty_delta = -need_qty;
            let note = format!("Penjualan POS {sale_number}");
            let unit_cost = item_meta.cost_price;
            db::query!(
                    tx,
                    "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
                     VALUES ({item_id}, {wh.id}, 'out', {qty_delta}, {unit_cost}, {note}, {actor}, {now})"
                )
                .insert()
                .await?;

            if next_qty <= item_meta.min_stock {
                low_stock_alerts.push(json!({
                    "name": item_meta.name,
                    "sku": item_meta.sku,
                    "qty": next_qty,
                }));
            }
        }
    }

    let mut subtotal: i128 = 0;
    let mut prepared_items = Vec::with_capacity(input.items.len());
    for line in &input.items {
        let meta = line.inventory_item_id.and_then(|id| item_meta_map.get(&id));
        // A line of a work order was priced by its options; the catalog price is only its base.
        let unit_price = match (line.work_order_item_id.is_some(), meta) {
            (true, _) => line.unit_price,
            (false, Some(m)) if m.allow_custom_price => {
                if !can_override_price && line.unit_price < m.sell_price {
                    return Err(rejected(
                        StatusCode::BAD_REQUEST,
                        format!(
                            "Harga {} tidak boleh di bawah harga patokan ({}).",
                            m.name,
                            format_rupiah(m.sell_price)
                        ),
                    ));
                }
                line.unit_price
            }
            (false, Some(m)) if !can_override_price => m.sell_price,
            _ => line.unit_price,
        };
        let line_total_wide = i128::from(line.qty) * i128::from(unit_price);
        subtotal += line_total_wide;
        let line_total = i64::try_from(line_total_wide)
            .map_err(|_| rejected(StatusCode::BAD_REQUEST, "Total line POS terlalu besar."))?;
        let unit = line
            .unit
            .clone()
            .or_else(|| meta.map(|m| m.unit.clone()))
            .unwrap_or_else(|| "pcs".to_owned());
        let sku = meta.map(|m| m.sku.clone()).or_else(|| line.sku.clone());
        prepared_items.push((
            line.inventory_item_id,
            sku,
            line.item_name.clone(),
            unit,
            line.qty,
            unit_price,
            meta.map_or(0, |m| m.cost_price),
            line_total,
            line.work_order_item_id,
            line.modifiers.clone(),
        ));
    }

    let discount_value_wide = i128::from(input.discount_value);
    let mut discount_amount_wide = compute_pos_discount(subtotal, &input.discount_type, discount_value_wide)
        .map_err(|msg| rejected(StatusCode::BAD_REQUEST, msg))?;
    let taxable = subtotal - discount_amount_wide;
    let tax_amount_wide = (taxable * i128::from(input.tax_percent)) / 100;
    let mut total_amount_wide = taxable + tax_amount_wide;
    if total_amount_wide <= 0 {
        return Err(rejected(
            StatusCode::BAD_REQUEST,
            "Total pembayaran POS harus lebih besar dari Rp 0.",
        ));
    }

    // Paid through a QRIS payment: the customer was asked for the total minus its unique code, so
    // the code comes off as a discount and exactly what arrived is booked.
    let mut discount_type = input.discount_type.clone();
    let mut discount_value = input.discount_value;
    let qris_payment = match input.qris_payment_id {
        Some(payment_id) => {
            if input.payment_method != "qris" {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    "Pembayaran QRIS hanya untuk metode QRIS.",
                ));
            }
            if input.discount_type != "none" {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    "Diskon tidak bisa digabung dengan kode unik QRIS.",
                ));
            }
            let Some(payment) = db::query!(
                tx,
                "SELECT amount, unique_code, status, sale_id FROM qris_payments WHERE id = {payment_id} FOR UPDATE"
            )
            .select_one_as::<QrisPaymentLock>()
            .await?
            else {
                return Err(rejected(StatusCode::NOT_FOUND, "Pembayaran QRIS tidak ditemukan."));
            };
            if payment.sale_id.is_some() || payment.status == "cancelled" {
                return Err(rejected(
                    StatusCode::CONFLICT,
                    "Pembayaran QRIS ini sudah dipakai atau dibatalkan.",
                ));
            }
            if i128::from(payment.amount) != total_amount_wide {
                return Err(rejected(
                    StatusCode::CONFLICT,
                    "Total berubah sejak QR dibuat; buat QR baru.",
                ));
            }
            let code = i128::from(payment.unique_code);
            discount_amount_wide += code;
            total_amount_wide -= code;
            discount_type = "amount".to_owned();
            discount_value = i64::from(payment.unique_code);
            Some(payment_id)
        }
        None => None,
    };

    let paid_amount_wide = match qris_payment {
        Some(_) => total_amount_wide,
        None => input.paid_amount.map_or(total_amount_wide, i128::from),
    };
    if paid_amount_wide < total_amount_wide {
        return Err(rejected(
            StatusCode::BAD_REQUEST,
            "Nominal bayar kurang dari total tagihan POS.",
        ));
    }
    let change_amount_wide = paid_amount_wide - total_amount_wide;

    let (subtotal_i64, discount_amount_i64, tax_amount_i64, total_amount_i64, paid_amount_i64, change_amount_i64) = (
        i64::try_from(subtotal).map_err(|_| rejected(StatusCode::BAD_REQUEST, "Subtotal POS terlalu besar."))?,
        i64::try_from(discount_amount_wide).expect("discount <= subtotal"),
        i64::try_from(tax_amount_wide).map_err(|_| rejected(StatusCode::BAD_REQUEST, "Pajak POS terlalu besar."))?,
        i64::try_from(total_amount_wide).map_err(|_| rejected(StatusCode::BAD_REQUEST, "Total POS terlalu besar."))?,
        i64::try_from(paid_amount_wide).map_err(|_| rejected(StatusCode::BAD_REQUEST, "Bayar POS terlalu besar."))?,
        i64::try_from(change_amount_wide)
            .map_err(|_| rejected(StatusCode::BAD_REQUEST, "Kembalian POS terlalu besar."))?,
    );

    let before_balance = acc.balance;
    let next_balance = acc
        .balance
        .checked_add(total_amount_i64)
        .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Saldo akun kas overflow."))?;
    db::query!(
        tx,
        "UPDATE finance_accounts SET balance = {next_balance} WHERE id = {acc.id}"
    )
    .update()
    .await?;

    let customer_clean = input.customer_name.as_deref().filter(|s| !s.is_empty());
    let customer_suffix = customer_clean.map_or_else(String::new, |name| format!(" - {name}"));
    let method_upper = input.payment_method.to_ascii_uppercase();
    let tx_desc = format!("Penjualan POS {sale_number} ({method_upper}){customer_suffix}");
    let fin_tx = db::query!(
        tx,
        "INSERT INTO finance_transactions (
                account_id, type, amount, description, reference_type, status, created_by, approved_by, transacted_at
             ) VALUES (
                {acc.id}, 'income', {total_amount_i64}, {tx_desc}, 'pos_sale', 'posted', {actor}, {actor}, {now}
             )
             RETURNING id, pg_current_xact_id()::text AS txid"
    )
    .insert_returning_as::<IdTxidRow>()
    .await?
    .expect("inserted finance tx must be returned");

    let wh_id = resolved_wh.as_ref().map(|wh| wh.id);
    let wh_id_ref = wh_id.as_ref();
    let note_clean = input.note.as_deref().filter(|s| !s.is_empty());
    let sale = db::query!(
            tx,
            "INSERT INTO pos_sales (
                sale_number, warehouse_id, account_id, finance_transaction_id, cashier_id,
                customer_name, payment_method, subtotal, discount_type, discount_value,
                discount_amount, tax_percent, tax_amount, total_amount, paid_amount, change_amount,
                status, note, created_at, qris_payment_id
             ) VALUES (
                {sale_number}, {wh_id_ref}, {acc.id}, {fin_tx.id}, {actor},
                {customer_clean}, {input.payment_method}, {subtotal_i64}, {discount_type}, {discount_value},
                {discount_amount_i64}, {input.tax_percent}, {tax_amount_i64}, {total_amount_i64}, {paid_amount_i64}, {change_amount_i64},
                'completed', {note_clean}, {now}, {qris_payment}
             )
             RETURNING *"
        )
        .insert_returning_as::<PosSaleRow>()
        .await?
        .expect("inserted pos sale must be returned");

    db::query!(
        tx,
        "UPDATE finance_transactions SET reference_id = {sale.id} WHERE id = {fin_tx.id}"
    )
    .update()
    .await?;

    // The payment is used up; if the phone never reported it, the cashier confirmed it by hand.
    if let Some(payment_id) = qris_payment {
        db::query!(
            tx,
            "UPDATE qris_payments
             SET status = 'paid', paid_at = COALESCE(paid_at, now()),
                 confirmed_via = COALESCE(confirmed_via, 'cashier'), sale_id = {sale.id}
             WHERE id = {payment_id}"
        )
        .update()
        .await?;
    }

    let mut inserted_items = Vec::with_capacity(prepared_items.len());
    for (inv_id, sku, item_name, unit, qty, unit_price, unit_cost, line_total, wo_item, modifiers) in prepared_items {
        let inv_id_ref = inv_id.as_ref();
        let sku_ref = sku.as_deref();
        let inserted = db::query!(
                tx,
                "INSERT INTO pos_sale_items (
                    sale_id, inventory_item_id, sku, item_name, unit, qty, unit_price, unit_cost, line_total,
                    work_order_item_id
                 ) VALUES (
                    {sale.id}, {inv_id_ref}, {sku_ref}, {item_name}, {unit}, {qty}, {unit_price}, {unit_cost}, {line_total},
                    {wo_item}
                 )
                 RETURNING *"
            )
            .insert_returning_as::<PosSaleItemRow>()
            .await?
            .expect("inserted pos sale item must be returned");
        let mut item_json = inserted.to_json();
        item_json["modifiers"] = Value::Array(modifiers);
        inserted_items.push(item_json);
    }

    let entity = sale.id.to_string();
    let before_data = json!({ "account_balance": before_balance.to_string() });
    let after_data = json!({
        "sale_number": sale.sale_number,
        "total_amount": sale.total_amount.to_string(),
        "payment_method": sale.payment_method,
        "account_balance": next_balance.to_string(),
        "items_count": inserted_items.len(),
    });
    db::query!(
        tx,
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'pos_sale_created', {entity}, {before_data}, {after_data})"
    )
    .insert()
    .await?;

    let fin_event = json!({
        "sale_id": sale.id,
        "sale_number": sale.sale_number,
        "total_amount": sale.total_amount.to_string(),
        "account_id": acc.id,
        "account_balance": next_balance.to_string(),
    });
    emit_erp_event_in_tx(tx, "erp:finance", "pos_sale_created", &fin_event).await?;

    if !qty_needed_by_item.is_empty() {
        let inv_event = json!({
            "sale_id": sale.id,
            "warehouse_id": wh_id,
            "items_count": qty_needed_by_item.len(),
        });
        emit_erp_event_in_tx(tx, "erp:inventory", "stock_movement_recorded", &inv_event).await?;
    }

    let title = format!("Penjualan Kasir {}", sale.sale_number);
    let body = format!(
        "{method_upper} via {}: {}{customer_suffix}",
        acc.name,
        format_rupiah(total_amount_i64)
    );
    notify_module_viewers_in_tx(
        tx,
        "finance",
        ModuleNotice {
            event_type: "pos_sale_created",
            title: &title,
            body: &body,
            exclude_auth_user_id: auth_user_id,
            actor_employee_id: Some(actor),
            entity_id: Some(&entity),
        },
    )
    .await?;

    if let Some(first_low) = low_stock_alerts.first() {
        let low_body = format!(
            "{} ({}) tersisa {}.",
            first_low["name"].as_str().unwrap_or_default(),
            first_low["sku"].as_str().unwrap_or_default(),
            first_low["qty"]
        );
        notify_module_viewers_in_tx(
            tx,
            "inventory",
            ModuleNotice {
                event_type: "low_stock_alert",
                title: "Stok menipis usai penjualan POS",
                body: &low_body,
                exclude_auth_user_id: auth_user_id,
                actor_employee_id: Some(actor),
                entity_id: Some(&entity),
            },
        )
        .await?;
    }

    let mut sale_json = sale.to_json();
    sale_json["cashier_name"] = json!(cashier_name);
    sale_json["account_name"] = json!(acc.name);
    sale_json["warehouse_name"] = json!(resolved_wh.map(|w| w.name));
    sale_json["items"] = Value::Array(inserted_items);

    Ok(json!({
        "sale": sale_json,
        "txid": fin_tx.txid,
        "low_stock_alerts": low_stock_alerts,
    }))
}

/// The lines a receipt prints under a sale line: what each chosen option added, starting with the
/// base price of the job. Options that added nothing are left out so the paper stays short.
fn receipt_details(line: &PosSaleItemRow, modifiers: Option<&[Value]>) -> Vec<(String, i64)> {
    let modifiers = modifiers.unwrap_or(&[]);
    if line.work_order_item_id.is_none() {
        return Vec::new();
    }
    let delta = |modifier: &Value| {
        modifier["price_delta"]
            .as_str()
            .and_then(|delta| delta.parse().ok())
            .unwrap_or(0)
    };
    let mut details = vec![(
        "Jasa dasar".to_owned(),
        line.unit_price - modifiers.iter().map(delta).sum::<i64>(),
    )];
    details.extend(
        modifiers
            .iter()
            .filter(|modifier| delta(modifier) != 0)
            .map(|modifier| {
                (
                    modifier["option_name"].as_str().unwrap_or_default().to_owned(),
                    delta(modifier),
                )
            }),
    );
    details
}

/// The options each sale line of these sales was priced with, by sale line.
async fn sale_item_modifiers(sale_ids_csv: &str) -> laravel::Result<BTreeMap<Uuid, Vec<Value>>> {
    db::transaction(async |tx| sale_item_modifiers_in(tx, sale_ids_csv).await).await
}

async fn sale_item_modifiers_in(
    tx: &mut laravel::db::AnyTransaction<'_>,
    sale_ids_csv: &str,
) -> laravel::Result<BTreeMap<Uuid, Vec<Value>>> {
    let rows = db::query!(
        tx,
        "SELECT psi.id, COALESCE(json_agg(json_build_object(
                    'modifier_option_id', m.modifier_option_id, 'group_name', m.group_name,
                    'option_name', m.option_name, 'adjustment_type', m.adjustment_type,
                    'amount', m.amount::text, 'percent_bp', m.percent_bp, 'price_delta', m.price_delta::text,
                    'extra_minutes', m.extra_minutes, 'difficulty_points', m.difficulty_points
                ) ORDER BY m.sort_order), '[]'::json) AS modifiers
         FROM pos_sale_items psi
         JOIN work_order_item_modifiers m ON m.work_order_item_id = psi.work_order_item_id
         WHERE psi.sale_id = ANY(string_to_array({sale_ids_csv}, ',')::uuid[])
         GROUP BY psi.id"
    )
    .select_as::<SaleItemModifiersRow>()
    .await?;

    Ok(rows.into_iter().map(|row| (row.id, row.modifiers)).collect())
}

/// One sale as the sale list shows it, lines and options included, or `None` when there is none.
pub(super) async fn listed_sale(
    tx: &mut laravel::db::AnyTransaction<'_>,
    sale_id: Uuid,
) -> laravel::Result<Option<Value>> {
    let Some(sale) = db::query!(
        tx,
        "SELECT ps.id, ps.sale_number, ps.warehouse_id, w.name AS warehouse_name, ps.account_id,
                fa.name AS account_name, ps.finance_transaction_id, ps.cashier_id,
                e.full_name AS cashier_name, ps.customer_name, ps.payment_method, ps.subtotal,
                ps.discount_type, ps.discount_value, ps.discount_amount, ps.tax_percent, ps.tax_amount,
                ps.total_amount, ps.paid_amount, ps.change_amount, ps.status, ps.note, ps.void_reason,
                ps.voided_at, ps.created_at
         FROM pos_sales ps
         JOIN employees e ON e.id = ps.cashier_id
         JOIN finance_accounts fa ON fa.id = ps.account_id
         LEFT JOIN warehouses w ON w.id = ps.warehouse_id
         WHERE ps.id = {sale_id}"
    )
    .select_one_as::<ListedPosSaleRow>()
    .await?
    else {
        return Ok(None);
    };

    let items = db::query!(tx, "SELECT * FROM pos_sale_items WHERE sale_id = {sale_id}")
        .select_as::<PosSaleItemRow>()
        .await?;
    let modifiers = sale_item_modifiers_in(tx, &sale_id.to_string()).await?;
    let mut json = sale.to_json();
    json["items"] = Value::Array(
        items
            .iter()
            .map(|item| {
                let mut line = item.to_json();
                line["modifiers"] = Value::Array(modifiers.get(&item.id).cloned().unwrap_or_default());
                line
            })
            .collect(),
    );
    Ok(Some(json))
}

#[derive(db::FromRow)]
struct SaleItemModifiersRow {
    id: Uuid,
    #[db(json)]
    modifiers: Vec<Value>,
}

#[derive(db::FromRow)]
struct NamedRow {
    name: String,
}

/// `GET /api/finance/pos/sales/{id}/receipt-pdf`: generates a POS receipt PDF, uploads it, saves key, and returns signed URL.
pub async fn receipt_pdf(Params(id): Params<String>) -> laravel::Result<Response> {
    let Some(sale_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid POS sale id UUID.")));
    };

    let Some(sale) = db::query!(
        "SELECT ps.id, ps.sale_number, ps.created_at, e.full_name AS cashier_name, ps.customer_name,
                w.name AS warehouse_name, a.name AS account_name, ps.payment_method, ps.status,
                ps.subtotal, ps.discount_type, ps.discount_value, ps.discount_amount,
                ps.tax_percent, ps.tax_amount, ps.total_amount, ps.paid_amount, ps.change_amount, ps.note
         FROM pos_sales ps
         JOIN employees e ON e.id = ps.cashier_id
         JOIN finance_accounts a ON a.id = ps.account_id
         LEFT JOIN warehouses w ON w.id = ps.warehouse_id
         WHERE ps.id = {sale_id}
         LIMIT 1"
    )
    .select_one_as::<ReceiptSaleRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Transaksi POS tidak ditemukan." })),
        )
            .into_response());
    };

    let items = db::query!("SELECT * FROM pos_sale_items WHERE sale_id = {sale.id}")
        .select_as::<PosSaleItemRow>()
        .await?;
    let modifiers = sale_item_modifiers(&sale.id.to_string()).await?;

    let pdf_bytes = generate_pos_receipt_pdf(&PosReceiptPdfInput {
        sale_number: &sale.sale_number,
        created_at: sale.created_at,
        cashier_name: &sale.cashier_name,
        customer_name: sale.customer_name.as_deref(),
        warehouse_name: sale.warehouse_name.as_deref(),
        account_name: &sale.account_name,
        payment_method: &sale.payment_method,
        status: &sale.status,
        items: items
            .iter()
            .map(|it| PosReceiptItemInput {
                item_name: &it.item_name,
                qty: it.qty,
                unit: &it.unit,
                unit_price: it.unit_price,
                line_total: it.line_total,
                details: receipt_details(it, modifiers.get(&it.id).map(Vec::as_slice)),
            })
            .collect(),
        subtotal: sale.subtotal,
        discount_type: &sale.discount_type,
        discount_value: sale.discount_value,
        discount_amount: sale.discount_amount,
        tax_percent: sale.tax_percent,
        tax_amount: sale.tax_amount,
        total_amount: sale.total_amount,
        paid_amount: sale.paid_amount,
        change_amount: sale.change_amount,
        note: sale.note.as_deref(),
    });

    let object_key = format!("receipt/pos-{}-{}.pdf", sale.id, sale.status);
    let download_url =
        upload_and_sign_download(&object_key, pdf_bytes, "application/pdf", SIGNED_URL_TTL_SECONDS).await?;

    db::query!("UPDATE pos_sales SET receipt_pdf_object_key = {object_key} WHERE id = {sale.id}")
        .update()
        .await?;

    Ok(Json(json!({
        "object_key": object_key,
        "download_url": download_url,
    }))
    .into_response())
}

/// `POST /api/finance/pos/sales/{id}/void`: refunds account balance, voids linked finance tx, and restores stock.
pub async fn void(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(sale_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid POS sale id UUID.")));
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
    let reason = parse_optional_nullable_string(object, "reason", 300, &mut field_errors)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Dibatalkan / Retur Kasir".to_owned());
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();

    let outcome = db::transaction(async |tx| {
        let Some(sale) = db::query!(tx, "SELECT * FROM pos_sales WHERE id = {sale_id} FOR UPDATE")
            .select_one_as::<PosSaleRow>()
            .await?
        else {
            return Err(rejected(
                StatusCode::NOT_FOUND,
                "Transaksi POS tidak ditemukan.",
            ));
        };

        if sale.status == "void" {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "Transaksi POS ini sudah dibatalkan (void).",
            ));
        }

        let Some(acc) = db::query!(
            tx,
            "SELECT id, name, balance, is_active FROM finance_accounts WHERE id = {sale.account_id} FOR UPDATE"
        )
        .select_one_as::<LockedAccount>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Akun kas tidak ditemukan."));
        };

        let fin_tx_status = if let Some(fin_tx_id) = sale.finance_transaction_id {
            db::query!(
                tx,
                "SELECT status FROM finance_transactions WHERE id = {fin_tx_id} FOR UPDATE"
            )
            .scalar::<String>()
            .await?
        } else {
            None
        };
        let should_refund = sale.finance_transaction_id.is_none() || fin_tx_status.as_deref() == Some("posted");

        let next_balance = if should_refund {
            if acc.balance < sale.total_amount {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    format!(
                        "Saldo akun {} tidak mencukupi untuk refund/void POS ini.",
                        acc.name
                    ),
                ));
            }

            let next_bal = acc
                .balance
                .checked_sub(sale.total_amount)
                .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Saldo akun kas overflow."))?;
            db::query!(tx, "UPDATE finance_accounts SET balance = {next_bal} WHERE id = {acc.id}")
                .update()
                .await?;
            next_bal
        } else {
            acc.balance
        };

        if let Some(fin_tx_id) = sale.finance_transaction_id
            && fin_tx_status.as_deref() != Some("void")
        {
            db::query!(
                tx,
                "UPDATE finance_transactions SET status = 'void' WHERE id = {fin_tx_id}"
            )
            .update()
            .await?;
        }

        let sale_items = db::query!(tx, "SELECT * FROM pos_sale_items WHERE sale_id = {sale.id}")
            .select_as::<PosSaleItemRow>()
            .await?;

        let mut restored_count = 0usize;
        let now = laravel::now().timestamp();
        if let Some(wh_id) = sale.warehouse_id {
            let distinct_ids: Vec<String> = sale_items
                .iter()
                .filter_map(|it| it.inventory_item_id.map(|id| id.to_string()))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut item_type_map: BTreeMap<Uuid, String> = BTreeMap::new();
            if !distinct_ids.is_empty() {
                let ids_csv = distinct_ids.join(",");
                let type_rows = db::query!(
                    tx,
                    "SELECT id, item_type FROM inventory_items WHERE id = ANY(string_to_array({ids_csv}, ',')::uuid[])"
                )
                .select_as::<ItemTypeRow>()
                .await?;
                for row in type_rows {
                    item_type_map.insert(row.id, row.item_type);
                }
            }

            let mut restore_by_item: BTreeMap<String, (Uuid, i32, i64)> = BTreeMap::new();
            for it in &sale_items {
                if let Some(item_id) = it.inventory_item_id
                    && item_type_map.get(&item_id).map(String::as_str) != Some("service")
                {
                    restore_by_item
                        .entry(item_id.to_string())
                        .and_modify(|(_, q, _)| *q += it.qty)
                        .or_insert((item_id, it.qty, it.unit_cost));
                }
            }
            for (_, (item_id, qty, unit_cost)) in restore_by_item {
                db::query!(
                    tx,
                    "INSERT INTO inventory_stocks (item_id, warehouse_id, qty)
                     VALUES ({item_id}, {wh_id}, 0)
                     ON CONFLICT (item_id, warehouse_id) DO NOTHING"
                )
                .insert()
                .await?;

                let avail = db::query!(
                    tx,
                    "SELECT qty FROM inventory_stocks WHERE item_id = {item_id} AND warehouse_id = {wh_id} FOR UPDATE"
                )
                .scalar::<i32>()
                .await?
                .unwrap_or(0);

                let next_qty = avail
                    .checked_add(qty)
                    .ok_or_else(|| rejected(StatusCode::BAD_REQUEST, "Stok inventaris overflow."))?;
                db::query!(
                    tx,
                    "UPDATE inventory_stocks SET qty = {next_qty} WHERE item_id = {item_id} AND warehouse_id = {wh_id}"
                )
                .update()
                .await?;

                let move_note = format!("Retur/Void POS {}: {reason}", sale.sale_number);
                db::query!(
                    tx,
                    "INSERT INTO stock_movements (item_id, warehouse_id, movement_type, qty_delta, unit_cost, note, created_by, created_at)
                     VALUES ({item_id}, {wh_id}, 'in', {qty}, {unit_cost}, {move_note}, {actor}, {now})"
                )
                .insert()
                .await?;
                restored_count += 1;
            }
        }

        let updated_sale = db::query!(
            tx,
            "UPDATE pos_sales
             SET status = 'void', voided_by = {actor}, voided_at = {now}, void_reason = {reason},
                 receipt_pdf_object_key = NULL
             WHERE id = {sale.id}
             RETURNING *"
        )
        .update_returning_as::<PosSaleRow>()
        .await?
        .expect("locked pos sale must update");

        // A voided sale leaves its job unpaid, so the job goes back to the board to be charged again.
        db::query!(
            tx,
            "UPDATE work_orders
             SET status = 'ready', sale_id = NULL, invoiced_at = NULL, updated_at = {now}
             WHERE sale_id = {sale.id}"
        )
        .update()
        .await?;

        let entity = sale.id.to_string();
        let before_data = json!({
            "status": sale.status,
            "total_amount": sale.total_amount.to_string(),
            "account_balance": acc.balance.to_string(),
        });
        let after_data = json!({
            "status": "void",
            "void_reason": reason,
            "account_balance": next_balance.to_string(),
            "restored_inventory_items": restored_count,
        });
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'pos_sale_voided', {entity}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let fin_event = json!({
            "sale_id": sale.id,
            "sale_number": sale.sale_number,
            "account_id": acc.id,
            "account_balance": next_balance.to_string(),
        });
        emit_erp_event_in_tx(tx, "erp:finance", "pos_sale_voided", &fin_event).await?;

        if restored_count > 0 {
            let inv_event = json!({
                "sale_id": sale.id,
                "warehouse_id": sale.warehouse_id,
                "restored_items_count": restored_count,
            });
            emit_erp_event_in_tx(tx, "erp:inventory", "stock_movement_recorded", &inv_event).await?;
        }

        Ok(updated_sale)
    })
    .await;

    let updated_sale = match outcome {
        Ok(sale) => sale,
        Err(error) => return into_rejected_response(error),
    };

    Ok(Json(json!({ "sale": updated_sale.to_json() })).into_response())
}

struct PosSaleItemInput {
    inventory_item_id: Option<Uuid>,
    sku: Option<String>,
    item_name: String,
    unit: Option<String>,
    qty: i32,
    unit_price: i64,
}

struct CreatePosSaleInput {
    warehouse_id: Option<Uuid>,
    account_id: Uuid,
    customer_name: Option<String>,
    payment_method: String,
    discount_type: String,
    discount_value: i64,
    tax_percent: i32,
    paid_amount: Option<i64>,
    note: Option<String>,
    items: Vec<PosSaleItemInput>,
    qris_payment_id: Option<Uuid>,
}

impl CreatePosSaleInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(object) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let warehouse_id = parse_patch_uuid(object, "warehouse_id", &mut field_errors).flatten();
        let account_id = parse_uuid_field(object, "account_id", &mut field_errors);
        let customer_name = parse_optional_nullable_string(object, "customer_name", 120, &mut field_errors);
        let payment_method = parse_required_enum(object, "payment_method", &POS_PAYMENT_METHODS, &mut field_errors);
        let discount_type = parse_optional_enum(object, "discount_type", &POS_DISCOUNT_TYPES, &mut field_errors)
            .unwrap_or_else(|| "none".to_owned());
        let discount_value = parse_optional_rupiah(object, "discount_value", &mut field_errors).unwrap_or(0);
        let tax_percent = parse_optional_i32_range(object, "tax_percent", 0, 100, &mut field_errors).unwrap_or(0);
        let paid_amount = parse_optional_nullable_positive_rupiah(object, "paid_amount", &mut field_errors);
        let note = parse_optional_nullable_string(object, "note", 400, &mut field_errors);
        let items = parse_pos_items(object, &mut field_errors);
        let qris_payment_id = parse_patch_uuid(object, "qris_payment_id", &mut field_errors).flatten();

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            warehouse_id,
            account_id: account_id.expect("validated"),
            customer_name,
            payment_method: payment_method.expect("validated"),
            discount_type,
            discount_value,
            tax_percent,
            paid_amount,
            note,
            items: items.expect("validated"),
            qris_payment_id,
        })
    }

    fn into_draft(self) -> SaleDraft {
        SaleDraft {
            warehouse_id: self.warehouse_id,
            account_id: self.account_id,
            customer_name: self.customer_name,
            payment_method: self.payment_method,
            discount_type: self.discount_type,
            discount_value: self.discount_value,
            tax_percent: self.tax_percent,
            paid_amount: self.paid_amount,
            note: self.note,
            items: self
                .items
                .into_iter()
                .map(|line| SaleLine {
                    inventory_item_id: line.inventory_item_id,
                    sku: line.sku,
                    item_name: line.item_name,
                    unit: line.unit,
                    qty: line.qty,
                    unit_price: line.unit_price,
                    work_order_item_id: None,
                    modifiers: Vec::new(),
                })
                .collect(),
            qris_payment_id: self.qris_payment_id,
        }
    }
}

fn parse_pos_items(
    object: &Map<String, Value>,
    field_errors: &mut Map<String, Value>,
) -> Option<Vec<PosSaleItemInput>> {
    let Some(arr) = object.get("items").and_then(Value::as_array) else {
        field_errors.insert("items".into(), json!(["Expected non-empty array of items"]));
        return None;
    };
    if arr.is_empty() || arr.len() > 100 {
        field_errors.insert("items".into(), json!(["Expected between 1 and 100 items"]));
        return None;
    }

    let mut out = Vec::with_capacity(arr.len());
    for (idx, raw) in arr.iter().enumerate() {
        let Some(item_obj) = raw.as_object() else {
            field_errors.insert("items".into(), json!([format!("items[{idx}] must be an object")]));
            return None;
        };
        let mut item_errors = Map::new();
        let inventory_item_id = parse_patch_uuid(item_obj, "inventory_item_id", &mut item_errors).flatten();
        let sku = parse_optional_nullable_string(item_obj, "sku", 64, &mut item_errors);
        let item_name = item_obj
            .get("item_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 140)
            .map(str::to_owned);
        if item_name.is_none() {
            item_errors.insert("item_name".into(), json!(["Expected 1..=140 characters"]));
        }
        let unit = item_obj.get("unit").and_then(|v| match v {
            Value::Null => None,
            Value::String(raw) => {
                let t = raw.trim();
                if t.is_empty() || t.chars().count() > 32 {
                    item_errors.insert("unit".into(), json!(["Expected 1..=32 characters"]));
                    None
                } else {
                    Some(t.to_owned())
                }
            }
            _ => {
                item_errors.insert("unit".into(), json!(["Expected string"]));
                None
            }
        });
        let qty = match item_obj
            .get("qty")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
        {
            Some(q) if (1..=10_000).contains(&q) => Some(q),
            _ => {
                item_errors.insert("qty".into(), json!(["Expected integer from 1 to 10000"]));
                None
            }
        };
        let unit_price = item_obj.get("unit_price").and_then(parse_positive_rupiah_value);
        if unit_price.is_none() {
            item_errors.insert(
                "unit_price".into(),
                json!(["Expected positive integer or digit string"]),
            );
        }
        if !item_errors.is_empty() {
            field_errors.insert(
                "items".into(),
                json!([format!("Invalid item at index {idx}: {:?}", item_errors)]),
            );
            return None;
        }
        out.push(PosSaleItemInput {
            inventory_item_id,
            sku,
            item_name: item_name.expect("validated"),
            unit,
            qty: qty.expect("validated"),
            unit_price: unit_price.expect("validated"),
        });
    }
    Some(out)
}

#[derive(db::FromRow, serde::Serialize)]
struct WarehouseRow {
    id: Uuid,
    name: String,
    address: Option<String>,
    is_default: bool,
}

#[derive(db::FromRow)]
struct WhRef {
    id: Uuid,
    name: String,
}

#[derive(db::FromRow)]
struct InventoryStockRow {
    item_id: Uuid,
    warehouse_id: Uuid,
    qty: i32,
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
struct InvMetaRow {
    id: Uuid,
    sku: String,
    name: String,
    unit: String,
    cost_price: i64,
    sell_price: i64,
    min_stock: i32,
    is_active: bool,
    item_type: String,
    allow_custom_price: bool,
}

#[derive(db::FromRow)]
struct ItemTypeRow {
    id: Uuid,
    item_type: String,
}

#[derive(db::FromRow)]
struct IdTxidRow {
    id: Uuid,
    txid: String,
}

#[derive(db::FromRow)]
struct PosSaleRow {
    id: Uuid,
    sale_number: String,
    warehouse_id: Option<Uuid>,
    account_id: Uuid,
    finance_transaction_id: Option<Uuid>,
    cashier_id: Uuid,
    customer_name: Option<String>,
    payment_method: String,
    subtotal: i64,
    discount_type: String,
    discount_value: i64,
    discount_amount: i64,
    tax_percent: i32,
    tax_amount: i64,
    total_amount: i64,
    paid_amount: i64,
    change_amount: i64,
    status: String,
    note: Option<String>,
    receipt_pdf_object_key: Option<String>,
    voided_by: Option<Uuid>,
    voided_at: Option<Timestamp>,
    void_reason: Option<String>,
    created_at: Timestamp,
}

impl PosSaleRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "sale_number": self.sale_number,
            "warehouse_id": self.warehouse_id,
            "account_id": self.account_id,
            "finance_transaction_id": self.finance_transaction_id,
            "cashier_id": self.cashier_id,
            "customer_name": self.customer_name,
            "payment_method": self.payment_method,
            "subtotal": self.subtotal.to_string(),
            "discount_type": self.discount_type,
            "discount_value": self.discount_value.to_string(),
            "discount_amount": self.discount_amount.to_string(),
            "tax_percent": self.tax_percent,
            "tax_amount": self.tax_amount.to_string(),
            "total_amount": self.total_amount.to_string(),
            "paid_amount": self.paid_amount.to_string(),
            "change_amount": self.change_amount.to_string(),
            "status": self.status,
            "note": self.note,
            "receipt_pdf_object_key": self.receipt_pdf_object_key,
            "voided_by": self.voided_by,
            "voided_at": self.voided_at.map(|ts| format!("{ts:.3}")),
            "void_reason": self.void_reason,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct ListedPosSaleRow {
    id: Uuid,
    sale_number: String,
    warehouse_id: Option<Uuid>,
    warehouse_name: Option<String>,
    account_id: Uuid,
    account_name: String,
    finance_transaction_id: Option<Uuid>,
    cashier_id: Uuid,
    cashier_name: String,
    customer_name: Option<String>,
    payment_method: String,
    subtotal: i64,
    discount_type: String,
    discount_value: i64,
    discount_amount: i64,
    tax_percent: i32,
    tax_amount: i64,
    total_amount: i64,
    paid_amount: i64,
    change_amount: i64,
    status: String,
    note: Option<String>,
    void_reason: Option<String>,
    voided_at: Option<Timestamp>,
    created_at: Timestamp,
}

impl ListedPosSaleRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "sale_number": self.sale_number,
            "warehouse_id": self.warehouse_id,
            "warehouse_name": self.warehouse_name,
            "account_id": self.account_id,
            "account_name": self.account_name,
            "finance_transaction_id": self.finance_transaction_id,
            "cashier_id": self.cashier_id,
            "cashier_name": self.cashier_name,
            "customer_name": self.customer_name,
            "payment_method": self.payment_method,
            "subtotal": self.subtotal.to_string(),
            "discount_type": self.discount_type,
            "discount_value": self.discount_value.to_string(),
            "discount_amount": self.discount_amount.to_string(),
            "tax_percent": self.tax_percent,
            "tax_amount": self.tax_amount.to_string(),
            "total_amount": self.total_amount.to_string(),
            "paid_amount": self.paid_amount.to_string(),
            "change_amount": self.change_amount.to_string(),
            "status": self.status,
            "note": self.note,
            "void_reason": self.void_reason,
            "voided_at": self.voided_at.map(|ts| format!("{ts:.3}")),
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

#[derive(db::FromRow)]
struct PosSaleItemRow {
    id: Uuid,
    sale_id: Uuid,
    inventory_item_id: Option<Uuid>,
    sku: Option<String>,
    item_name: String,
    unit: String,
    qty: i32,
    unit_price: i64,
    unit_cost: i64,
    line_total: i64,
    work_order_item_id: Option<Uuid>,
}

impl PosSaleItemRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "sale_id": self.sale_id,
            "inventory_item_id": self.inventory_item_id,
            "sku": self.sku,
            "item_name": self.item_name,
            "unit": self.unit,
            "qty": self.qty,
            "unit_price": self.unit_price.to_string(),
            "unit_cost": self.unit_cost.to_string(),
            "line_total": self.line_total.to_string(),
            "work_order_item_id": self.work_order_item_id,
            "modifiers": [],
        })
    }
}

#[derive(db::FromRow)]
struct PosAggRow {
    today_revenue: String,
    today_count: i32,
    period_revenue: String,
    period_count: i32,
    period_discount_total: String,
    period_tax_total: String,
    void_count: i32,
}

impl Default for PosAggRow {
    fn default() -> Self {
        Self {
            today_revenue: "0".to_owned(),
            today_count: 0,
            period_revenue: "0".to_owned(),
            period_count: 0,
            period_discount_total: "0".to_owned(),
            period_tax_total: "0".to_owned(),
            void_count: 0,
        }
    }
}

#[derive(db::FromRow)]
struct PosMethodRow {
    payment_method: String,
    tx_count: i32,
    total_amount: String,
}

#[derive(db::FromRow, serde::Serialize)]
struct TopProductRow {
    sku: String,
    item_name: String,
    unit: String,
    qty_sold: i32,
    revenue: String,
}

#[derive(db::FromRow)]
struct ReceiptSaleRow {
    id: Uuid,
    sale_number: String,
    created_at: Timestamp,
    cashier_name: String,
    customer_name: Option<String>,
    warehouse_name: Option<String>,
    account_name: String,
    payment_method: String,
    status: String,
    subtotal: i64,
    discount_type: String,
    discount_value: i64,
    discount_amount: i64,
    tax_percent: i32,
    tax_amount: i64,
    total_amount: i64,
    paid_amount: i64,
    change_amount: i64,
    note: Option<String>,
}
