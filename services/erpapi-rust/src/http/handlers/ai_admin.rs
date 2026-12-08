use std::collections::HashMap;

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Map, Value, json};

use super::ai::{
    AiConfigRow, AiUsageEntry, DEFAULT_CONSULT_SYSTEM_PROMPT, ensure_ai_default_rows,
    resolve_effective_execution_config, serialize_safe_config,
};
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::ai_crypto::{encrypt_api_key, mask_api_key};
use crate::actions::ai_provider::{
    AI_FEATURE_KEYS, AI_PROVIDERS, AiChatCompletionRequest, AiChatMessage, AiCompletionResult, PORTFOLIO_CATEGORIES,
    PortfolioAutofillPromptInput, ai_provider_presets_json, build_portfolio_autofill_messages, call_ai_chat_completion,
    is_safe_ai_endpoint_url, parse_portfolio_autofill_json,
};
use crate::actions::blog_ai::{
    BlogAutofillPromptInput, BlogCoverDirectionPromptInput, build_blog_autofill_messages,
    build_blog_cover_direction_messages, parse_blog_autofill_json, parse_blog_cover_direction_json,
};
use crate::actions::rate_limit::check_rate_limit;
use crate::actions::web_fetch::{extract_public_url_from_text, fetch_public_webpage_context, is_safe_https_url};
use crate::http::guards::AuthenticatedEmployee;

/// `GET /api/ai/config`: returns provider presets and masked consult / portfolio autofill settings.
pub async fn config_index() -> laravel::Result<Json<Value>> {
    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();

    Ok(Json(json!({
        "presets": ai_provider_presets_json(),
        "configs": {
            "consult": by_key.get("consult").map(serialize_safe_config),
            "portfolio_autofill": by_key.get("portfolio_autofill").map(serialize_safe_config),
            "blog_autofill": by_key.get("blog_autofill").map(serialize_safe_config),
            "blog_cover": by_key.get("blog_cover").map(serialize_safe_config),
        }
    })))
}

