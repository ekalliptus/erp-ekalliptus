use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, AnyTransaction};
use laravel::prelude::*;
use laravel::str::Uuid;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct FinanceRejected(pub String);

/// Creates a sentinel error carrying an HTTP status and JSON message to abort and roll back a transaction.
pub fn rejected(status: StatusCode, message: impl Into<String>) -> laravel::Error {
    laravel::Error::new(status, FinanceRejected(message.into()))
}

/// Maps a sentinel rejection error from a transaction back into `{ "error": message }`, propagating unexpected errors.
pub fn into_rejected_response(error: laravel::Error) -> Result<Response, laravel::Error> {
    if error.type_name() == std::any::type_name::<FinanceRejected>() {
        let message = error.chain().next().map(|cause| cause.to_string()).unwrap_or_default();
        return Ok((error.status(), Json(json!({ "error": message }))).into_response());
    }
    Err(error)
}

#[derive(Clone, Debug, db::FromRow)]
pub struct LockedAccount {
    pub id: Uuid,
    pub name: String,
    pub balance: i64,
    pub is_active: bool,
}

/// Locks the requested accounts in deterministic ascending UUID string order to prevent deadlocks.
pub async fn lock_accounts_sorted(
    tx: &mut AnyTransaction<'_>,
    ids: &[Uuid],
    not_found_message: impl Fn(Uuid) -> String,
) -> laravel::Result<BTreeMap<Uuid, LockedAccount>> {
    let mut unique: BTreeMap<String, Uuid> = BTreeMap::new();
    for &id in ids {
        unique.insert(id.to_string(), id);
    }

    let mut out = BTreeMap::new();
    for id in unique.into_values() {
        let Some(acc) = db::query!(
            tx,
            "SELECT id, name, balance, is_active FROM finance_accounts WHERE id = {id} FOR UPDATE"
        )
        .select_one_as::<LockedAccount>()
        .await?
        else {
            return Err(rejected(StatusCode::NOT_FOUND, not_found_message(id)));
        };
        out.insert(id, acc);
    }
    Ok(out)
}

pub struct ModuleNotice<'a> {
    pub event_type: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub exclude_auth_user_id: Option<&'a str>,
    pub actor_employee_id: Option<Uuid>,
    pub entity_id: Option<&'a str>,
}

/// Inserts in-app notifications for every active employee whose role has `<module>:view`, excluding the actor.
pub async fn notify_module_viewers_in_tx(
    tx: &mut AnyTransaction<'_>,
    module: &str,
    notice: ModuleNotice<'_>,
) -> laravel::Result<usize> {
    notify_module_members_in_tx(tx, module, "view", notice).await
}

pub(crate) async fn notify_module_approvers_in_tx(
    tx: &mut AnyTransaction<'_>,
    module: &str,
    notice: ModuleNotice<'_>,
) -> laravel::Result<usize> {
    notify_module_members_in_tx(tx, module, "approve", notice).await
}

async fn notify_module_members_in_tx(
    tx: &mut AnyTransaction<'_>,
    module: &str,
    action: &str,
    notice: ModuleNotice<'_>,
) -> laravel::Result<usize> {
    let rows = db::query!(
        tx,
        "SELECT e.auth_user_id
         FROM employees e
         JOIN role_permissions rp ON rp.role_id = e.role_id
         JOIN permissions p ON p.id = rp.permission_id
         WHERE p.module = {module}
           AND p.action = {action}
           AND e.is_active = true
           AND e.auth_user_id IS NOT NULL"
    )
    .select_as::<String>()
    .await?;

    let recipients: BTreeSet<String> = rows
        .into_iter()
        .filter(|id| !id.is_empty() && notice.exclude_auth_user_id != Some(id.as_str()))
        .collect();

    let count = recipients.len();
    for recipient_auth_user_id in recipients {
        db::query!(
            tx,
            "INSERT INTO notifications (
                recipient_auth_user_id, actor_employee_id, module, event_type,
                title, body, entity_id
             ) VALUES (
                {recipient_auth_user_id}, {notice.actor_employee_id}, {module}, {notice.event_type},
                {notice.title}, {notice.body}, {notice.entity_id}
             )"
        )
        .insert()
        .await?;
    }
    Ok(count)
}

