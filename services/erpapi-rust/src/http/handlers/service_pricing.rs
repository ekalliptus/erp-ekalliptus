use laravel::db::{self, AnyTransaction};
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Map, Value, json};

use super::print_jobs::{parse_optional_bool, parse_optional_i32_range, parse_optional_nullable_string};
use super::rbac_employees::forbidden;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::{into_rejected_response, rejected};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

/// The modifier groups of one service, or of every service, in the order the cashier sees them.
pub(super) async fn groups(
    tx: &mut AnyTransaction<'_>,
    service_id: Option<Uuid>,
    include_inactive: bool,
) -> laravel::Result<Value> {
    let rows = db::query!(
        tx,
        "SELECT g.id, g.code, g.name, g.scope, g.selection, g.is_required, g.max_select,
                COALESCE(json_agg(json_build_object(
                    'id', o.id, 'code', o.code, 'name', o.name, 'adjustment_type', o.adjustment_type,
                    'amount', o.amount::text, 'percent_bp', o.percent_bp, 'extra_minutes', o.extra_minutes,
                    'difficulty_points', o.difficulty_points, 'is_default', o.is_default
                ) ORDER BY o.sort_order, o.code) FILTER (WHERE o.id IS NOT NULL), '[]'::json) AS options
         FROM modifier_groups g
         LEFT JOIN modifier_options o ON o.group_id = g.id AND ({include_inactive}::boolean OR o.is_active)
         LEFT JOIN service_modifier_groups sm ON sm.group_id = g.id AND sm.service_id = {service_id}::uuid
         WHERE ({include_inactive}::boolean OR g.is_active)
           AND ({service_id}::uuid IS NULL OR sm.service_id IS NOT NULL)
         GROUP BY g.id, sm.sort_order
         ORDER BY CASE WHEN {service_id}::uuid IS NULL THEN g.sort_order ELSE sm.sort_order END, g.code"
    )
    .select_as::<GroupRow>()
    .await?;

    Ok(Value::Array(rows.iter().map(GroupRow::to_api).collect()))
}

/// `GET /api/finance/pos/modifier-groups`: every group and option, for the Owner only.
pub async fn index(Authenticated(user): Authenticated<AuthenticatedEmployee>) -> laravel::Result<Response> {
    if let Err(response) = require_owner(&user) {
        return Ok(response);
    }

    let groups = db::transaction(async |tx| groups(tx, None, true).await).await?;
    Ok(Json(json!({ "groups": groups })).into_response())
}