/// `PUT /api/ai/config`: validates, encrypts keys, saves config, and writes an `audit_logs` entry.
pub async fn config_update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match UpdateConfigInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let rows = ensure_ai_default_rows().await?;
    let Some(existing) = rows.iter().find(|r| r.feature_key == input.feature_key).cloned() else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Konfigurasi fitur AI tidak ditemukan." })),
        )
            .into_response());
    };

    let endpoint_trimmed = input
        .custom_endpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(ep) = endpoint_trimmed
        && !is_safe_ai_endpoint_url(Some(ep))
    {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Endpoint AI harus berupa domain HTTPS publik yang valid." })),
        )
            .into_response());
    }

    let consult_row = rows.iter().find(|r| r.feature_key == "consult");
    let use_shared_key = input.feature_key != "consult" && input.use_shared_key;
    let effective_provider = match consult_row {
        Some(consult) if use_shared_key => consult.provider.as_str(),
        _ => input.provider.as_str(),
    };
    let effective_custom_endpoint = match consult_row {
        Some(consult) if use_shared_key => consult.custom_endpoint.as_deref(),
        _ if input.provider == "custom" => endpoint_trimmed,
        _ => None,
    };
    let stored_custom_endpoint = if effective_provider == "custom" {
        effective_custom_endpoint.map(str::to_owned)
    } else {
        None
    };

    let mut next_encrypted = existing.api_key_encrypted.clone();
    let mut next_masked = existing.api_key_masked.clone();
    let mut api_key_changed = false;

    if input.clear_api_key {
        next_encrypted = None;
        next_masked = None;
        api_key_changed = true;
    } else if let Some(raw_key) = input.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        next_encrypted = Some(encrypt_api_key(raw_key, None)?);
        next_masked = Some(mask_api_key(Some(raw_key)));
        api_key_changed = true;
    } else if effective_provider != existing.provider || stored_custom_endpoint != existing.custom_endpoint {
        next_encrypted = None;
        next_masked = None;
        api_key_changed = true;
    }

    let model = input.model.trim().to_owned();
    let system_prompt = input.system_prompt.replace('\u{2014}', ", ").trim().to_owned();
    let assistant_name = input
        .assistant_name
        .as_deref()
        .unwrap_or(&existing.assistant_name)
        .trim()
        .to_owned();
    let greeting_message = input
        .greeting_message
        .as_deref()
        .unwrap_or(&existing.greeting_message)
        .replace('\u{2014}', ", ")
        .trim()
        .to_owned();
    let handoff_phrases = input
        .handoff_phrases
        .map(|v| json!(v))
        .unwrap_or_else(|| existing.handoff_phrases.clone());
    let fallback_messages = input
        .fallback_messages
        .map(|v| json!(v))
        .unwrap_or_else(|| existing.fallback_messages.clone());
    let extra_instructions = input
        .extra_instructions
        .as_deref()
        .unwrap_or(&existing.extra_instructions)
        .replace('\u{2014}', ", ")
        .trim()
        .to_owned();

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();

    let updated = db::query!(
        "UPDATE ai_feature_configs
         SET is_enabled = {input.is_enabled},
             provider = {effective_provider},
             custom_endpoint = {stored_custom_endpoint},
             model = {model},
             api_key_encrypted = {next_encrypted},
             api_key_masked = {next_masked},
             use_shared_key = {use_shared_key},
             system_prompt = {system_prompt},
             temperature = {input.temperature}::real,
             max_tokens = {input.max_tokens},
             assistant_name = {assistant_name},
             greeting_message = {greeting_message},
             handoff_phrases = {handoff_phrases},
             fallback_messages = {fallback_messages},
             extra_instructions = {extra_instructions},
             updated_by = {actor_id},
             updated_at = {now}
         WHERE feature_key = {input.feature_key}
         RETURNING feature_key, is_enabled, provider, custom_endpoint, model, api_key_encrypted,
                   api_key_masked, use_shared_key, system_prompt, temperature::text AS temperature_text, max_tokens,
                   assistant_name, greeting_message, handoff_phrases, fallback_messages, extra_instructions, updated_at"
    )
    .update_returning_as::<AiConfigRow>()
    .await?
    .expect("updated ai_feature_configs row must be returned");

    let mut before_data = serialize_safe_config(&existing);
    if let Some(obj) = before_data.as_object_mut() {
        obj.insert("api_key_changed".to_owned(), json!(false));
    }
    let after_config = serialize_safe_config(&updated);
    let mut after_data = after_config.clone();
    if let Some(obj) = after_data.as_object_mut() {
        obj.insert("api_key_changed".to_owned(), json!(api_key_changed));
    }

    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
         VALUES ({actor_id}, {platform}, 'ai', 'update', {input.feature_key}, {before_data}, {after_data})"
    )
    .insert()
    .await?;

    Ok(Json(json!({ "config": after_config })).into_response())
}

