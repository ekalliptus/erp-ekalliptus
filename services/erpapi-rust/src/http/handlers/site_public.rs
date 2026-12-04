use laravel::http::Request;
use laravel::prelude::*;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

use crate::actions::ai_provider::AiChatMessage;
use crate::actions::rate_limit::{check_rate_limit, client_ip};
use crate::actions::web_supabase::{
    WebSupabaseCredentials, fetch_admin_replies, find_consultation_by_session, has_open_lead_by_whatsapp,
    insert_audit_log_best_effort, insert_consultation, insert_consultation_messages, insert_lead_best_effort,
    insert_order, notify_admin_best_effort, update_consultation, upsert_consultation,
};
use crate::config::services::WebSite;
use crate::http::handlers::ai_public::{execute_public_consult, fetch_consult_config_summary};

const MAX_PUBLIC_BODY_BYTES: usize = 16_384;
const CONSULT_SESSION_COOKIE: &str = "consult-session";

const DEFAULT_SITE_ORIGINS: &[&str] = &[
    "https://ekalliptus.com",
    "https://www.ekalliptus.com",
    "https://my.ekalliptus.com",
    "https://myekalliptus.pages.dev",
    "http://localhost:3000",
    "http://localhost:4321",
    "http://localhost:5173",
];

const SITE_FALLBACK_REPLIES: &[&str] = &[
    "Terima kasih atas pertanyaan Anda. Untuk informasi lebih detail, silakan hubungi kami melalui WhatsApp di +62 819-9990-0306 atau kunjungi halaman order kami di ekalliptus.com/id/order.",
    "Pertanyaan yang bagus. Tim Ekalliptus siap membantu kebutuhan website, aplikasi mobile, dan sistem ERP Anda. Hubungi WhatsApp +62 819-9990-0306 untuk diskusi cepat.",
    "Saat ini asisten AI sedang dalam mode cadangan. Untuk respons cepat bersama tim, silakan beralih ke tab WhatsApp atau hubungi +62 819-9990-0306.",
];

fn site_json(status: StatusCode, body: Value, cache_control: &str) -> Response {
    let mut response = (status, Json(body)).into_response();
    response.headers_mut().insert(
        "cache-control",
        cache_control.parse().expect("valid cache-control header"),
    );
    response.headers_mut().insert(
        "x-content-type-options",
        "nosniff".parse().expect("valid x-content-type-options header"),
    );
    response
}

fn self_request_origin(request: &Request) -> Option<String> {
    let host = request
        .header("x-forwarded-host")
        .or_else(|| request.header("host"))
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let raw_proto = request
        .header("x-forwarded-proto")
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let is_local = host.starts_with("localhost") || host.starts_with("127.0.0.1") || host.starts_with("[::1]");
    let proto = match raw_proto.as_str() {
        "http" => "http",
        "https" => "https",
        _ if is_local => "http",
        _ => "https",
    };
    Some(format!("{proto}://{host}").to_ascii_lowercase())
}

fn is_allowed_origin(origin: &str, request: &Request) -> bool {
    let normalized = origin.trim().trim_end_matches('/').to_ascii_lowercase();
    if normalized.is_empty() {
        return false;
    }

    if let Some(self_origin) = self_request_origin(request)
        && normalized == self_origin.trim_end_matches('/')
    {
        return true;
    }

    if DEFAULT_SITE_ORIGINS.contains(&normalized.as_str()) {
        return true;
    }

    let config = laravel::config();
    let web = config.section::<WebSite>();
    web.allowed_origins.as_deref().is_some_and(|raw| {
        raw.split(',')
            .map(|item| item.trim().trim_end_matches('/').to_ascii_lowercase())
            .any(|item| !item.is_empty() && !item.contains('*') && item == normalized)
    })
}