/// `PATCH /api/finance/pos/modifier-options/{id}`: changes an option for jobs yet to come.
/// Orders already taken keep the copy of the option they were priced with.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    if let Err(response) = require_owner(&user) {
        return Ok(response);
    }
    let Some(option_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid modifier option id UUID.")));
    };
    let body = body_of(&request);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let mut name = parse_optional_nullable_string(object, "name", 80, &mut field_errors);
    if name.as_deref() == Some("") {
        field_errors.insert("name".into(), json!(["Expected 1..=80 characters"]));
        name = None;
    }
    let amount = patch_integer(object, "amount", &mut field_errors);
    let percent_bp = patch_integer(object, "percent_bp", &mut field_errors);
    let extra_minutes = parse_optional_i32_range(object, "extra_minutes", 0, 100_000, &mut field_errors);
    let difficulty_points = parse_optional_i32_range(object, "difficulty_points", 0, 10_000, &mut field_errors);
    let is_active = parse_optional_bool(object, "is_active", &mut field_errors);
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }

    let actor = user.employee.id;
    let platform = user.platform.as_str();
    let deactivate = is_active == Some(false);
    let outcome = db::transaction(async |tx| {
        let Some(option) = db::query!("SELECT * FROM modifier_options WHERE id = {option_id} FOR UPDATE")
            .select_one_as::<OptionRow>()
            .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Opsi tidak ditemukan."));
        };
        let group_id = option.group_id;
        let Some(group) = db::query!("SELECT name, is_required FROM modifier_groups WHERE id = {group_id}")
            .select_one_as::<GroupRef>()
            .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, "Grup opsi tidak ditemukan."));
        };

        match (option.adjustment_type.as_str(), amount, percent_bp) {
            ("fixed", _, Some(_)) => {
                return Err(rejected(StatusCode::BAD_REQUEST, "Opsi nominal tidak punya persentase."));
            }
            ("percent", Some(_), _) => {
                return Err(rejected(StatusCode::BAD_REQUEST, "Opsi persentase tidak punya nominal."));
            }
            ("percent", _, Some(percent)) if !(1..=100_000).contains(&percent) => {
                return Err(rejected(StatusCode::BAD_REQUEST, "Persentase harus 1 sampai 100000 basis point."));
            }
            _ => {}
        }

        // A group the cashier must answer needs an option left to answer it with.
        if deactivate && group.is_required {
            let others = db::query!(
                "SELECT count(*)::int FROM modifier_options WHERE group_id = {group_id} AND is_active AND id <> {option_id}"
            )
            .scalar::<i32>()
            .await?
            .unwrap_or(0);
            if others == 0 {
                return Err(rejected(
                    StatusCode::BAD_REQUEST,
                    format!("Grup {} wajib punya satu opsi aktif.", group.name),
                ));
            }
        }

        let amount = amount.map(i64::try_from).transpose().map_err(|_| rejected(StatusCode::BAD_REQUEST, "Nominal di luar jangkauan."))?;
        let percent_bp = percent_bp.map(i32::try_from).transpose().map_err(|_| rejected(StatusCode::BAD_REQUEST, "Persentase di luar jangkauan."))?;
        let updated = db::query!(
            "UPDATE modifier_options SET
                name = COALESCE({name}, name),
                amount = COALESCE({amount}, amount),
                percent_bp = COALESCE({percent_bp}, percent_bp),
                extra_minutes = COALESCE({extra_minutes}, extra_minutes),
                difficulty_points = COALESCE({difficulty_points}, difficulty_points),
                is_active = COALESCE({is_active}, is_active),
                is_default = is_default AND NOT {deactivate}::boolean
             WHERE id = {option_id}
             RETURNING *"
        )
        .update_returning_all_as::<OptionRow>()
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| rejected(StatusCode::NOT_FOUND, "Opsi tidak ditemukan."))?;

        // A group starts on one option, so when that one is switched off the next takes its place.
        if deactivate && option.is_default {
            db::query!(
                tx,
                "UPDATE modifier_options SET is_default = true
                 WHERE id = (
                     SELECT id FROM modifier_options
                     WHERE group_id = {group_id} AND is_active AND id <> {option_id}
                     ORDER BY sort_order, code LIMIT 1
                 )"
            )
            .update()
            .await?;
        }

        let before = option.to_api();
        let after = updated.to_api();
        let entity = option_id.to_string();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor}, {platform}, 'finance', 'pos_modifier_option_updated', {entity}, {before}, {after})"
        )
        .insert()
        .await?;

        Ok(after)
    })
    .await;

    match outcome {
        Ok(option) => Ok(Json(json!({ "option": option })).into_response()),
        Err(error) => into_rejected_response(error),
    }
}

/// Adds to each catalog item what a repair job needs: its effort and, for a service, its options.
pub(super) async fn enrich_catalog(products: &mut [Value]) -> laravel::Result<()> {
    let service_ids: Vec<String> = products
        .iter()
        .filter(|product| product["item_type"] == "service")
        .filter_map(|product| product["id"].as_str().map(str::to_owned))
        .collect();

    let (efforts, links, groups) = if service_ids.is_empty() {
        (Vec::new(), Vec::new(), Vec::new())
    } else {
        let ids_csv = service_ids.join(",");
        let efforts = db::query!(
            "SELECT i.id, i.base_minutes, i.difficulty_points, i.diagnosis_required,
                    c.code AS category_code, c.name AS category_name
             FROM inventory_items i
             LEFT JOIN service_categories c ON c.id = i.service_category_id
             WHERE i.id = ANY(string_to_array({ids_csv}, ',')::uuid[])"
        )
        .select_as::<EffortRow>()
        .await?;
        let links = db::query!(
            "SELECT service_id, group_id FROM service_modifier_groups
             WHERE service_id = ANY(string_to_array({ids_csv}, ',')::uuid[])
             ORDER BY service_id, sort_order"
        )
        .select_as::<LinkRow>()
        .await?;
        let all = db::transaction(async |tx| groups(tx, None, false).await).await?;
        (efforts, links, all.as_array().cloned().unwrap_or_default())
    };

    for product in products {
        let id = product["id"].as_str().and_then(parse_uuid);
        let effort = efforts.iter().find(|effort| Some(effort.id) == id);
        product["base_minutes"] = json!(effort.map_or(0, |effort| effort.base_minutes));
        product["difficulty_points"] = json!(effort.map_or(0, |effort| effort.difficulty_points));
        product["diagnosis_required"] = json!(effort.is_some_and(|effort| effort.diagnosis_required));
        product["service_category"] = match effort {
            Some(effort) => json!({ "code": effort.category_code, "name": effort.category_name }),
            None => Value::Null,
        };
        product["modifier_groups"] = Value::Array(
            links
                .iter()
                .filter(|link| Some(link.service_id) == id)
                .filter_map(|link| groups.iter().find(|group| group["id"] == json!(link.group_id)).cloned())
                .collect(),
        );
    }
    Ok(())
}

