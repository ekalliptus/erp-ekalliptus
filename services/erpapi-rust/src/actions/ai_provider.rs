use std::collections::HashSet;

use laravel::http::client::{self, Error as ClientError, reqwest::redirect::Policy};
use laravel::time::ToSpan;
use serde::Serialize;
use serde_json::{Value, json};

use crate::actions::web_fetch::{
    ParsedUrl, WebpageContext, is_blocked_internal_hostname, is_ip_literal, is_safe_https_url, slugify_portfolio_title,
};

pub const AI_FEATURE_KEYS: [&str; 2] = ["consult", "portfolio_autofill"];
pub const AI_PROVIDERS: [&str; 6] = ["zai", "gemini", "openai", "openrouter", "groq", "custom"];

pub const PORTFOLIO_CATEGORIES: [&str; 9] = [
    "website",
    "mobile_app",
    "web_mobile",
    "desktop",
    "desktop_mobile",
    "erp_system",
    "ui_ux",
    "automation",
    "other",
];
pub const PORTFOLIO_OFFER_TYPES: [&str; 3] = ["ready_to_buy", "custom_similar", "hybrid"];
pub const PORTFOLIO_AVAILABILITY_STATUSES: [&str; 3] = ["available", "custom_only", "sold"];
pub const PORTFOLIO_PRICE_TYPES: [&str; 3] = ["fixed", "starting_from", "negotiable"];

pub fn ai_provider_presets_json() -> Value {
    json!({
        "zai": {
            "label": "Z.ai (GLM)",
            "endpoint": "https://api.z.ai/api/paas/v4/chat/completions",
            "defaultModel": "glm-4.5-air",
            "suggestedModels": ["glm-4.5-air", "glm-4.5", "glm-4-plus"]
        },
        "gemini": {
            "label": "Google Gemini",
            "endpoint": "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            "defaultModel": "gemini-2.5-flash",
            "suggestedModels": ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"]
        },
        "openai": {
            "label": "OpenAI",
            "endpoint": "https://api.openai.com/v1/chat/completions",
            "defaultModel": "gpt-4o-mini",
            "suggestedModels": ["gpt-4o-mini", "gpt-4.1-mini", "gpt-4.1"]
        },
        "openrouter": {
            "label": "OpenRouter",
            "endpoint": "https://openrouter.ai/api/v1/chat/completions",
            "defaultModel": "openai/gpt-4o-mini",
            "suggestedModels": [
                "openai/gpt-4o-mini",
                "google/gemini-2.5-flash",
                "anthropic/claude-3.5-haiku"
            ]
        },
        "groq": {
            "label": "Groq",
            "endpoint": "https://api.groq.com/openai/v1/chat/completions",
            "defaultModel": "llama-3.3-70b-versatile",
            "suggestedModels": ["llama-3.3-70b-versatile", "llama-3.1-8b-instant"]
        },
        "custom": {
            "label": "Custom (OpenAI-Compatible)",
            "endpoint": "",
            "defaultModel": "",
            "suggestedModels": []
        }
    })
}

pub fn preset_endpoint(provider: &str) -> Option<&'static str> {
    match provider {
        "zai" => Some("https://api.z.ai/api/paas/v4/chat/completions"),
        "gemini" => Some("https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"),
        "openai" => Some("https://api.openai.com/v1/chat/completions"),
        "openrouter" => Some("https://openrouter.ai/api/v1/chat/completions"),
        "groq" => Some("https://api.groq.com/openai/v1/chat/completions"),
        _ => None,
    }
}