async fn read_public_site_json(
    request: &Request,
    bucket: &str,
    limit: u32,
) -> laravel::Result<Result<Map<String, Value>, Response>> {
    let origin = request.header("origin").unwrap_or_default();
    if !is_allowed_origin(origin, request) {
        return Ok(Err(site_json(
            StatusCode::FORBIDDEN,
            json!({ "error": "Forbidden" }),
            "no-store",
        )));
    }

    let content_type = request
        .header("content-type")
        .and_then(|v| v.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if content_type != "application/json" {
        return Ok(Err(site_json(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            json!({ "error": "Expected application/json" }),
            "no-store",
        )));
    }

    let ip = client_ip(request);
    if !check_rate_limit(&format!("{bucket}:{ip}"), limit, 60_000).await? {
        return Ok(Err(site_json(
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "Too many requests" }),
            "no-store",
        )));
    }

    let Some(raw) = request.content() else {
        return Ok(Err(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid JSON body" }),
            "no-store",
        )));
    };
    if raw.len() > MAX_PUBLIC_BODY_BYTES {
        return Ok(Err(site_json(
            StatusCode::PAYLOAD_TOO_LARGE,
            json!({ "error": "Request too large" }),
            "no-store",
        )));
    }

    match serde_json::from_slice::<Value>(raw) {
        Ok(Value::Object(map)) => Ok(Ok(map)),
        _ => Ok(Err(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid JSON body" }),
            "no-store",
        ))),
    }
}

fn valid_text(value: Option<&Value>, min: usize, max: usize) -> Option<&str> {
    let text = value?.as_str()?;
    let trimmed_len = text.trim().chars().count();
    let raw_len = text.chars().count();
    if trimmed_len >= min && raw_len <= max {
        Some(text)
    } else {
        None
    }
}

/// Validates an RFC 4122 UUID v4 string (`8-4-4-4-12` hex with version `4` and variant `[89ab]`).
pub fn is_valid_uuid_v4(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (idx, &b) in bytes.iter().enumerate() {
        match idx {
            8 | 13 | 18 | 23 => {
                if b != b'-' {
                    return false;
                }
            }
            14 => {
                if b != b'4' {
                    return false;
                }
            }
            19 => {
                if !matches!(b, b'8' | b'9' | b'a' | b'b' | b'A' | b'B') {
                    return false;
                }
            }
            _ => {
                if !b.is_ascii_hexdigit() {
                    return false;
                }
            }
        }
    }
    true
}

fn new_uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should provide 16 bytes");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

/// Normalizes Indonesian phone input: strips non-digits and replaces a single leading `0` with `62`.
pub fn normalize_whatsapp(input: &str) -> String {
    let cleaned: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
    if let Some(rest) = cleaned.strip_prefix('0') {
        format!("62{rest}")
    } else {
        cleaned
    }
}

/// Returns `true` when the normalized WhatsApp number starts with `62` and has 9 to 15 digits.
pub fn is_valid_whatsapp(input: &str) -> bool {
    let normalized = normalize_whatsapp(input);
    normalized.starts_with("62") && (9..=15).contains(&normalized.len())
}

fn strip_paired_tag_ci(input: &str, open_tag: &str, close_tag: &str) -> String {
    let mut out = input.to_owned();
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(start) = lower.find(open_tag) else {
            break;
        };
        if let Some(rel_end) = lower[start..].find(close_tag) {
            let end = start + rel_end + close_tag.len();
            out.replace_range(start..end, "");
        } else {
            out.truncate(start);
            break;
        }
    }
    out
}

fn strip_substr_ci(input: &str, needle: &str) -> String {
    let mut out = input.to_owned();
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(start) = lower.find(needle) else {
            break;
        };
        out.replace_range(start..start + needle.len(), "");
    }
    out
}