/// `POST /api/ai/test`: sends a test prompt against the configured provider with retry on length cutoff.
pub async fn test_connection(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    if !check_rate_limit(&format!("ai-test:{}", user.employee.id), 15, 60_000).await? {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Terlalu sering menguji koneksi AI. Coba lagi sebentar." })),
        )
            .into_response());
    }

    let (feature_key, prompt) = match parse_test_input(&request) {
        Ok(vals) => vals,
        Err(error) => return Ok(invalid(error)),
    };

    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();
    let Some(eff) = resolve_effective_execution_config(&by_key, &feature_key) else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Konfigurasi AI tidak ditemukan." })),
        )
            .into_response());
    };
    let Some(endpoint) = eff.endpoint.as_deref() else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Endpoint provider AI belum valid." })),
        )
            .into_response());
    };
    let Some(api_key) = eff.api_key.as_deref() else {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "ok": false,
                "error": "API key AI belum tersimpan. Isi lalu simpan konfigurasi dahulu."
            })),
        )
            .into_response());
    };

    let messages: Vec<AiChatMessage> = if feature_key == "portfolio_autofill" {
        build_portfolio_autofill_messages(
            &PortfolioAutofillPromptInput {
                brief: &prompt,
                title: "",
                category: None,
                demo_url: None,
                tech_stack_hint: None,
                language: "id",
                webpage: None,
            },
            &eff.config_row.system_prompt,
            Some(&eff.config_row.extra_instructions),
        )
    } else if feature_key == "blog_autofill" {
        build_blog_autofill_messages(
            &BlogAutofillPromptInput {
                brief: &prompt,
                title: "",
                category: None,
                keywords_hint: "",
                tone: "",
                language: "id",
            },
            &eff.config_row.system_prompt,
            Some(&eff.config_row.extra_instructions),
        )
    } else if feature_key == "blog_cover" {
        build_blog_cover_direction_messages(
            &BlogCoverDirectionPromptInput {
                title: &prompt,
                category: "Web Development",
                description: "",
                tags: &[],
                custom_prompt: None,
                style: None,
            },
            &eff.config_row.system_prompt,
            Some(&eff.config_row.extra_instructions),
        )
    } else {
        let sys_content = if eff.config_row.system_prompt.is_empty() {
            DEFAULT_CONSULT_SYSTEM_PROMPT.to_owned()
        } else {
            eff.config_row.system_prompt.clone()
        };
        vec![
            AiChatMessage {
                role: "system".to_owned(),
                content: sys_content,
            },
            AiChatMessage {
                role: "user".to_owned(),
                content: prompt,
            },
        ]
    };

    let temperature = eff.config_row.temperature();
    let initial_max_tokens = match feature_key.as_str() {
        "portfolio_autofill" => eff.config_row.max_tokens.clamp(2048, 8192),
        "blog_autofill" => eff.config_row.max_tokens.clamp(3000, 8192),
        "blog_cover" => eff.config_row.max_tokens.clamp(900, 4096),
        _ => eff.config_row.max_tokens,
    };

    let mut completion = call_ai_chat_completion(AiChatCompletionRequest {
        provider: &eff.provider,
        endpoint,
        api_key,
        model: &eff.model,
        messages: &messages,
        temperature,
        max_tokens: initial_max_tokens,
        timeout_ms: None,
    })
    .await;

    let mut parsed_preview: Value = Value::Null;
    if let AiCompletionResult::Ok {
        ref content,
        ref finish_reason,
        ..
    } = completion
    {
        if feature_key == "portfolio_autofill" {
            match parse_portfolio_autofill_json(content, None) {
                Ok(draft) => parsed_preview = serde_json::to_value(draft)?,
                Err(_) if finish_reason.as_deref() == Some("length") && initial_max_tokens < 4096 => {
                    completion = call_ai_chat_completion(AiChatCompletionRequest {
                        provider: &eff.provider,
                        endpoint,
                        api_key,
                        model: &eff.model,
                        messages: &messages,
                        temperature,
                        max_tokens: 4096,
                        timeout_ms: None,
                    })
                    .await;
                    if let AiCompletionResult::Ok {
                        content: ref retry_content,
                        ..
                    } = completion
                        && let Ok(draft) = parse_portfolio_autofill_json(retry_content, None)
                    {
                        parsed_preview = serde_json::to_value(draft)?;
                    }
                }
                Err(_) => {}
            }
        } else if feature_key == "blog_autofill" {
            if let Ok(draft) = parse_blog_autofill_json(content) {
                parsed_preview = serde_json::to_value(draft)?;
            }
        } else if feature_key == "blog_cover" {
            let dir = parse_blog_cover_direction_json(content, "Cover Blog Uji", "Web Development", "", &[], None);
            parsed_preview = serde_json::to_value(dir)?;
        }
    }

    match completion {
        AiCompletionResult::Err { error, latency_ms, .. } => {
            super::ai::record_ai_usage(AiUsageEntry {
                feature_key: &feature_key,
                provider: &eff.provider,
                model: &eff.model,
                status: "error",
                latency_ms,
                prompt_tokens: None,
                completion_tokens: None,
                total_tokens: None,
                error_message: Some(&error),
                actor_id: Some(user.employee.id),
                source: "erp-test",
            })
            .await;

            Ok((
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "ok": false,
                    "provider": eff.provider,
                    "model": eff.model,
                    "latency_ms": latency_ms,
                    "error": error,
                })),
            )
                .into_response())
        }
        AiCompletionResult::Ok {
            content,
            latency_ms,
            usage,
            ..
        } => {
            super::ai::record_ai_usage(AiUsageEntry {
                feature_key: &feature_key,
                provider: &eff.provider,
                model: &eff.model,
                status: "ok",
                latency_ms,
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                total_tokens: usage.total_tokens,
                error_message: None,
                actor_id: Some(user.employee.id),
                source: "erp-test",
            })
            .await;

            Ok(Json(json!({
                "ok": true,
                "provider": eff.provider,
                "model": eff.model,
                "latency_ms": latency_ms,
                "usage": usage,
                "reply": content,
                "parsed_preview": parsed_preview,
            }))
            .into_response())
        }
    }
}