pub fn preset_default_model(provider: &str) -> &'static str {
    match provider {
        "zai" => "glm-4.5-air",
        "gemini" => "gemini-2.5-flash",
        "openai" => "gpt-4o-mini",
        "openrouter" => "openai/gpt-4o-mini",
        "groq" => "llama-3.3-70b-versatile",
        _ => "",
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AiChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AiUsageMetrics {
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub total_tokens: Option<i64>,
}

pub enum AiCompletionResult {
    Ok {
        content: String,
        latency_ms: i64,
        usage: AiUsageMetrics,
        finish_reason: Option<String>,
    },
    Err {
        error: String,
        status_code: u16,
        latency_ms: i64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PortfolioAutofillDraft {
    pub title: String,
    pub slug: String,
    pub tagline: String,
    pub summary: String,
    pub category: String,
    pub offer_type: String,
    pub availability_status: String,
    pub price_type: String,
    pub price_amount: Option<String>,
    pub delivery_estimate: String,
    pub client_name: String,
    pub demo_url: Option<String>,
    pub tech_stack: Vec<String>,
    pub highlights: Vec<String>,
    pub whatsapp_prefill: String,
}

pub struct PortfolioAutofillPromptInput<'a> {
    pub brief: &'a str,
    pub title: &'a str,
    pub category: Option<&'a str>,
    pub demo_url: Option<&'a str>,
    pub tech_stack_hint: Option<&'a str>,
    pub language: &'a str,
    pub webpage: Option<&'a WebpageContext>,
}

/// Validates AI provider endpoint URL against non-HTTPS, credentials, non-443 ports, internal hostnames, and IP literals.
pub fn is_safe_ai_endpoint_url(raw: Option<&str>) -> bool {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(parsed) = ParsedUrl::parse(raw) else {
        return false;
    };
    if parsed.scheme != "https" || parsed.has_userinfo || !parsed.is_default_port() {
        return false;
    }
    let host = parsed.bare_host();
    if host.is_empty() || !host.contains('.') {
        return false;
    }
    if is_blocked_internal_hostname(host) || is_ip_literal(host) {
        return false;
    }
    true
}

/// Resolves preset endpoint URL or normalizes a `custom` OpenAI-compatible URL by appending `/chat/completions`.
pub fn resolve_endpoint_url(provider: &str, custom_endpoint: Option<&str>) -> Option<String> {
    if provider == "custom" {
        let trimmed = custom_endpoint?.trim();
        if !is_safe_ai_endpoint_url(Some(trimmed)) {
            return None;
        }
        let parsed = ParsedUrl::parse(trimmed)?;
        let clean_path = parsed.path.trim_end_matches('/');
        let lower_path = clean_path.to_ascii_lowercase();
        let has_suffix = lower_path.ends_with("/chat/completions")
            || lower_path.ends_with("/completions")
            || lower_path.ends_with("/responses");
        let final_path = if has_suffix {
            clean_path.to_owned()
        } else {
            format!("{clean_path}/chat/completions")
        };
        let query = parsed
            .query
            .as_deref()
            .filter(|q| !q.is_empty())
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        return Some(format!("{}{final_path}{query}", parsed.origin()));
    }

    preset_endpoint(provider).map(str::to_owned)
}

/// Inherits provider prefix from `consult_model` when `portfolio_autofill` shares the `consult` key across providers.
pub fn resolve_shared_model_id(
    share_from_consult: bool,
    target_provider: &str,
    effective_provider: &str,
    raw_target_model: &str,
    consult_model: &str,
) -> String {
    let target_model = raw_target_model.trim();
    let consult_model = consult_model.trim();

    if share_from_consult && !consult_model.is_empty() {
        if target_model.is_empty() {
            return consult_model.to_owned();
        }
        if let Some(slash_idx) = consult_model.find('/')
            && slash_idx > 0
            && !target_model.contains('/')
        {
            if consult_model.ends_with(&format!("/{target_model}")) || target_provider != effective_provider {
                return consult_model.to_owned();
            }
            let prefix = &consult_model[..slash_idx];
            return format!("{prefix}/{target_model}");
        }
        if target_provider != effective_provider && target_model == "glm-4.5-air" {
            return consult_model.to_owned();
        }
    }

    if !target_model.is_empty() {
        return target_model.to_owned();
    }
    if !consult_model.is_empty() {
        return consult_model.to_owned();
    }
    let preset_model = preset_default_model(effective_provider);
    if !preset_model.is_empty() {
        preset_model.to_owned()
    } else {
        "glm-4.5-air".to_owned()
    }
}

pub struct AiChatCompletionRequest<'a> {
    pub provider: &'a str,
    pub endpoint: &'a str,
    pub api_key: &'a str,
    pub model: &'a str,
    pub messages: &'a [AiChatMessage],
    pub temperature: f64,
    pub max_tokens: i32,
    pub timeout_ms: Option<i64>,
}

/// Calls an OpenAI-compatible chat completions endpoint without redirects.
pub async fn call_ai_chat_completion(params: AiChatCompletionRequest<'_>) -> AiCompletionResult {
    if !is_safe_ai_endpoint_url(Some(params.endpoint)) {
        return AiCompletionResult::Err {
            error: "Endpoint AI tidak diizinkan (harus domain HTTPS publik).".to_owned(),
            status_code: 400,
            latency_ms: 0,
        };
    }
    let api_key = params.api_key.trim();
    if api_key.is_empty() {
        return AiCompletionResult::Err {
            error: "API key AI belum dikonfigurasi.".to_owned(),
            status_code: 422,
            latency_ms: 0,
        };
    }

    let timeout_ms = params.timeout_ms.unwrap_or(45_000).max(1_000);
    let started_ms = laravel::now().timestamp().as_millisecond();

    let mut req = client::post(params.endpoint)
        .timeout(timeout_ms.milliseconds())
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {api_key}"))
        .configure_transport(|transport| transport.redirect(Policy::none()));

    if params.provider == "zai" {
        req = req.header("accept-language", "id-ID,en-US,en");
    } else if params.provider == "openrouter" || params.endpoint.to_ascii_lowercase().contains("openrouter.ai") {
        req = req
            .header("http-referer", "https://ekalliptus.com")
            .header("x-title", "Ekalliptus Digital");
    }

    let response = req
        .json(json!({
            "model": params.model,
            "messages": params.messages,
            "temperature": params.temperature,
            "max_tokens": params.max_tokens,
            "stream": false,
        }))
        .await;

    let latency_ms = (laravel::now().timestamp().as_millisecond() - started_ms).max(0);
    match response {
        Ok(resp) if !resp.successful() => {
            let status = resp.status().as_u16();
            let err_text = resp.text();
            let snippet: String = err_text.chars().take(180).collect();
            let error = if snippet.is_empty() {
                format!("Provider mengembalikan HTTP {status}")
            } else {
                format!("Provider mengembalikan HTTP {status}: {snippet}")
            };
            AiCompletionResult::Err {
                error,
                status_code: status,
                latency_ms,
            }
        }
        Ok(resp) => {
            let payload: Value = resp.json().unwrap_or(Value::Null);
            let (content, finish_reason, has_reasoning) = inspect_completion_payload(&payload);
            if content.is_empty() {
                let token_limit_hit = finish_reason.as_deref() == Some("length") || has_reasoning;
                let error = if token_limit_hit {
                    "Respons model AI kosong karena batas Max Tokens terlalu kecil untuk proses reasoning. Naikkan Max Tokens di AI Management (disarankan >= 512 untuk Konsultasi, >= 1200 untuk Auto-Fill)."
                } else {
                    "Respons model AI kosong atau format tidak dikenali."
                };
                return AiCompletionResult::Err {
                    error: error.to_owned(),
                    status_code: 502,
                    latency_ms,
                };
            }
            AiCompletionResult::Ok {
                content,
                latency_ms,
                usage: extract_usage(&payload),
                finish_reason,
            }
        }
        Err(err) => {
            let message = match &err {
                ClientError::Connection(conn) if conn.is_timeout() => {
                    format!(
                        "Koneksi ke provider AI timeout setelah {} detik.",
                        (timeout_ms + 500) / 1000
                    )
                }
                _ => err.to_string(),
            };
            AiCompletionResult::Err {
                error: message,
                status_code: 502,
                latency_ms,
            }
        }
    }
}

fn inspect_completion_payload(payload: &Value) -> (String, Option<String>, bool) {
    let first_choice = payload
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first());
    let finish_reason = first_choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
        .map(str::to_owned);

    let msg = first_choice.and_then(|c| c.get("message"));
    let has_reasoning = msg
        .and_then(|m| m.get("reasoning_content").or_else(|| m.get("reasoning")))
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());

    if let Some(raw_content) = msg.and_then(|m| m.get("content")) {
        if let Some(s) = raw_content.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return (trimmed.to_owned(), finish_reason, has_reasoning);
            }
        } else if let Some(parts) = raw_content.as_array() {
            let joined: String = parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect();
            let trimmed = joined.trim();
            if !trimmed.is_empty() {
                return (trimmed.to_owned(), finish_reason, has_reasoning);
            }
        }
    }

    if let Some(text) = first_choice
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return (text.to_owned(), finish_reason, has_reasoning);
    }

    if let Some(text) = payload
        .get("output_text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return (text.to_owned(), finish_reason, has_reasoning);
    }

    (String::new(), finish_reason, has_reasoning)
}

