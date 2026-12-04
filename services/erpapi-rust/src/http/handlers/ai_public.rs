use std::collections::HashMap;

use laravel::http::Request;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::ai::{
    AiConfigRow, AiUsageEntry, DEFAULT_CONSULT_FALLBACKS, DEFAULT_CONSULT_HANDOFF_PHRASES,
    DEFAULT_CONSULT_SYSTEM_PROMPT, ensure_ai_default_rows, pick_fallback_message, resolve_effective_execution_config,
};
use super::rbac_employees_input::body_of;
use crate::actions::ai_crypto::decrypt_api_key;
use crate::actions::ai_provider::{
    AiChatCompletionRequest, AiChatMessage, AiCompletionResult, call_ai_chat_completion,
};
use crate::actions::rate_limit::{check_rate_limit, client_ip};

const HANDOFF_REPLY: &str =
    "Baik, Anda bisa langsung melanjutkan konsultasi bersama admin Ekalliptus melalui WhatsApp di bawah ini.";

pub(crate) struct ConsultConfigSummary {
    pub enabled: bool,
    pub configured: bool,
    pub assistant_name: String,
    pub greeting_message: String,
    pub handoff_phrases: Value,
}

pub(crate) async fn fetch_consult_config_summary() -> laravel::Result<ConsultConfigSummary> {
    let rows = ensure_ai_default_rows().await?;
    let consult = rows.into_iter().find(|r| r.feature_key == "consult");
    let configured = consult
        .as_ref()
        .is_some_and(|c| c.is_enabled && decrypt_api_key(c.api_key_encrypted.as_deref(), None).is_some());

    let handoff_phrases = consult
        .as_ref()
        .filter(|c| c.handoff_phrases.is_array())
        .map_or_else(|| json!(DEFAULT_CONSULT_HANDOFF_PHRASES), |c| c.handoff_phrases.clone());

    Ok(ConsultConfigSummary {
        enabled: consult.as_ref().is_some_and(|c| c.is_enabled),
        configured,
        assistant_name: consult
            .as_ref()
            .map(|c| c.assistant_name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("eBot")
            .to_owned(),
        greeting_message: consult
            .as_ref()
            .map(|c| c.greeting_message.as_str())
            .unwrap_or("")
            .to_owned(),
        handoff_phrases,
    })
}

/// `GET /api/public/ai/consult-config`: public endpoint exposing eBot widget status, name, greeting, and handoff phrases.
pub async fn consult_config(request: Request) -> laravel::Result<Response> {
    let ip = client_ip(&request);
    if !check_rate_limit(&format!("pub-ai-cfg:{ip}"), 120, 60_000).await? {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Terlalu banyak permintaan. Coba lagi sebentar." })),
        )
            .into_response());
    }

    let summary = fetch_consult_config_summary().await?;

    let mut response = Json(json!({
        "enabled": summary.enabled,
        "configured": summary.configured,
        "assistant_name": summary.assistant_name,
        "greeting_message": summary.greeting_message,
        "handoff_phrases": summary.handoff_phrases,
    }))
    .into_response();
    response.headers_mut().insert(
        "cache-control",
        "public, max-age=15, s-maxage=30"
            .parse()
            .expect("valid cache-control header"),
    );
    Ok(response)
}

/// `POST /api/public/ai/consult`: public consultation endpoint with IP rate limiting, WhatsApp handoff, and fallbacks.
pub async fn consult(request: Request) -> laravel::Result<Response> {
    let ip = client_ip(&request);
    if !check_rate_limit(&format!("pub-ai-consult:{ip}"), 20, 60_000).await? {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Terlalu banyak pesan konsultasi. Coba lagi sebentar." })),
        )
            .into_response());
    }

    let Some(parsed) = parse_public_consult_request(&request) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Format pesan konsultasi tidak valid." })),
        )
            .into_response());
    };

    let payload = execute_public_consult(parsed.messages, parsed.locale).await?;
    Ok(Json(payload).into_response())
}

