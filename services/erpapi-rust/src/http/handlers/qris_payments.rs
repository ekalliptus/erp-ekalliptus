//! QRIS payments the cashier waits for, and the signals from the merchant's phone that confirm them.
//!
//! The cashier opens a payment for a sale's total; the customer is asked for that total minus a
//! unique code of Rp 1 to 99, so each waiting payment has an amount of its own. The pay-relay app
//! on the merchant's phone reads the wallet's money-in notification and posts the amount here,
//! signed the way EL-Saver's server takes it. The cashier's screen sees the payment turn paid and
//! books the sale with the code as a discount (`finance_pos::book_sale`).

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};

use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::{into_rejected_response, rejected};
use crate::actions::qris;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::config::services::Payments;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

/// How long the cashier waits for the money before the payment lapses.
const WAIT_MINUTES: i64 = 30;
/// A notification must arrive within this many seconds of being signed.
const SIGNAL_TOLERANCE_SECONDS: i64 = 300;
const MIN_AMOUNT: i64 = 1_000;
const MAX_AMOUNT: i64 = 10_000_000_000;

#[derive(Clone, Debug, db::FromRow)]
struct PaymentRow {
    id: Uuid,
    amount: i64,
    unique_code: i32,
    gross_amount: i64,
    status: String,
    confirmed_via: Option<String>,
    sale_id: Option<Uuid>,
    lapsed: bool,
}

impl PaymentRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "amount": self.amount,
            "unique_code": self.unique_code,
            "gross_amount": self.gross_amount,
            // A payment nobody paid in time is over, even before the next one sweeps it away.
            "status": if self.lapsed { "expired" } else { self.status.as_str() },
            "confirmed_via": self.confirmed_via,
            "sale_id": self.sale_id,
        })
    }
}

fn payments() -> Payments {
    laravel::config().section::<Payments>().clone()
}

fn whole_amount(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        _ => None,
    }
}

/// `POST /api/finance/pos/qris-payments`: opens a payment for `amount` and the QR that asks for it.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let body = body_of(&request);
    let Some(amount) = whole_amount(body.get("amount")).filter(|a| (MIN_AMOUNT..=MAX_AMOUNT).contains(a)) else {
        return Ok(invalid(
            json!({ "formErrors": [], "fieldErrors": { "amount": ["Expected a whole rupiah from 1000"] } }),
        ));
    };
    let static_qris = payments().static_qris.unwrap_or_default();
    if qris::validate_static(&static_qris).is_err() {
        return Ok(unavailable("QRIS toko belum diatur. Hubungi Owner."));
    }

    let created_by = user.employee.id;
    let outcome = db::transaction(async |tx| {
        // Payments nobody paid in time give their amounts back.
        db::query!(
            tx,
            "UPDATE qris_payments SET status = 'cancelled'
             WHERE status = 'pending' AND created_at < now() - {WAIT_MINUTES} * interval '1 minute'"
        )
        .update()
        .await?;
        // An amount used in the last hour is not handed out again: the phone skips a notification
        // of an amount it already reported in the last ten minutes.
        let low = amount - 99;
        let used = db::query!(
            tx,
            "SELECT gross_amount FROM qris_payments
             WHERE gross_amount BETWEEN {low} AND {amount} AND created_at > now() - interval '1 hour'"
        )
        .select_as::<i64>()
        .await?;

        let mut order = [0u8; 99];
        SystemRandom::new()
            .fill(&mut order)
            .map_err(|_| rejected(StatusCode::INTERNAL_SERVER_ERROR, "Gagal membuat kode unik."))?;
        let mut codes: Vec<i32> = (1..=99).collect();
        codes.sort_by_key(|code| order[usize::try_from(*code).unwrap_or(1) - 1]);

        for code in codes {
            let gross = amount - i64::from(code);
            if used.contains(&gross) {
                continue;
            }
            let inserted = db::query!(
                tx,
                "INSERT INTO qris_payments (amount, unique_code, gross_amount, created_by)
                 VALUES ({amount}, {code}, {gross}, {created_by})
                 ON CONFLICT (gross_amount) WHERE status = 'pending' DO NOTHING
                 RETURNING id"
            )
            .insert_returning_as::<Uuid>()
            .await?;
            if let Some(id) = inserted {
                return load(tx, id).await;
            }
        }
        Err(rejected(
            StatusCode::SERVICE_UNAVAILABLE,
            "Terlalu banyak pembayaran QRIS untuk nominal ini. Coba lagi sebentar.",
        ))
    })
    .await;
    let row = match outcome {
        Ok(row) => row,
        Err(error) => return into_rejected_response(error),
    };
    let qr = qris::to_dynamic(&static_qris, u64::try_from(row.gross_amount).unwrap_or(0))
        .map_err(|message| rejected(StatusCode::SERVICE_UNAVAILABLE, message));
    let qr = match qr {
        Ok(qr) => qr,
        Err(error) => return into_rejected_response(error),
    };
    let tags = qris::parse(&qr).unwrap_or_default();
    let merchant = tags.iter().find(|(tag, _)| tag == "59").map(|(_, value)| value.clone());
    let mut answer = row.to_json();
    answer["qris"] = json!(qr);
    answer["merchant_name"] = json!(merchant);
    answer["expires_in_seconds"] = json!(WAIT_MINUTES * 60);
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

async fn load(tx: &mut laravel::db::AnyTransaction<'_>, id: Uuid) -> laravel::Result<PaymentRow> {
    db::query!(
        tx,
        "SELECT id, amount, unique_code, gross_amount, status, confirmed_via, sale_id,
                (status = 'pending' AND created_at < now() - {WAIT_MINUTES} * interval '1 minute') AS lapsed
         FROM qris_payments WHERE id = {id}"
    )
    .select_one_as::<PaymentRow>()
    .await?
    .ok_or_else(|| rejected(StatusCode::NOT_FOUND, "Pembayaran QRIS tidak ditemukan."))
}