fn strip_inline_event_attrs(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let lower_slice = input[i..].to_ascii_lowercase();
        if lower_slice.starts_with("on") && i + 2 < bytes.len() && bytes[i + 2].is_ascii_alphabetic() {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let quote = bytes[j];
                    j += 1;
                    while j < bytes.len() && bytes[j] != quote {
                        j += 1;
                    }
                    if j < bytes.len() {
                        j += 1;
                    }
                    i = j;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().expect("valid UTF-8 char");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Strips dangerous HTML/script payloads and em dashes from visitor chat input.
pub fn sanitize_consult_message(raw: &str) -> String {
    let mut clean = strip_paired_tag_ci(raw, "<script", "</script>");
    clean = strip_paired_tag_ci(&clean, "<iframe", "</iframe>");
    clean = strip_paired_tag_ci(&clean, "<?php", "?>");
    clean = strip_substr_ci(&clean, "javascript:");
    clean = strip_substr_ci(&clean, "<img");
    clean = strip_inline_event_attrs(&clean);
    clean = clean.replace('\u{2014}', ", ");
    clean.trim().chars().take(1000).collect()
}

fn extract_cookie<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    let raw = request.header("cookie")?;
    for pair in raw.split(';') {
        if let Some((k, v)) = pair.split_once('=')
            && k.trim() == name
        {
            return Some(v.trim());
        }
    }
    None
}

fn build_session_cookie(session_id: &str, request: &Request) -> String {
    let is_https = self_request_origin(request).is_some_and(|origin| origin.starts_with("https://"));
    let secure = if is_https { "; Secure" } else { "" };
    format!(
        "{CONSULT_SESSION_COOKIE}={session_id}; HttpOnly{secure}; SameSite=Strict; Path=/api/public/site/consult; Max-Age=86400"
    )
}

fn pick_site_fallback() -> &'static str {
    let mut b = [0u8; 1];
    let _ = SystemRandom::new().fill(&mut b);
    SITE_FALLBACK_REPLIES[usize::from(b[0]) % SITE_FALLBACK_REPLIES.len()]
}

fn now_iso_utc() -> String {
    laravel::now().timestamp().to_string()
}

fn now_ymd_utc() -> String {
    laravel::now()
        .in_tz("UTC")
        .expect("UTC timezone should exist")
        .format("%Y-%m-%d")
}

/// `GET /api/public/site/consult`: returns eBot widget status for `ekalliptus.com`.
pub async fn consult_status(_request: Request) -> laravel::Result<Response> {
    let summary = fetch_consult_config_summary().await?;
    Ok(site_json(
        StatusCode::OK,
        json!({
            "enabled": summary.enabled,
            "ready": summary.enabled && summary.configured,
            "assistant_name": summary.assistant_name,
            "greeting_message": summary.greeting_message,
        }),
        "public, max-age=15",
    ))
}

/// `POST /api/public/site/consult`: public AI consultation endpoint matching `/api/consult`.
pub async fn consult_chat(request: Request) -> laravel::Result<Response> {
    let body = match read_public_site_json(&request, "site-consult", 20).await? {
        Ok(map) => map,
        Err(resp) => return Ok(resp),
    };

    let Some(raw_messages) = body.get("messages").and_then(Value::as_array) else {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Messages array is required" }),
            "no-store",
        ));
    };
    if raw_messages.is_empty() {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Messages array is required" }),
            "no-store",
        ));
    }

    let start = raw_messages.len().saturating_sub(10);
    let mut sanitized = Vec::with_capacity(raw_messages.len() - start);
    for entry in &raw_messages[start..] {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let Some(role) = obj.get("role").and_then(Value::as_str) else {
            continue;
        };
        if !matches!(role, "user" | "assistant") {
            continue;
        }
        let Some(content_raw) = obj.get("content").and_then(Value::as_str) else {
            continue;
        };
        let cleaned = sanitize_consult_message(content_raw);
        if !cleaned.is_empty() {
            sanitized.push(AiChatMessage {
                role: role.to_owned(),
                content: cleaned,
            });
        }
    }

    if sanitized.is_empty() {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid messages" }),
            "no-store",
        ));
    }

    let locale = body
        .get("locale")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| (2..=10).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-'))
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "id".to_owned());

    let result = match execute_public_consult(sanitized, locale).await {
        Ok(val) => val,
        Err(_) => {
            return Ok(site_json(
                StatusCode::OK,
                json!({ "reply": pick_site_fallback(), "handoff": false }),
                "no-store",
            ));
        }
    };

    let enabled = result.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    let reply = result
        .get("reply")
        .and_then(Value::as_str)
        .map(|s| s.replace('\u{2014}', ", "))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| pick_site_fallback().to_owned());
    let handoff = result.get("handoff").and_then(Value::as_bool).unwrap_or(false);

    let payload = if !enabled {
        json!({ "reply": reply, "handoff": false, "disabled": true })
    } else {
        json!({ "reply": reply, "handoff": handoff })
    };

    Ok(site_json(StatusCode::OK, payload, "no-store"))
}