fn extract_usage(payload: &Value) -> AiUsageMetrics {
    let Some(usage) = payload.get("usage").and_then(Value::as_object) else {
        return AiUsageMetrics::default();
    };
    let to_int = |val: Option<&Value>| -> Option<i64> {
        let v = val?;
        if let Some(n) = v.as_i64() {
            Some(n.max(0))
        } else if let Some(f) = v.as_f64()
            && f.is_finite()
        {
            Some(f.round().max(0.0) as i64)
        } else {
            None
        }
    };
    AiUsageMetrics {
        prompt_tokens: to_int(usage.get("prompt_tokens")),
        completion_tokens: to_int(usage.get("completion_tokens")),
        total_tokens: to_int(usage.get("total_tokens")),
    }
}

pub fn build_portfolio_autofill_messages(
    input: &PortfolioAutofillPromptInput<'_>,
    system_prompt: &str,
    extra_instructions: Option<&str>,
) -> Vec<AiChatMessage> {
    let mut sys_parts = vec![
        if system_prompt.trim().is_empty() {
            "Kamu adalah penulis katalog produk digital Ekalliptus Digital. Susun isian form portofolio yang jelas, jujur, dan spesifik.".to_owned()
        } else {
            system_prompt.trim().to_owned()
        },
        "Aturan ketat output:".to_owned(),
        "1. Balas HANYA dengan 1 objek JSON valid tanpa markdown fence tambahan jika memungkinkan.".to_owned(),
        "2. Dilarang memakai karakter em dash (\u{2014}). Gunakan koma, titik, atau tanda hubung biasa (-).".to_owned(),
        "3. Hindari klaim palsu atau buzzword kosong seperti revolusioner, next-generation, seamless.".to_owned(),
        "4. Key JSON wajib:".to_owned(),
        r#"{"title": string, "slug": string (kebab-case), "tagline": string (max 140 char), "summary": string (2-4 kalimat jelas), "category": "website"|"mobile_app"|"web_mobile"|"desktop"|"desktop_mobile"|"erp_system"|"ui_ux"|"automation"|"other", "offer_type": "ready_to_buy"|"custom_similar"|"hybrid", "availability_status": "available"|"custom_only"|"sold", "price_type": "negotiable"|"fixed"|"starting_from", "price_amount": string_digits_or_null, "delivery_estimate": string (contoh "3-5 hari kerja"), "client_name": string (industri/sektor, contoh "Retail & Gudang"), "demo_url": string_https_or_null, "tech_stack": string[] (max 8 item), "highlights": string[] (4-7 fitur nyata/deliverables), "whatsapp_prefill": string (1 kalimat pembuka WA sopan, max 180 char)}"#.to_owned(),
        "5. Secara default untuk portofolio profesional, JANGAN tampilkan harga (\"price_type\": \"negotiable\", \"price_amount\": null). Dilarang mengambil harga langganan/in-app pengguna akhir dari website demo sebagai harga jual project. Isi nominal harga hanya jika catatan admin secara eksplisit menuliskan harga jual/pembuatan project. Jika disediakan konten aktual website, gunakan fakta aktual dari website tersebut. Langsung tulis JSON singkat dan padat tanpa narasi tambahan.".to_owned(),
    ];
    if let Some(extra) = extra_instructions.map(str::trim).filter(|s| !s.is_empty()) {
        sys_parts.push(format!("Instruksi tambahan admin: {extra}"));
    }

    let lang_label = if input.language == "en" {
        "English"
    } else {
        "Bahasa Indonesia"
    };
    let mut user_lines = vec![format!("Bahasa hasil: {lang_label}")];
    if !input.title.is_empty() {
        user_lines.push(format!("Judul sementara: {}", input.title));
    }
    if let Some(cat) = input.category.filter(|s| !s.is_empty()) {
        user_lines.push(format!("Kategori dipilih: {cat}"));
    }
    if let Some(url) = input.demo_url.filter(|s| !s.is_empty()) {
        user_lines.push(format!("URL Demo: {url}"));
    }
    if let Some(hint) = input.tech_stack_hint.filter(|s| !s.is_empty()) {
        user_lines.push(format!("Petunjuk tech stack: {hint}"));
    }
    if !input.brief.is_empty() {
        user_lines.push(format!("Catatan / deskripsi project:\n{}", input.brief));
    }

    if let Some(wp) = input.webpage {
        let mut wp_lines = vec![format!("Konten aktual yang dibaca langsung dari website {}:", wp.url)];
        if !wp.title.is_empty() {
            wp_lines.push(format!("- Title: {}", wp.title));
        }
        if !wp.description.is_empty() {
            wp_lines.push(format!("- Description: {}", wp.description));
        }
        if !wp.keywords.is_empty() {
            wp_lines.push(format!("- Keywords: {}", wp.keywords));
        }
        if !wp.headings.is_empty() {
            wp_lines.push(format!("- Headings: {}", wp.headings.join(" | ")));
        }
        if !wp.detected_tech_clues.is_empty() {
            wp_lines.push(format!("- Deteksi Teknologi: {}", wp.detected_tech_clues.join(", ")));
        }
        if !wp.visible_text.is_empty() {
            let truncated: String = wp.visible_text.chars().take(2200).collect();
            wp_lines.push(format!("- Isi Halaman:\n{truncated}"));
        }
        wp_lines.push(
            "Gunakan fakta aktual dari website di atas (jangan mengarang fitur atau kategori yang bertentangan dengan isi website tersebut)."
                .to_owned(),
        );
        user_lines.push(wp_lines.join("\n"));
    }

    vec![
        AiChatMessage {
            role: "system".to_owned(),
            content: sys_parts.join("\n"),
        },
        AiChatMessage {
            role: "user".to_owned(),
            content: user_lines.join("\n"),
        },
    ]
}