pub(crate) async fn execute_public_consult(messages: Vec<AiChatMessage>, locale: String) -> laravel::Result<Value> {
    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();
    let Some(eff) = resolve_effective_execution_config(&by_key, "consult") else {
        return Ok(json!({
            "enabled": false,
            "configured": false,
            "reply": DEFAULT_CONSULT_FALLBACKS[0],
            "handoff": false,
            "fallback_used": true,
        }));
    };

    let fallbacks = eff.config_row.fallback_messages_vec();
    let handoff_phrases = eff.config_row.handoff_phrases_vec();

    if !eff.is_enabled {
        return Ok(json!({
            "enabled": false,
            "configured": false,
            "reply": pick_fallback_message(&fallbacks),
            "handoff": false,
            "fallback_used": true,
        }));
    }

    let last_text = messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let triggered_handoff = handoff_phrases
        .iter()
        .map(|p| p.trim().to_ascii_lowercase())
        .any(|p| !p.is_empty() && last_text.contains(&p));

    if triggered_handoff {
        super::ai::record_ai_usage(AiUsageEntry {
            feature_key: "consult",
            provider: &eff.provider,
            model: &eff.model,
            status: "handoff",
            latency_ms: 0,
            prompt_tokens: None,
            completion_tokens: None,
            total_tokens: None,
            error_message: None,
            actor_id: None,
            source: "ekalliptus-web",
        })
        .await;

        return Ok(json!({
            "enabled": true,
            "configured": true,
            "reply": HANDOFF_REPLY,
            "handoff": true,
            "fallback_used": false,
        }));
    }

    let (Some(endpoint), Some(api_key)) = (eff.endpoint.as_deref(), eff.api_key.as_deref()) else {
        return Ok(json!({
            "enabled": true,
            "configured": false,
            "reply": pick_fallback_message(&fallbacks),
            "handoff": false,
            "fallback_used": true,
        }));
    };

    let mut system_parts = vec![if eff.config_row.system_prompt.is_empty() {
        DEFAULT_CONSULT_SYSTEM_PROMPT.to_owned()
    } else {
        eff.config_row.system_prompt.clone()
    }];
    if locale != "id" {
        system_parts.push(format!(
            "Bahasa antarmuka pengunjung saat ini: \"{}\". Jawab mengikuti bahasa yang dipakai pengguna dengan ramah dan jelas.",
            locale
        ));
    }
    if !eff.config_row.extra_instructions.trim().is_empty() {
        system_parts.push(eff.config_row.extra_instructions.trim().to_owned());
    }

    let mut full_messages = Vec::with_capacity(1 + messages.len());
    full_messages.push(AiChatMessage {
        role: "system".to_owned(),
        content: system_parts.join("\n\n"),
    });
    full_messages.extend(messages);

    let completion = call_ai_chat_completion(AiChatCompletionRequest {
        provider: &eff.provider,
        endpoint,
        api_key,
        model: &eff.model,
        messages: &full_messages,
        temperature: eff.config_row.temperature(),
        max_tokens: eff.config_row.max_tokens,
        timeout_ms: Some(25_000),
    })
    .await;

    match completion {
        AiCompletionResult::Err { error, latency_ms, .. } => {
            super::ai::record_ai_usage(AiUsageEntry {
                feature_key: "consult",
                provider: &eff.provider,
                model: &eff.model,
                status: "fallback",
                latency_ms,
                prompt_tokens: None,
                completion_tokens: None,
                total_tokens: None,
                error_message: Some(&error),
                actor_id: None,
                source: "ekalliptus-web",
            })
            .await;

            Ok(json!({
                "enabled": true,
                "configured": true,
                "reply": pick_fallback_message(&fallbacks),
                "handoff": false,
                "fallback_used": true,
            }))
        }
        AiCompletionResult::Ok {
            content,
            latency_ms,
            usage,
            ..
        } => {
            super::ai::record_ai_usage(AiUsageEntry {
                feature_key: "consult",
                provider: &eff.provider,
                model: &eff.model,
                status: "ok",
                latency_ms,
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                total_tokens: usage.total_tokens,
                error_message: None,
                actor_id: None,
                source: "ekalliptus-web",
            })
            .await;

            Ok(json!({
                "enabled": true,
                "configured": true,
                "reply": content.replace('\u{2014}', ", "),
                "handoff": false,
                "fallback_used": false,
            }))
        }
    }
}

struct PublicConsultInput {
    messages: Vec<AiChatMessage>,
    locale: String,
}

fn parse_public_consult_request(request: &Request) -> Option<PublicConsultInput> {
    let body = body_of(request);
    let obj = body.as_object()?;
    let raw_messages = obj.get("messages")?.as_array()?;
    if raw_messages.is_empty() || raw_messages.len() > 10 {
        return None;
    }

    let mut messages = Vec::with_capacity(raw_messages.len());
    for item in raw_messages {
        let msg_obj = item.as_object()?;
        let role = msg_obj.get("role").and_then(Value::as_str)?;
        if !matches!(role, "user" | "assistant") {
            return None;
        }
        let content = msg_obj.get("content").and_then(Value::as_str)?.trim();
        let count = content.chars().count();
        if count == 0 || count > 1000 {
            return None;
        }
        messages.push(AiChatMessage {
            role: role.to_owned(),
            content: content.to_owned(),
        });
    }

    let locale = match obj.get("locale") {
        None => "id".to_owned(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.chars().count() > 10 {
                return None;
            }
            if trimmed.is_empty() {
                "id".to_owned()
            } else {
                trimmed.to_owned()
            }
        }
        Some(_) => return None,
    };

    Some(PublicConsultInput { messages, locale })
}