/// `POST /api/public/site/order`: creates a price-free website order request and CRM lead.
pub async fn create_order(request: Request) -> laravel::Result<Response> {
    let body = match read_public_site_json(&request, "site-order", 10).await? {
        Ok(map) => map,
        Err(resp) => return Ok(resp),
    };

    let Some(name_raw) = valid_text(body.get("customer_name"), 2, 120) else {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "success": false, "error": "Nama tidak valid" }),
            "no-store",
        ));
    };
    let Some(desc_raw) = valid_text(body.get("description"), 10, 5000) else {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "success": false, "error": "Deskripsi terlalu pendek (min 10 karakter)" }),
            "no-store",
        ));
    };
    let service_key = body.get("service_type").and_then(Value::as_str).unwrap_or("");
    let service_type = match service_key {
        "web" => "website",
        "mobile" => "mobile",
        "maintenance" => "service_device",
        _ => {
            return Ok(site_json(
                StatusCode::BAD_REQUEST,
                json!({ "success": false, "error": "Layanan tidak valid" }),
                "no-store",
            ));
        }
    };
    let Some(wa_raw) = valid_text(body.get("whatsapp"), 6, 32) else {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "success": false, "error": "Nomor WhatsApp tidak valid" }),
            "no-store",
        ));
    };
    if !is_valid_whatsapp(wa_raw) {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "success": false, "error": "Nomor WhatsApp tidak valid" }),
            "no-store",
        ));
    }

    let Some(creds) = WebSupabaseCredentials::from_config() else {
        return Ok(site_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "success": false, "error": "Layanan sementara tidak tersedia. Hubungi WhatsApp." }),
            "no-store",
        ));
    };

    let name = name_raw.trim();
    let desc = desc_raw.trim();
    let wa = normalize_whatsapp(wa_raw);

    let order_payload = json!({
        "customer_name": name,
        "whatsapp": wa,
        "service_type": service_type,
        "description": desc,
        "price": Value::Null,
        "scope": { "source": "web_form", "description": desc },
        "pricing": {},
        "status": "new",
        "schedule_date": now_ymd_utc(),
        "schedule_time": "10:00",
        "delivery_method": "pickup"
    });

    let Ok(Some(order_id)) = insert_order(&creds, &order_payload).await else {
        return Ok(site_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "success": false, "error": "Gagal membuat order" }),
            "no-store",
        ));
    };

    let short_id: String = order_id.chars().take(8).collect();
    insert_lead_best_effort(
        &creds,
        &json!({
            "name": name,
            "whatsapp": wa,
            "service_interest": service_type,
            "stage": "new",
            "source": "direct_order",
            "order_id": order_id,
            "estimated_value": Value::Null,
            "notes": format!("Auto-created from order {short_id}")
        }),
    )
    .await;

    Ok(site_json(
        StatusCode::OK,
        json!({
            "success": true,
            "data": {
                "orderId": order_id,
                "customerName": name,
                "whatsapp": wa,
                "serviceType": service_key,
            }
        }),
        "no-store",
    ))
}