fn clean_no_em_dash(raw: &str) -> String {
    let replaced = raw.replace('\u{2014}', ", ");
    let mut out = String::with_capacity(replaced.len());
    for ch in replaced.chars() {
        if ch == ',' {
            while out.chars().last().is_some_and(char::is_whitespace) {
                out.pop();
            }
        }
        out.push(ch);
    }
    out.trim().to_owned()
}

/// Removes `<think>` blocks from reasoning models cleanly.
fn strip_think_blocks(raw: &str) -> String {
    let mut current = raw.to_owned();
    loop {
        let lower = current.to_ascii_lowercase();
        let Some(start) = lower.find("<think>") else {
            return current;
        };
        if let Some(rel_end) = lower[start + 7..].find("</think>") {
            let end = start + 7 + rel_end + 8;
            current = format!("{}{}", &current[..start], &current[end..]);
        } else {
            current.truncate(start);
            return current;
        }
    }
}

fn strip_markdown_fence(raw: &str) -> &str {
    let mut s = raw.trim();
    if let Some(after_ticks) = s.strip_prefix("```") {
        let lower_after = after_ticks.to_ascii_lowercase();
        if lower_after.starts_with("json") {
            s = after_ticks[4..].trim_start();
        } else {
            s = after_ticks.trim_start();
        }
    }
    if let Some(before_ticks) = s.strip_suffix("```") {
        s = before_ticks.trim_end();
    }
    s.trim()
}