#[laravel::query]
pub struct AiLogsQuery {
    pub feature: Option<String>,
    pub limit: Option<String>,
}

/// `GET /api/ai/logs`: returns the 7-day usage summary and recent AI logs filtered optionally by feature.
pub async fn logs(Query(query): Query<AiLogsQuery>) -> laravel::Result<Json<Value>> {
    let feature_param = query.feature.as_deref().map(str::trim).unwrap_or("all");
    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .map_or(50, |n| n.clamp(1, 100));

    let seven_days_ago = laravel::now().minus(7.days()).timestamp();
    let summary = db::query!(
        "SELECT count(*)::int AS total,
                count(*) filter (where status in ('ok', 'handoff'))::int AS success,
                count(*) filter (where status in ('error', 'fallback'))::int AS failed,
                coalesce(round(avg(latency_ms)), 0)::int AS avg_latency_ms,
                coalesce(sum(total_tokens), 0)::int AS total_tokens
         FROM ai_usage_logs
         WHERE created_at >= {seven_days_ago}"
    )
    .select_one_as::<AiLogSummaryRow>()
    .await?
    .unwrap_or_default();

    let rows = if AI_FEATURE_KEYS.contains(&feature_param) {
        db::query!(
            "SELECT id, feature_key, provider, model, status, latency_ms,
                    prompt_tokens, completion_tokens, total_tokens,
                    error_message, actor_id, source, created_at
             FROM ai_usage_logs
             WHERE feature_key = {feature_param}
             ORDER BY created_at DESC
             LIMIT {limit}"
        )
        .select_as::<AiUsageLogRow>()
        .await?
    } else {
        db::query!(
            "SELECT id, feature_key, provider, model, status, latency_ms,
                    prompt_tokens, completion_tokens, total_tokens,
                    error_message, actor_id, source, created_at
             FROM ai_usage_logs
             ORDER BY created_at DESC
             LIMIT {limit}"
        )
        .select_as::<AiUsageLogRow>()
        .await?
    };

    Ok(Json(json!({
        "summary_7d": {
            "total": summary.total,
            "success": summary.success,
            "failed": summary.failed,
            "avg_latency_ms": summary.avg_latency_ms,
            "total_tokens": summary.total_tokens,
        },
        "logs": rows.iter().map(AiUsageLogRow::to_json).collect::<Vec<_>>(),
    })))
}