/// `POST /api/public/site/consult/admin`: creates or resumes a human-admin handoff session.
pub async fn consult_admin_handoff(request: Request) -> laravel::Result<Response> {
    let body = match read_public_site_json(&request, "site-consult-admin", 10).await? {
        Ok(map) => map,
        Err(resp) => return Ok(resp),
    };

    let Some(message) = valid_text(body.get("message"), 1, 2000) else {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid consultation" }),
            "no-store",
        ));
    };
    let visitor_name_opt = match body.get("visitor_name") {
        None | Some(Value::Null) => None,
        other => match valid_text(other, 1, 120) {
            Some(v) => Some(v),
            None => {
                return Ok(site_json(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "Invalid consultation" }),
                    "no-store",
                ));
            }
        },
    };
    if let Some(wa) = body.get("whatsapp")
        && !wa.is_null()
        && valid_text(Some(wa), 6, 32).is_none()
    {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid consultation" }),
            "no-store",
        ));
    }
    if let Some(email) = body.get("email")
        && !email.is_null()
        && valid_text(Some(email), 3, 254).is_none()
    {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid consultation" }),
            "no-store",
        ));
    }

    let mut validated_history: Vec<(String, String)> = Vec::new();
    if let Some(history_val) = body.get("history")
        && !history_val.is_null()
    {
        let Some(arr) = history_val.as_array() else {
            return Ok(site_json(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid consultation" }),
                "no-store",
            ));
        };
        if arr.len() > 10 {
            return Ok(site_json(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid consultation" }),
                "no-store",
            ));
        }
        for item in arr {
            let Some(obj) = item.as_object() else {
                return Ok(site_json(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "Invalid consultation" }),
                    "no-store",
                ));
            };
            let Some(role) = obj.get("role").and_then(Value::as_str) else {
                return Ok(site_json(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "Invalid consultation" }),
                    "no-store",
                ));
            };
            if !matches!(role, "user" | "assistant") {
                return Ok(site_json(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "Invalid consultation" }),
                    "no-store",
                ));
            }
            let Some(content) = valid_text(obj.get("content"), 1, 2000) else {
                return Ok(site_json(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "Invalid consultation" }),
                    "no-store",
                ));
            };
            validated_history.push((role.to_owned(), content.to_owned()));
        }
    }

    let Some(creds) = WebSupabaseCredentials::from_config() else {
        return Ok(site_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "Service unavailable" }),
            "no-store",
        ));
    };

    let session_id = match extract_cookie(&request, CONSULT_SESSION_COOKIE) {
        Some(existing) if is_valid_uuid_v4(existing) => existing.to_owned(),
        _ => new_uuid_v4(),
    };
    let visitor_name = visitor_name_opt.unwrap_or("Pengunjung");
    let preview: String = if message.chars().count() > 200 {
        format!("{}...", message.chars().take(200).collect::<String>())
    } else {
        message.to_owned()
    };
    let now_iso = now_iso_utc();

    let Ok(existing) = find_consultation_by_session(&creds, &session_id).await else {
        return Ok(site_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "Failed to create consultation" }),
            "no-store",
        ));
    };

    let consultation_id = match existing {
        Some((id, unread)) => {
            let Ok(Some(updated_id)) = update_consultation(
                &creds,
                &id,
                &json!({
                    "visitor_name": visitor_name,
                    "status": "scheduled",
                    "last_message": preview,
                    "last_message_at": now_iso,
                    "unread_count": unread.saturating_add(1),
                }),
            )
            .await
            else {
                return Ok(site_json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    json!({ "error": "Failed to create consultation" }),
                    "no-store",
                ));
            };
            updated_id
        }
        None => {
            let Ok(Some(upserted_id)) = upsert_consultation(
                &creds,
                &json!({
                    "session_id": session_id,
                    "visitor_name": visitor_name,
                    "status": "scheduled",
                    "last_message": preview,
                    "last_message_at": now_iso,
                    "unread_count": 1,
                }),
            )
            .await
            else {
                return Ok(site_json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    json!({ "error": "Failed to create consultation" }),
                    "no-store",
                ));
            };
            upserted_id
        }
    };

    let wa_opt = body.get("whatsapp").and_then(Value::as_str);
    let should_create_lead = match wa_opt {
        Some(wa) => !has_open_lead_by_whatsapp(&creds, wa).await,
        None => true,
    };
    if should_create_lead {
        let lead_name = if visitor_name != "Pengunjung" {
            visitor_name
        } else {
            "Visitor"
        };
        let email_val = body.get("email").and_then(Value::as_str);
        insert_lead_best_effort(
            &creds,
            &json!({
                "name": lead_name,
                "whatsapp": wa_opt,
                "email": email_val,
                "service_interest": Value::Null,
                "stage": "contacted",
                "source": "consultation",
                "consultation_id": consultation_id,
                "notes": "Auto-created from consultation handoff"
            }),
        )
        .await;
    }

    let mut rows: Vec<Value> = Vec::with_capacity(validated_history.len() + 1);
    let hist_len = validated_history.len();
    for (idx, (role, content)) in validated_history.iter().enumerate() {
        if idx + 1 == hist_len && role == "user" && content == message {
            continue;
        }
        let sender_type = if role == "assistant" { "bot" } else { "visitor" };
        let sender_name = if sender_type == "bot" { "eBot" } else { visitor_name };
        rows.push(json!({
            "consultation_id": consultation_id,
            "session_id": session_id,
            "sender_type": sender_type,
            "sender_name": sender_name,
            "content": content.chars().take(2000).collect::<String>(),
        }));
    }
    rows.push(json!({
        "consultation_id": consultation_id,
        "session_id": session_id,
        "sender_type": "visitor",
        "sender_name": visitor_name,
        "content": message.chars().take(2000).collect::<String>(),
    }));

    if !matches!(insert_consultation_messages(&creds, &rows).await, Ok(true)) {
        return Ok(site_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "Failed to save messages" }),
            "no-store",
        ));
    }

    insert_audit_log_best_effort(
        &creds,
        &json!({
            "table_name": "consultations",
            "action": "admin_handoff",
            "new_values": {
                "message": message,
                "history": body.get("history").cloned().unwrap_or_else(|| json!([])),
                "session_id": session_id,
                "timestamp": now_iso_utc(),
            }
        }),
    )
    .await;

    notify_admin_best_effort(
        &creds,
        &json!({
            "type": "consultation_handoff",
            "message": message,
            "session_id": session_id,
            "timestamp": now_iso_utc(),
        }),
    )
    .await;

    let mut resp = site_json(
        StatusCode::OK,
        json!({ "success": true, "session_id": session_id }),
        "no-store",
    );
    resp.headers_mut().insert(
        "set-cookie",
        build_session_cookie(&session_id, &request)
            .parse()
            .expect("valid set-cookie header"),
    );
    Ok(resp)
}