fn extract_balanced_json_objects(text: &str) -> Vec<&str> {
    let mut candidates = Vec::new();
    let mut depth = 0usize;
    let mut start: Option<usize> = None;
    let mut in_string = false;
    let mut escaped = false;

    for (idx, ch) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    start = Some(idx);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0
                    && let Some(s) = start.take()
                {
                    candidates.push(&text[s..=idx]);
                }
            }
            _ => {}
        }
    }
    candidates
}

fn strip_trailing_commas(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            let mut lookahead = i + 1;
            while lookahead < chars.len() && chars[lookahead].is_whitespace() {
                lookahead += 1;
            }
            if lookahead < chars.len() && matches!(chars[lookahead], '}' | ']') {
                i += 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn try_parse_json_object(raw: &str) -> Option<serde_json::Map<String, Value>> {
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) {
        return Some(map);
    }
    let cleaned = strip_trailing_commas(raw);
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&cleaned) {
        return Some(map);
    }
    None
}

fn pick_enum<'a>(val: Option<&Value>, allowed: &[&'a str], fallback: &'a str) -> &'a str {
    if let Some(raw) = val.and_then(Value::as_str) {
        let normalized = raw.trim().to_ascii_lowercase();
        if let Some(&matched) = allowed.iter().find(|&&item| item == normalized) {
            return matched;
        }
    }
    fallback
}