/// `POST /api/ai/portfolio-autofill`: generates a structured portfolio draft from admin brief and optional live webpage context.
pub async fn portfolio_autofill(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let allowed = user.permissions.contains("portfolio:create")
        || user.permissions.contains("portfolio:update")
        || user.permissions.contains("ai:update");
    if !allowed {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "Forbidden: memerlukan izin portfolio atau ai:update untuk auto-fill AI."
            })),
        )
            .into_response());
    }

    if !check_rate_limit(&format!("ai-autofill:{}", user.employee.id), 15, 60_000).await? {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "error": "Terlalu banyak permintaan auto-fill AI. Tunggu sebentar."
            })),
        )
            .into_response());
    }

    let input = match PortfolioAutofillInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();
    let Some(eff) = resolve_effective_execution_config(&by_key, "portfolio_autofill") else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Konfigurasi AI Portofolio tidak ditemukan." })),
        )
            .into_response());
    };
    if !eff.is_enabled {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "Fitur Auto-Fill AI sedang dinonaktifkan di AI Management."
            })),
        )
            .into_response());
    }
    let Some(endpoint) = eff.endpoint.as_deref() else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Endpoint AI belum valid di AI Management." })),
        )
            .into_response());
    };
    let Some(api_key) = eff.api_key.as_deref() else {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": "API key AI belum diatur. Atur di menu AI Management terlebih dahulu."
            })),
        )
            .into_response());
    };

    let resolved_demo_url = if !input.demo_url.is_empty() {
        input.demo_url.clone()
    } else {
        extract_public_url_from_text(&input.brief).unwrap_or_default()
    };

    let webpage = if resolved_demo_url.is_empty() {
        None
    } else {
        fetch_public_webpage_context(&resolved_demo_url).await
    };
    let effective_demo_url = webpage
        .as_ref()
        .map(|w| w.url.as_str())
        .or((!resolved_demo_url.is_empty()).then_some(resolved_demo_url.as_str()));

    let messages = build_portfolio_autofill_messages(
        &PortfolioAutofillPromptInput {
            brief: &input.brief,
            title: &input.title,
            category: input.category.as_deref(),
            demo_url: effective_demo_url,
            tech_stack_hint: Some(&input.tech_stack_hint),
            language: &input.language,
            webpage: webpage.as_ref(),
        },
        &eff.config_row.system_prompt,
        Some(&eff.config_row.extra_instructions),
    );

    let temperature = eff.config_row.temperature();
    let initial_max_tokens = eff.config_row.max_tokens.clamp(2048, 4096);
    let mut total_latency_ms = 0i64;

    let mut completion = call_ai_chat_completion(AiChatCompletionRequest {
        provider: &eff.provider,
        endpoint,
        api_key,
        model: &eff.model,
        messages: &messages,
        temperature,
        max_tokens: initial_max_tokens,
        timeout_ms: None,
    })
    .await;

    let (content, usage, finish_reason) = match completion {
        AiCompletionResult::Err { error, latency_ms, .. } => {
            total_latency_ms += latency_ms;
            super::ai::record_ai_usage(AiUsageEntry {
                feature_key: "portfolio_autofill",
                provider: &eff.provider,
                model: &eff.model,
                status: "error",
                latency_ms: total_latency_ms,
                prompt_tokens: None,
                completion_tokens: None,
                total_tokens: None,
                error_message: Some(&error),
                actor_id: Some(user.employee.id),
                source: "erp-portfolio",
            })
            .await;
            return Ok((StatusCode::BAD_GATEWAY, Json(json!({ "error": error }))).into_response());
        }
        AiCompletionResult::Ok {
            content,
            latency_ms,
            usage,
            finish_reason,
        } => {
            total_latency_ms += latency_ms;
            (content, usage, finish_reason)
        }
    };

    let mut final_usage = usage;
    let mut final_finish_reason = finish_reason;
    let mut draft_res = parse_portfolio_autofill_json(&content, effective_demo_url);

    if draft_res.is_err() && final_finish_reason.as_deref() == Some("length") && initial_max_tokens < 4096 {
        completion = call_ai_chat_completion(AiChatCompletionRequest {
            provider: &eff.provider,
            endpoint,
            api_key,
            model: &eff.model,
            messages: &messages,
            temperature,
            max_tokens: 4096,
            timeout_ms: None,
        })
        .await;
        match completion {
            AiCompletionResult::Err { error, latency_ms, .. } => {
                total_latency_ms += latency_ms;
                super::ai::record_ai_usage(AiUsageEntry {
                    feature_key: "portfolio_autofill",
                    provider: &eff.provider,
                    model: &eff.model,
                    status: "error",
                    latency_ms: total_latency_ms,
                    prompt_tokens: None,
                    completion_tokens: None,
                    total_tokens: None,
                    error_message: Some(&error),
                    actor_id: Some(user.employee.id),
                    source: "erp-portfolio",
                })
                .await;
                return Ok((StatusCode::BAD_GATEWAY, Json(json!({ "error": error }))).into_response());
            }
            AiCompletionResult::Ok {
                content: retry_content,
                latency_ms,
                usage: retry_usage,
                finish_reason: retry_finish,
            } => {
                total_latency_ms += latency_ms;
                final_usage = retry_usage;
                final_finish_reason = retry_finish;
                draft_res = parse_portfolio_autofill_json(&retry_content, effective_demo_url);
            }
        }
    }

    match draft_res {
        Ok(draft) => {
            super::ai::record_ai_usage(AiUsageEntry {
                feature_key: "portfolio_autofill",
                provider: &eff.provider,
                model: &eff.model,
                status: "ok",
                latency_ms: total_latency_ms,
                prompt_tokens: final_usage.prompt_tokens,
                completion_tokens: final_usage.completion_tokens,
                total_tokens: final_usage.total_tokens,
                error_message: None,
                actor_id: Some(user.employee.id),
                source: "erp-portfolio",
            })
            .await;

            Ok(Json(json!({
                "ok": true,
                "draft": draft,
                "meta": {
                    "provider": eff.provider,
                    "model": eff.model,
                    "latency_ms": total_latency_ms,
                    "total_tokens": final_usage.total_tokens,
                    "source_url_fetched": webpage.as_ref().map(|w| w.url.as_str()),
                }
            }))
            .into_response())
        }
        Err(parse_err) => {
            let final_error = if final_finish_reason.as_deref() == Some("length") {
                "Output JSON AI terpotong karena batas Max Tokens habis. Naikkan Max Tokens Auto-Fill di AI Management."
                    .to_owned()
            } else {
                parse_err
            };
            super::ai::record_ai_usage(AiUsageEntry {
                feature_key: "portfolio_autofill",
                provider: &eff.provider,
                model: &eff.model,
                status: "error",
                latency_ms: total_latency_ms,
                prompt_tokens: final_usage.prompt_tokens,
                completion_tokens: final_usage.completion_tokens,
                total_tokens: final_usage.total_tokens,
                error_message: Some(&final_error),
                actor_id: Some(user.employee.id),
                source: "erp-portfolio",
            })
            .await;

            Ok((StatusCode::BAD_GATEWAY, Json(json!({ "error": final_error }))).into_response())
        }
    }
}