/// `POST /api/public/site/consult/send`: sends a visitor follow-up using the server-issued cookie.
pub async fn consult_send(request: Request) -> laravel::Result<Response> {
    let body = match read_public_site_json(&request, "site-consult-send", 20).await? {
        Ok(map) => map,
        Err(resp) => return Ok(resp),
    };

    let Some(session_id) = extract_cookie(&request, CONSULT_SESSION_COOKIE)
        .filter(|s| is_valid_uuid_v4(s))
        .map(str::to_owned)
    else {
        return Ok(site_json(
            StatusCode::FORBIDDEN,
            json!({ "error": "Start a consultation first" }),
            "no-store",
        ));
    };

    let Some(message) = valid_text(body.get("message"), 1, 2000) else {
        return Ok(site_json(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Invalid message" }),
            "no-store",
        ));
    };
    let visitor_name = match body.get("visitor_name") {
        None | Some(Value::Null) => "Pengunjung",
        other => match valid_text(other, 1, 120) {
            Some(v) => v,
            None => {
                return Ok(site_json(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "Invalid message" }),
                    "no-store",
                ));
            }
        },
    };

    let Some(creds) = WebSupabaseCredentials::from_config() else {
        return Ok(site_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "Service unavailable" }),
            "no-store",
        ));
    };

    let preview: String = if message.chars().count() > 200 {
        format!("{}...", message.chars().take(200).collect::<String>())
    } else {
        message.to_owned()
    };
    let now_iso = now_iso_utc();

    match find_consultation_by_session(&creds, &session_id).await {
        Ok(Some((consultation_id, unread))) => {
            let row = json!({
                "consultation_id": consultation_id,
                "session_id": session_id,
                "sender_type": "visitor",
                "sender_name": visitor_name,
                "content": message.chars().take(2000).collect::<String>(),
            });
            if !matches!(insert_consultation_messages(&creds, &[row]).await, Ok(true)) {
                return Ok(site_json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    json!({ "error": "Failed to save message" }),
                    "no-store",
                ));
            }
            let _ = update_consultation(
                &creds,
                &consultation_id,
                &json!({
                    "last_message": preview,
                    "last_message_at": now_iso,
                    "unread_count": unread.saturating_add(1),
                    "status": "scheduled",
                }),
            )
            .await;
        }
        Ok(None) | Err(_) => {
            let Ok(Some(new_id)) = insert_consultation(
                &creds,
                &json!({
                    "session_id": session_id,
                    "visitor_name": visitor_name,
                    "status": "scheduled",
                    "last_message": preview,
                    "last_message_at": now_iso,
                    "unread_count": 1,
                }),
            )
            .await
            else {
                return Ok(site_json(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({ "error": "Failed to create consultation" }),
                    "no-store",
                ));
            };

            let lead_name = if visitor_name != "Pengunjung" {
                visitor_name
            } else {
                "Visitor"
            };
            insert_lead_best_effort(
                &creds,
                &json!({
                    "name": lead_name,
                    "whatsapp": Value::Null,
                    "email": Value::Null,
                    "service_interest": Value::Null,
                    "stage": "new",
                    "source": "consultation",
                    "consultation_id": new_id,
                    "notes": "Auto-created from consultation (first message)"
                }),
            )
            .await;

            let row = json!({
                "consultation_id": new_id,
                "session_id": session_id,
                "sender_type": "visitor",
                "sender_name": visitor_name,
                "content": message.chars().take(2000).collect::<String>(),
            });
            if !matches!(insert_consultation_messages(&creds, &[row]).await, Ok(true)) {
                return Ok(site_json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    json!({ "error": "Failed to save message" }),
                    "no-store",
                ));
            }
        }
    }

    Ok(site_json(StatusCode::OK, json!({ "success": true }), "no-store"))
}