/// The price of a job from its base price and the options picked for it, or why the picks are not allowed.
///
/// The same rule as `priceService` in `packages/contracts/src/service-pricing.ts` and its Dart copy
/// in the Flutter app; keep the three alike. A percentage is taken of the base price alone, and the
/// labor never drops below zero.
pub(super) fn price(base: i64, minutes: i32, points: i32, groups: &Value, ids: &[String]) -> laravel::Result<Value> {
    let mut unique = ids.to_vec();
    unique.sort_unstable();
    unique.dedup();
    if unique.len() != ids.len() {
        return Err(refuse("Opsi dipilih lebih dari sekali."));
    }
    if ids.iter().any(|id| !is_known_option(groups, id)) {
        return Err(refuse("Opsi tidak dikenal untuk layanan ini."));
    }

    let mut picked: Vec<(&Value, &Value)> = Vec::new();
    for group in groups.as_array().into_iter().flatten() {
        let options: Vec<&Value> = group["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|option| ids.iter().any(|id| option["id"] == *id))
            .collect();
        let name = group["name"].as_str().unwrap_or_default();
        if group["required"] == true && options.is_empty() {
            return Err(refuse(&format!("Pilih {name}.")));
        }
        if group["selection"] == "single" && options.len() > 1 {
            return Err(refuse(&format!("Pilih satu saja untuk {name}.")));
        }
        if let Some(max) = group["max_select"].as_u64()
            && options.len() as u64 > max
        {
            return Err(refuse(&format!("Maksimal {max} pilihan untuk {name}.")));
        }
        picked.extend(options.into_iter().map(|option| (group, option)));
    }

    let basis = i128::from(base.max(0));
    let modifiers: Vec<Value> = picked
        .iter()
        .map(|(group, option)| {
            let fixed = option["adjustment_type"] == "fixed";
            json!({
                "modifier_option_id": option["id"],
                "group_name": group["name"],
                "option_name": option["name"],
                "adjustment_type": option["adjustment_type"],
                "amount": integer(&option["amount"]),
                "percent_bp": integer(&option["percent_bp"]),
                "price_delta": if fixed { integer(&option["amount"]) } else { percent_of(basis, integer(&option["percent_bp"])) },
                "extra_minutes": integer(&option["extra_minutes"]),
                "difficulty_points": integer(&option["difficulty_points"]),
            })
        })
        .collect();
    let sum = |field: &str, kind: Option<&str>| -> i128 {
        modifiers
            .iter()
            .filter(|modifier| kind.is_none_or(|kind| modifier["adjustment_type"] == kind))
            .map(|modifier| integer(&modifier[field]))
            .sum()
    };
    let fixed_total = sum("price_delta", Some("fixed"));
    let percent_total = sum("price_delta", Some("percent"));

    Ok(json!({
        "unit_price": (i128::from(base) + fixed_total + percent_total).max(0),
        "minutes": i128::from(minutes) + sum("extra_minutes", None),
        "difficulty_points": i128::from(points) + sum("difficulty_points", None),
        "modifiers": modifiers,
    }))
}

/// The lowest and highest price any allowed choice of options gives, for a job that waits for diagnosis.
///
/// ponytail: each group changes the price on its own, so the extremes of the job are the sum of the
/// extremes of its groups. That holds only while a percentage is taken of the base price alone,
/// which is the only basis offered.
pub(super) fn range(base: i64, groups: &Value) -> (i64, i64) {
    let basis = i128::from(base.max(0));
    let (low, high) =
        groups
            .as_array()
            .into_iter()
            .flatten()
            .fold((i128::from(base), i128::from(base)), |(low, high), group| {
                let mut deltas: Vec<i128> = group["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|option| delta(option, basis))
                    .collect();
                deltas.sort_unstable();
                let limit = match (group["selection"].as_str(), group["max_select"].as_u64()) {
                    (Some("single"), _) => 1,
                    (_, Some(max)) => max as usize,
                    _ => deltas.len(),
                };
                // The lowest and highest total a valid choice from this group can add. A group that is
                // not required, or has no option left, can be left alone and then adds nothing.
                let required = group["required"] == true;
                let lowest = prefix_extreme(deltas.iter().take(limit).copied(), |a, b| a.min(b));
                let highest = prefix_extreme(deltas.iter().rev().take(limit).copied(), |a, b| a.max(b));
                let lowest = match lowest {
                    Some(lowest) if required => lowest,
                    Some(lowest) => lowest.min(0),
                    None => 0,
                };
                let highest = match highest {
                    Some(highest) if required => highest,
                    Some(highest) => highest.max(0),
                    None => 0,
                };
                (low + lowest, high + highest)
            });
    (low.max(0) as i64, high.max(0) as i64)
}

/// The extreme of the running totals of the deltas in order; `None` when there is nothing to pick.
fn prefix_extreme(deltas: impl Iterator<Item = i128>, extreme: fn(i128, i128) -> i128) -> Option<i128> {
    let mut running = 0;
    deltas
        .map(|delta| {
            running += delta;
            running
        })
        .reduce(extreme)
}

fn delta(option: &Value, basis: i128) -> i128 {
    if option["adjustment_type"] == "fixed" {
        integer(&option["amount"])
    } else {
        percent_of(basis, integer(&option["percent_bp"]))
    }
}

/// Half up, away from zero, in whole-number arithmetic so half a rupiah never depends on floats.
fn percent_of(amount: i128, basis_points: i128) -> i128 {
    let scaled = amount * basis_points;
    scaled.signum() * ((scaled.abs() + 5000) / 10000)
}

/// Integer rupiah and basis points arrive as a number, or as the string the API prints money in.
fn integer(value: &Value) -> i128 {
    match value {
        Value::Number(number) => number.as_i128().unwrap_or_default(),
        Value::String(text) => text.trim().parse().unwrap_or_default(),
        _ => 0,
    }
}

fn patch_integer(object: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<i128> {
    let value = match object.get(key) {
        None | Some(Value::Null) => return None,
        Some(Value::Number(number)) => number.as_i128(),
        Some(Value::String(text)) => text.trim().parse().ok(),
        Some(_) => None,
    };
    match value {
        Some(value) => Some(value),
        None => {
            field_errors.insert(key.into(), json!(["Expected integer"]));
            None
        }
    }
}

fn is_known_option(groups: &Value, id: &str) -> bool {
    groups.as_array().into_iter().flatten().any(|group| {
        group["options"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|option| option["id"] == *id)
    })
}

fn refuse(message: &str) -> laravel::Error {
    rejected(StatusCode::BAD_REQUEST, message.to_owned())
}

fn require_owner(user: &AuthenticatedEmployee) -> Result<(), Response> {
    if user.role.code == "owner" {
        Ok(())
    } else {
        Err(forbidden("Hanya role Owner yang dapat mengelola opsi jasa."))
    }
}

#[derive(db::FromRow)]
struct GroupRow {
    id: Uuid,
    code: String,
    name: String,
    scope: String,
    selection: String,
    is_required: bool,
    max_select: Option<i32>,
    #[db(json)]
    options: Value,
}

impl GroupRow {
    fn to_api(&self) -> Value {
        json!({
            "id": self.id,
            "code": self.code,
            "name": self.name,
            "scope": self.scope,
            "selection": self.selection,
            "required": self.is_required,
            "max_select": self.max_select,
            "options": self.options,
        })
    }
}

#[derive(db::FromRow)]
struct EffortRow {
    id: Uuid,
    base_minutes: i32,
    difficulty_points: i32,
    diagnosis_required: bool,
    category_code: Option<String>,
    category_name: Option<String>,
}

#[derive(db::FromRow)]
struct LinkRow {
    service_id: Uuid,
    group_id: Uuid,
}

#[derive(db::FromRow)]
struct GroupRef {
    name: String,
    is_required: bool,
}

#[derive(db::FromRow)]
struct OptionRow {
    id: Uuid,
    group_id: Uuid,
    code: String,
    name: String,
    adjustment_type: String,
    amount: i64,
    percent_bp: i32,
    extra_minutes: i32,
    difficulty_points: i32,
    is_default: bool,
    is_active: bool,
}

impl OptionRow {
    fn to_api(&self) -> Value {
        json!({
            "id": self.id,
            "group_id": self.group_id,
            "code": self.code,
            "name": self.name,
            "adjustment_type": self.adjustment_type,
            "amount": self.amount.to_string(),
            "percent_bp": self.percent_bp,
            "extra_minutes": self.extra_minutes,
            "difficulty_points": self.difficulty_points,
            "is_default": self.is_default,
            "is_active": self.is_active,
        })
    }
}