#[derive(Default, db::FromRow)]
struct AiLogSummaryRow {
    total: i32,
    success: i32,
    failed: i32,
    avg_latency_ms: i32,
    total_tokens: i32,
}

#[derive(db::FromRow)]
struct AiUsageLogRow {
    id: Uuid,
    feature_key: String,
    provider: String,
    model: String,
    status: String,
    latency_ms: i32,
    prompt_tokens: Option<i32>,
    completion_tokens: Option<i32>,
    total_tokens: Option<i32>,
    error_message: Option<String>,
    actor_id: Option<Uuid>,
    source: String,
    created_at: Timestamp,
}

impl AiUsageLogRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "feature_key": self.feature_key,
            "provider": self.provider,
            "model": self.model,
            "status": self.status,
            "latency_ms": self.latency_ms,
            "prompt_tokens": self.prompt_tokens,
            "completion_tokens": self.completion_tokens,
            "total_tokens": self.total_tokens,
            "error_message": self.error_message,
            "actor_id": self.actor_id,
            "source": self.source,
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}

struct UpdateConfigInput {
    feature_key: String,
    is_enabled: bool,
    provider: String,
    custom_endpoint: Option<String>,
    model: String,
    api_key: Option<String>,
    clear_api_key: bool,
    use_shared_key: bool,
    system_prompt: String,
    temperature: f64,
    max_tokens: i32,
    assistant_name: Option<String>,
    greeting_message: Option<String>,
    handoff_phrases: Option<Vec<String>>,
    fallback_messages: Option<Vec<String>>,
    extra_instructions: Option<String>,
}