/// Parses and sanitizes the AI model response into a `PortfolioAutofillDraft`.
pub fn parse_portfolio_autofill_json(
    raw_content: &str,
    fallback_demo_url: Option<&str>,
) -> Result<PortfolioAutofillDraft, String> {
    let without_think = strip_think_blocks(raw_content);
    let without_fence = strip_markdown_fence(&without_think);
    let candidates = extract_balanced_json_objects(without_fence);

    let parsed = candidates
        .into_iter()
        .rev()
        .find_map(try_parse_json_object)
        .ok_or_else(|| "Model AI tidak mengembalikan JSON portofolio yang valid.".to_owned())?;

    let raw_title = parsed
        .get("title")
        .and_then(Value::as_str)
        .map(clean_no_em_dash)
        .unwrap_or_default();
    let title: String = {
        let trimmed: String = raw_title.chars().take(140).collect();
        if trimmed.is_empty() {
            "Project Digital Ekalliptus".to_owned()
        } else {
            trimmed
        }
    };

    let raw_slug = parsed
        .get("slug")
        .and_then(Value::as_str)
        .map(clean_no_em_dash)
        .unwrap_or_default();
    let slug = {
        let s = slugify_portfolio_title(if raw_slug.is_empty() { &title } else { &raw_slug });
        if s.is_empty() {
            "project-ekalliptus".to_owned()
        } else {
            s
        }
    };

    let price_type = pick_enum(parsed.get("price_type"), &PORTFOLIO_PRICE_TYPES, "negotiable");
    let price_amount = if price_type != "negotiable" {
        match parsed.get("price_amount") {
            Some(Value::Null) | None => None,
            Some(Value::String(s)) => digits_if_positive(s),
            Some(Value::Number(n)) => digits_if_positive(&n.to_string()),
            Some(other) => digits_if_positive(&other.to_string()),
        }
    } else {
        None
    };

    let clean_list = |val: Option<&Value>, max_len: usize, max_items: usize| -> Vec<String> {
        let Some(arr) = val.and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for item in arr {
            let Some(s) = item.as_str() else {
                continue;
            };
            let cleaned: String = clean_no_em_dash(s).chars().take(max_len).collect();
            if cleaned.is_empty() || !seen.insert(cleaned.to_ascii_lowercase()) {
                continue;
            }
            out.push(cleaned);
            if out.len() >= max_items {
                break;
            }
        }
        out
    };

    let raw_demo_url = parsed
        .get("demo_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let demo_url = if is_safe_https_url(raw_demo_url) {
        Some(raw_demo_url.to_owned())
    } else {
        fallback_demo_url
            .map(str::trim)
            .filter(|u| is_safe_https_url(u))
            .map(str::to_owned)
    };

    let take_clean_str = |key: &str, max_len: usize| -> String {
        parsed
            .get(key)
            .and_then(Value::as_str)
            .map(clean_no_em_dash)
            .map(|s| s.chars().take(max_len).collect())
            .unwrap_or_default()
    };

    Ok(PortfolioAutofillDraft {
        title,
        slug,
        tagline: take_clean_str("tagline", 220),
        summary: take_clean_str("summary", 5000),
        category: pick_enum(parsed.get("category"), &PORTFOLIO_CATEGORIES, "website").to_owned(),
        offer_type: pick_enum(parsed.get("offer_type"), &PORTFOLIO_OFFER_TYPES, "hybrid").to_owned(),
        availability_status: pick_enum(
            parsed.get("availability_status"),
            &PORTFOLIO_AVAILABILITY_STATUSES,
            "available",
        )
        .to_owned(),
        price_type: price_type.to_owned(),
        price_amount,
        delivery_estimate: take_clean_str("delivery_estimate", 80),
        client_name: take_clean_str("client_name", 120),
        demo_url,
        tech_stack: clean_list(parsed.get("tech_stack"), 40, 12),
        highlights: clean_list(parsed.get("highlights"), 200, 10),
        whatsapp_prefill: take_clean_str("whatsapp_prefill", 300),
    })
}