/// `GET /api/finance/pos/qris-payments/{id}`: whether the money has arrived yet.
pub async fn show(
    Authenticated(_user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid payment id UUID.")));
    };
    match db::transaction(async |tx| load(tx, id).await).await {
        Ok(row) => Ok(Json(row.to_json()).into_response()),
        Err(error) => into_rejected_response(error),
    }
}

/// `POST /api/finance/pos/qris-payments/{id}/cancel`: the cashier stopped waiting. Money that
/// already arrived cannot be cancelled away; the sale has to be booked.
pub async fn cancel(
    Authenticated(_user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(id) = parse_uuid(&id) else {
        return Ok(invalid(json!("Invalid payment id UUID.")));
    };
    let outcome = db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE qris_payments SET status = 'cancelled' WHERE id = {id} AND status = 'pending'"
        )
        .update()
        .await?;
        let row = load(tx, id).await?;
        if row.status == "paid" {
            return Err(rejected(
                StatusCode::CONFLICT,
                "Uang untuk pembayaran ini sudah masuk; selesaikan penjualannya.",
            ));
        }
        Ok(row)
    })
    .await;
    match outcome {
        Ok(row) => Ok(Json(row.to_json()).into_response()),
        Err(error) => into_rejected_response(error),
    }
}

fn unavailable(message: &str) -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": message }))).into_response()
}

fn refused(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// `POST /api/public/qris/webhook`: the merchant's phone saw money arrive. Signed with HMAC-SHA256
/// over `order_id|gross_amount|status|timestamp|nonce`, as pay-relay signs it for EL-Saver.
pub async fn webhook(request: Request) -> laravel::Result<Response> {
    let secret = payments().relay_secret.unwrap_or_default();
    if secret.is_empty() {
        return Ok(unavailable("Webhook QRIS belum diatur."));
    }
    let body = body_of(&request);
    let text = |key: &str| match body.get(key) {
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let order_id = text("order_id");
    let gross_text = text("gross_amount");
    let status = match text("status") {
        s if s.is_empty() => "settlement".to_owned(),
        s => s,
    };
    let nonce = text("nonce");
    let signature = text("signature");
    let (Some(gross), Ok(timestamp)) = (whole_amount(body.get("gross_amount")), text("timestamp").parse::<i64>())
    else {
        return Ok(refused(StatusCode::BAD_REQUEST, "Sinyal QRIS tidak lengkap."));
    };
    let nonce_ok =
        (8..=128).contains(&nonce.len()) && nonce.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if !nonce_ok {
        return Ok(refused(StatusCode::FORBIDDEN, "Nonce sinyal tidak sah."));
    }
    let now = laravel::now().timestamp().as_second();
    if (now - timestamp).abs() > SIGNAL_TOLERANCE_SECONDS {
        return Ok(refused(StatusCode::FORBIDDEN, "Sinyal QRIS kedaluwarsa."));
    }
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let message = format!("{order_id}|{gross_text}|{status}|{timestamp}|{nonce}");
    let signed = decode_hex(&signature).is_some_and(|tag| hmac::verify(&key, message.as_bytes(), &tag).is_ok());
    if !signed {
        return Ok(refused(StatusCode::FORBIDDEN, "Tanda tangan sinyal tidak sah."));
    }

    let settled = matches!(status.to_ascii_lowercase().as_str(), "settlement" | "paid" | "success");
    let outcome = db::transaction(async |tx| {
        let fresh = db::query!(
            tx,
            "INSERT INTO qris_payment_signals (nonce, gross_amount) VALUES ({nonce}, {gross})
             ON CONFLICT (nonce) DO NOTHING RETURNING nonce"
        )
        .insert_returning_as::<String>()
        .await?;
        if fresh.is_none() {
            return Err(rejected(StatusCode::CONFLICT, "Sinyal ini sudah diterima."));
        }
        if !settled {
            return Ok(json!({ "status": "ignored" }));
        }
        let waiting = db::query!(
            tx,
            "SELECT id FROM qris_payments
             WHERE status = 'pending' AND gross_amount = {gross}
               AND created_at > now() - {WAIT_MINUTES} * interval '1 minute'
             FOR UPDATE"
        )
        .select_one_as::<Uuid>()
        .await?;
        // Money for no waiting payment (or one of EL-Saver's) is kept as a signal and nothing more.
        let Some(id) = waiting else {
            return Ok(json!({ "status": "unmatched" }));
        };
        db::query!(
            tx,
            "UPDATE qris_payments SET status = 'paid', paid_at = now(), confirmed_via = 'relay' WHERE id = {id}"
        )
        .update()
        .await?;
        db::query!(
            tx,
            "UPDATE qris_payment_signals SET payment_id = {id} WHERE nonce = {nonce}"
        )
        .update()
        .await?;
        emit_erp_event_in_tx(
            tx,
            "erp:finance",
            "qris_payment_paid",
            &json!({ "payment_id": id, "gross_amount": gross }),
        )
        .await?;
        Ok(json!({ "status": "ok", "paid": true, "payment_id": id }))
    })
    .await;
    match outcome {
        Ok(answer) if answer["status"] == "unmatched" => Ok(refused(
            StatusCode::NOT_FOUND,
            "Tidak ada pembayaran QRIS yang menunggu nominal ini.",
        )),
        Ok(answer) => Ok(Json(answer).into_response()),
        Err(error) => into_rejected_response(error),
    }
}