impl UpdateConfigInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let feature_key = parse_req_enum(obj, "feature_key", &AI_FEATURE_KEYS, &mut field_errors);
        let is_enabled = match obj.get("is_enabled").and_then(Value::as_bool) {
            Some(b) => Some(b),
            None => {
                field_errors.insert("is_enabled".into(), json!(["Expected boolean"]));
                None
            }
        };
        let provider = parse_req_enum(obj, "provider", &AI_PROVIDERS, &mut field_errors);
        let custom_endpoint = parse_opt_nullable_str(obj, "custom_endpoint", 500, &mut field_errors);
        let model = match obj.get("model").and_then(Value::as_str) {
            Some(s) if s.trim().chars().count() <= 140 => Some(s.trim().to_owned()),
            Some(_) => {
                field_errors.insert("model".into(), json!(["Expected at most 140 characters"]));
                None
            }
            None => {
                field_errors.insert("model".into(), json!(["Expected string"]));
                None
            }
        };
        let api_key = parse_opt_nullable_str(obj, "api_key", 400, &mut field_errors);
        let clear_api_key = parse_opt_bool(obj, "clear_api_key", false, &mut field_errors);
        let use_shared_key = parse_opt_bool(obj, "use_shared_key", false, &mut field_errors);
        let system_prompt = parse_default_str(obj, "system_prompt", "", 8000, &mut field_errors);

        let temperature = match obj.get("temperature") {
            None => 0.7,
            Some(v) => match v.as_f64() {
                Some(n) if n.is_finite() && (0.0..=2.0).contains(&n) => n,
                _ => {
                    field_errors.insert("temperature".into(), json!(["Expected number from 0 to 2"]));
                    0.7
                }
            },
        };
        let max_tokens = match obj.get("max_tokens") {
            None => 512,
            Some(v) => match v.as_i64() {
                Some(n) if (64..=8192).contains(&n) => n as i32,
                _ => {
                    field_errors.insert("max_tokens".into(), json!(["Expected integer from 64 to 8192"]));
                    512
                }
            },
        };

        let assistant_name = parse_opt_ranged_str(obj, "assistant_name", 1, 60, &mut field_errors);
        let greeting_message = parse_opt_ranged_str(obj, "greeting_message", 0, 1000, &mut field_errors);
        let handoff_phrases = parse_opt_str_array(obj, "handoff_phrases", 1, 100, 30, &mut field_errors);
        let fallback_messages = parse_opt_str_array(obj, "fallback_messages", 1, 500, 10, &mut field_errors);
        let extra_instructions = parse_opt_ranged_str(obj, "extra_instructions", 0, 2000, &mut field_errors);

        if let (Some(fk), Some(prov), Some(m)) = (&feature_key, &provider, &model) {
            let endpoint_trimmed = custom_endpoint.as_deref().map(str::trim).unwrap_or("");
            let uses_shared = fk != "consult" && use_shared_key;
            if !uses_shared && m.trim().is_empty() {
                field_errors.insert("model".into(), json!(["Model ID wajib diisi."]));
            }
            if prov == "custom" && !uses_shared && endpoint_trimmed.is_empty() {
                field_errors.insert(
                    "custom_endpoint".into(),
                    json!(["Custom endpoint HTTPS wajib diisi untuk provider custom."]),
                );
            } else if !endpoint_trimmed.is_empty() && !is_safe_https_url(endpoint_trimmed) {
                field_errors.insert(
                    "custom_endpoint".into(),
                    json!(["Endpoint AI harus memakai URL https:// yang valid."]),
                );
            }
        }

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            feature_key: feature_key.expect("validated"),
            is_enabled: is_enabled.expect("validated"),
            provider: provider.expect("validated"),
            custom_endpoint,
            model: model.expect("validated"),
            api_key,
            clear_api_key,
            use_shared_key,
            system_prompt,
            temperature,
            max_tokens,
            assistant_name,
            greeting_message,
            handoff_phrases,
            fallback_messages,
            extra_instructions,
        })
    }
}

struct PortfolioAutofillInput {
    brief: String,
    title: String,
    category: Option<String>,
    demo_url: String,
    tech_stack_hint: String,
    language: String,
}