fn digits_if_positive(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.bytes().all(|b| b == b'0') {
        None
    } else {
        Some(digits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_normalizes_ai_endpoints() {
        assert!(is_safe_ai_endpoint_url(Some(
            "https://api.openai.com/v1/chat/completions"
        )));
        assert!(!is_safe_ai_endpoint_url(Some(
            "http://api.openai.com/v1/chat/completions"
        )));
        assert!(!is_safe_ai_endpoint_url(Some("https://localhost/v1/chat")));
        assert!(!is_safe_ai_endpoint_url(Some("https://127.0.0.1/v1/chat")));
        assert!(!is_safe_ai_endpoint_url(Some(
            "https://169.254.169.254/latest/meta-data"
        )));
        assert!(!is_safe_ai_endpoint_url(Some("https://10.0.0.5/v1/chat")));
        assert!(!is_safe_ai_endpoint_url(Some("https://user:pass@api.openai.com/v1")));
        assert!(!is_safe_ai_endpoint_url(Some("https://api.openai.com:8443/v1")));

        assert_eq!(
            resolve_endpoint_url("custom", Some("https://router.ekalliptus.com/v1")).as_deref(),
            Some("https://router.ekalliptus.com/v1/chat/completions")
        );
        assert_eq!(
            resolve_endpoint_url("custom", Some("https://router.ekalliptus.com/v1/")).as_deref(),
            Some("https://router.ekalliptus.com/v1/chat/completions")
        );
        assert_eq!(
            resolve_endpoint_url("custom", Some("https://router.ekalliptus.com/v1/chat/completions")).as_deref(),
            Some("https://router.ekalliptus.com/v1/chat/completions")
        );
        assert_eq!(
            resolve_endpoint_url("custom", Some("http://router.ekalliptus.com/v1")),
            None
        );
    }

    #[test]
    fn resolves_shared_model_ids_with_router_prefixes() {
        assert_eq!(
            resolve_shared_model_id(true, "zai", "custom", "glm-5.3-flash", "glm/glm-5.3-flash"),
            "glm/glm-5.3-flash"
        );
        assert_eq!(
            resolve_shared_model_id(true, "custom", "custom", "", "glm/glm-5.3-flash"),
            "glm/glm-5.3-flash"
        );
        assert_eq!(
            resolve_shared_model_id(true, "custom", "custom", "deepseek/deepseek-v3", "glm/glm-5.3-flash"),
            "deepseek/deepseek-v3"
        );
        assert_eq!(
            resolve_shared_model_id(true, "zai", "custom", "glm-4.5-air", "glm/glm-5.3-flash"),
            "glm/glm-5.3-flash"
        );
    }

    #[test]
    fn parses_think_fenced_and_trailing_comma_autofill_json() {
        let raw = r#"<think>Cek format {contoh} sebelum menjawab.</think>
```json
{
  "title": "POS & App Retail — Versi Lengkap",
  "slug": "POS & App Retail!",
  "category": "web_mobile",
  "price_type": "starting_from",
  "price_amount": "Rp 4.500.000",
  "tech_stack": ["React", "Postgres", "React",],
  "highlights": ["Kasir — cepat", "Rapi",],
}
```"#;

        let draft = parse_portfolio_autofill_json(raw, Some("https://saver.ekalliptus.com/")).expect("valid");
        assert_eq!(draft.title, "POS & App Retail,  Versi Lengkap");
        assert_eq!(draft.slug, "pos-app-retail");
        assert_eq!(draft.category, "web_mobile");
        assert_eq!(draft.price_amount.as_deref(), Some("4500000"));
        assert_eq!(draft.tech_stack, vec!["React", "Postgres"]);
        assert!(!draft.highlights[0].contains('\u{2014}'));
        assert_eq!(draft.demo_url.as_deref(), Some("https://saver.ekalliptus.com/"));

        assert!(parse_portfolio_autofill_json("bukan json", None).is_err());
        assert!(parse_portfolio_autofill_json(r#"{"title":"terpotong""#, None).is_err());
    }
}