/// `POST /api/public/site/consult/replies`: fetches paginated admin replies for the session cookie.
pub async fn consult_replies(request: Request) -> laravel::Result<Response> {
    let body = match read_public_site_json(&request, "site-consult-replies", 60).await? {
        Ok(map) => map,
        Err(resp) => return Ok(resp),
    };

    let Some(session_id) = extract_cookie(&request, CONSULT_SESSION_COOKIE)
        .filter(|s| is_valid_uuid_v4(s))
        .map(str::to_owned)
    else {
        return Ok(site_json(
            StatusCode::FORBIDDEN,
            json!({ "error": "Unauthorized" }),
            "no-store",
        ));
    };

    let offset = match body.get("offset") {
        None | Some(Value::Null) => 0usize,
        Some(val) => match val.as_i64() {
            Some(n) if (0..=10_000).contains(&n) => usize::try_from(n).expect("bounds checked"),
            _ => {
                return Ok(site_json(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "Invalid offset" }),
                    "no-store",
                ));
            }
        },
    };

    let Some(creds) = WebSupabaseCredentials::from_config() else {
        return Ok(site_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "Service unavailable" }),
            "no-store",
        ));
    };

    let Ok(Some(messages)) = fetch_admin_replies(&creds, &session_id, offset).await else {
        return Ok(site_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "Replies temporarily unavailable" }),
            "no-store",
        ));
    };
    let next_offset = offset + messages.len();

    Ok(site_json(
        StatusCode::OK,
        json!({ "messages": messages, "offset": next_offset }),
        "no-store",
    ))
}