impl PortfolioAutofillInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let brief = parse_default_str(obj, "brief", "", 2000, &mut field_errors);
        let title = parse_default_str(obj, "title", "", 140, &mut field_errors);
        let category = match obj.get("category") {
            None => None,
            Some(Value::String(s)) if PORTFOLIO_CATEGORIES.contains(&s.as_str()) => Some(s.clone()),
            Some(_) => {
                field_errors.insert("category".into(), json!(["Kategori portofolio tidak valid"]));
                None
            }
        };
        let demo_url = parse_default_str(obj, "demo_url", "", 500, &mut field_errors);
        let tech_stack_hint = parse_default_str(obj, "tech_stack_hint", "", 400, &mut field_errors);
        let language = match obj.get("language") {
            None => "id".to_owned(),
            Some(Value::String(s)) if matches!(s.as_str(), "id" | "en") => s.clone(),
            Some(_) => {
                field_errors.insert("language".into(), json!(["Expected 'id' or 'en'"]));
                "id".to_owned()
            }
        };

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        if brief.chars().count() < 4 && title.chars().count() < 3 {
            return Err(json!({
                "formErrors": ["Isi catatan singkat minimal 4 karakter atau judul project minimal 3 karakter."],
                "fieldErrors": {}
            }));
        }

        Ok(Self {
            brief,
            title,
            category,
            demo_url,
            tech_stack_hint,
            language,
        })
    }
}

fn parse_test_input(request: &Request) -> Result<(String, String), Value> {
    let body = body_of(request);
    let Some(obj) = body.as_object() else {
        return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
    };

    let mut field_errors = Map::new();
    let feature_key = parse_req_enum(obj, "feature_key", &AI_FEATURE_KEYS, &mut field_errors);
    let prompt = parse_opt_ranged_str(obj, "prompt", 2, 1000, &mut field_errors);
    if prompt.is_none() && !field_errors.contains_key("prompt") {
        field_errors.insert("prompt".into(), json!(["Expected string with 2-1000 characters"]));
    }

    if !field_errors.is_empty() {
        return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
    }

    Ok((feature_key.expect("validated"), prompt.expect("validated")))
}

fn parse_req_enum(
    obj: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match obj.get(key).and_then(Value::as_str) {
        Some(val) if allowed.contains(&val) => Some(val.to_owned()),
        _ => {
            field_errors.insert(key.into(), json!([format!("Expected one of {}", allowed.join(", "))]));
            None
        }
    }
}

fn parse_opt_bool(obj: &Map<String, Value>, key: &str, default: bool, field_errors: &mut Map<String, Value>) -> bool {
    match obj.get(key) {
        None => default,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected boolean"]));
            default
        }
    }
}

fn parse_opt_nullable_str(
    obj: &Map<String, Value>,
    key: &str,
    max_len: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match obj.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.chars().count() > max_len {
                field_errors.insert(key.into(), json!([format!("Expected at most {max_len} characters")]));
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string or null"]));
            None
        }
    }
}

fn parse_default_str(
    obj: &Map<String, Value>,
    key: &str,
    default: &str,
    max_len: usize,
    field_errors: &mut Map<String, Value>,
) -> String {
    match obj.get(key) {
        None => default.to_owned(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.chars().count() > max_len {
                field_errors.insert(key.into(), json!([format!("Expected at most {max_len} characters")]));
                default.to_owned()
            } else {
                trimmed.to_owned()
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            default.to_owned()
        }
    }
}

fn parse_opt_ranged_str(
    obj: &Map<String, Value>,
    key: &str,
    min_len: usize,
    max_len: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match obj.get(key) {
        None => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            let count = trimmed.chars().count();
            if count < min_len || count > max_len {
                field_errors.insert(
                    key.into(),
                    json!([format!("Expected string with {min_len}..={max_len} characters")]),
                );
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

fn parse_opt_str_array(
    obj: &Map<String, Value>,
    key: &str,
    min_item_len: usize,
    max_item_len: usize,
    max_items: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<Vec<String>> {
    let val = obj.get(key)?;
    let Some(arr) = val.as_array() else {
        field_errors.insert(key.into(), json!(["Expected array of strings"]));
        return None;
    };
    if arr.len() > max_items {
        field_errors.insert(key.into(), json!([format!("Expected at most {max_items} items")]));
        return None;
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            field_errors.insert(key.into(), json!(["Expected array of strings"]));
            return None;
        };
        let trimmed = s.trim();
        let len = trimmed.chars().count();
        if len < min_item_len || len > max_item_len {
            field_errors.insert(
                key.into(),
                json!([format!("Each item must be {min_item_len}..={max_item_len} characters")]),
            );
            return None;
        }
        out.push(trimmed.to_owned());
    }
    Some(out)
}