pub fn parse_positive_rupiah_value(val: &Value) -> Option<i64> {
    let parsed = match val {
        Value::Number(num) => num.as_i64(),
        Value::String(text) => {
            let trimmed = text.trim();
            let mut chars = trimmed.chars();
            let valid =
                chars.next().is_some_and(|first| ('1'..='9').contains(&first)) && chars.all(|ch| ch.is_ascii_digit());
            if valid { trimmed.parse::<i64>().ok() } else { None }
        }
        _ => None,
    };
    parsed.filter(|&v| v > 0)
}

pub fn parse_required_positive_rupiah(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<i64> {
    match object.get(key) {
        Some(val) => parse_positive_rupiah_value(val).or_else(|| {
            field_errors.insert(key.into(), json!(["Expected positive integer or digit string"]));
            None
        }),
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

pub fn parse_optional_nullable_positive_rupiah(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<i64> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(val) => parse_positive_rupiah_value(val).or_else(|| {
            field_errors.insert(key.into(), json!(["Expected positive integer or digit string"]));
            None
        }),
    }
}

pub fn parse_required_enum(
    object: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        Some(Value::String(val)) if allowed.contains(&val.as_str()) => Some(val.clone()),
        Some(_) => {
            field_errors.insert(key.into(), json!([format!("Expected one of {}", allowed.join(", "))]));
            None
        }
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
    }
}

pub fn parse_required_date_ymd(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None => {
            field_errors.insert(key.into(), json!(["Required"]));
            None
        }
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if is_valid_ymd(trimmed) {
                Some(trimmed.to_owned())
            } else {
                field_errors.insert(key.into(), json!(["Expected date in YYYY-MM-DD format"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected date in YYYY-MM-DD format"]));
            None
        }
    }
}

pub fn parse_optional_nullable_date_ymd(
    object: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if is_valid_ymd(trimmed) {
                Some(trimmed.to_owned())
            } else {
                field_errors.insert(key.into(), json!(["Expected date in YYYY-MM-DD format"]));
                None
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected date in YYYY-MM-DD format"]));
            None
        }
    }
}

fn is_valid_ymd(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let Ok(year) = s[0..4].parse::<i32>() else { return false };
    let Ok(month) = s[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = s[8..10].parse::<u32>() else { return false };
    if !(1..=12).contains(&month) || day < 1 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    day <= max_day
}

pub fn build_pos_sale_number() -> String {
    let ymd = laravel::now()
        .in_tz("Asia/Jakarta")
        .expect("Asia/Jakarta timezone should exist")
        .format("%y%m%d");
    let mut bytes = [0u8; 2];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should provide 2 bytes");
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut suffix = String::with_capacity(4);
    for byte in bytes {
        suffix.push(HEX[usize::from(byte >> 4)] as char);
        suffix.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    format!("POS-{ymd}-{suffix}")
}

pub fn compute_pos_discount(subtotal: i128, discount_type: &str, discount_value: i128) -> Result<i128, &'static str> {
    match discount_type {
        "none" => Ok(0),
        "percent" => {
            if !(0..=100).contains(&discount_value) {
                return Err("Diskon persentase harus antara 0 sampai 100%.");
            }
            Ok((subtotal * discount_value) / 100)
        }
        "amount" => {
            if discount_value < 0 || discount_value > subtotal {
                return Err("Diskon nominal tidak boleh melebihi subtotal.");
            }
            Ok(discount_value)
        }
        _ => Ok(0),
    }
}

pub fn unique_constraint_name(error: &laravel::Error) -> Option<String> {
    let text = error.to_string();
    if !text.contains("duplicate key value violates unique constraint") {
        return None;
    }
    text.split("unique constraint \"")
        .nth(1)?
        .split('"')
        .next()
        .map(str::to_owned)
}
