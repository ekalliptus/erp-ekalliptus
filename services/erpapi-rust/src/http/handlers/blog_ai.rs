use std::collections::HashMap;

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Map, Value, json};

use super::agent_storage::upload_and_sign_download;
use super::ai::{
    AiConfigRow, AiUsageEntry, EffectiveAiConfig, ensure_ai_default_rows, record_ai_usage,
    resolve_effective_execution_config,
};
use super::blog::BlogPostRow;
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::ai_provider::{
    AI_FEATURE_KEYS, AiChatCompletionRequest, AiCompletionResult, AiImageGenerationResult, AiRouterModelInfo,
    call_ai_chat_completion, call_ai_image_generation, fetch_ai_router_models, is_image_capable_model,
    resolve_models_endpoint_url,
};
use crate::actions::blog_ai::{
    BlogAutofillPromptInput, BlogCoverArtDirection, BlogCoverDirectionPromptInput, build_blog_autofill_messages,
    build_blog_cover_direction_messages, default_blog_cover_direction, parse_blog_autofill_json,
    parse_blog_cover_direction_json, render_editorial_blog_svg,
};
use crate::actions::rate_limit::check_rate_limit;
use crate::actions::web_fetch::slugify_portfolio_title;
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

#[laravel::query]
pub struct AiModelsQuery {
    pub feature: Option<String>,
}

fn can_use_blog_ai(user: &AuthenticatedEmployee) -> bool {
    user.permissions.contains("blog:create")
        || user.permissions.contains("blog:update")
        || user.permissions.contains("ai:update")
}

fn can_view_ai_models(user: &AuthenticatedEmployee) -> bool {
    user.permissions.contains("ai:view") || can_use_blog_ai(user)
}

fn build_blog_object_key(prefix: &str, slug: &str, ext: &str) -> String {
    let ts_ms = laravel::now().timestamp().as_millisecond();
    let full_uuid = laravel::str::uuid().to_string();
    let short_uuid = &full_uuid[..8];
    let safe_slug = slugify_portfolio_title(slug);
    let final_slug = if safe_slug.is_empty() { "artikel" } else { &safe_slug };
    format!("blog/{prefix}/{ts_ms}-{short_uuid}-{final_slug}.{ext}")
}

fn resolve_text_direction_config<'a>(
    by_key: &'a HashMap<String, AiConfigRow>,
    cover_eff: &'a EffectiveAiConfig,
) -> Option<EffectiveAiConfig> {
    if !is_image_capable_model(&cover_eff.model) && cover_eff.endpoint.is_some() && cover_eff.api_key.is_some() {
        return resolve_effective_execution_config(by_key, "blog_cover");
    }
    for key in ["blog_autofill", "consult"] {
        if let Some(cfg) = resolve_effective_execution_config(by_key, key)
            && cfg.endpoint.is_some()
            && cfg.api_key.is_some()
            && !is_image_capable_model(&cfg.model)
        {
            return Some(cfg);
        }
    }
    None
}

/// `GET /api/ai/models`: queries OpenAI-compatible `/models` on the configured router/provider endpoint.
pub async fn models(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Query(query): Query<AiModelsQuery>,
) -> laravel::Result<Response> {
    if !can_view_ai_models(&user) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Forbidden: Anda tidak memiliki izin melihat daftar model AI." })),
        )
            .into_response());
    }

    let feature = query
        .feature
        .as_deref()
        .map(str::trim)
        .filter(|s| AI_FEATURE_KEYS.contains(s))
        .unwrap_or("blog_cover");

    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();
    let eff = resolve_effective_execution_config(&by_key, feature)
        .or_else(|| resolve_effective_execution_config(&by_key, "consult"));

    let Some(eff) = eff else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Konfigurasi AI tidak ditemukan." })),
        )
            .into_response());
    };
    let Some(chat_endpoint) = eff.endpoint.as_deref() else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Endpoint AI belum valid di AI Management." })),
        )
            .into_response());
    };
    let Some(models_url) = resolve_models_endpoint_url("custom", Some(chat_endpoint)) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "URL endpoint /models AI tidak valid." })),
        )
            .into_response());
    };
    let Some(api_key) = eff.api_key.as_deref() else {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": "API key AI belum tersimpan. Atur di menu AI Management terlebih dahulu."
            })),
        )
            .into_response());
    };

    match fetch_ai_router_models(&eff.provider, &models_url, api_key).await {
        Ok(list) => {
            let image_models: Vec<String> = list
                .iter()
                .filter(|m| m.is_image_capable)
                .map(|m| m.id.clone())
                .collect();
            Ok(Json(json!({
                "ok": true,
                "provider": eff.provider,
                "models": list,
                "image_models": image_models,
            }))
            .into_response())
        }
        Err((status, message)) => Ok((
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            Json(json!({ "ok": false, "error": message })),
        )
            .into_response()),
    }
}

struct BlogAutofillInput {
    brief: String,
    title: String,
    category: Option<String>,
    keywords_hint: String,
    tone: String,
    language: String,
}

impl BlogAutofillInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let brief = pick_str(obj, "brief", 2000, &mut field_errors);
        let title = pick_str(obj, "title", 160, &mut field_errors);
        let category = obj
            .get("category")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 60)
            .map(str::to_owned);
        let keywords_hint = pick_str(obj, "keywords_hint", 400, &mut field_errors);
        let tone = pick_str(obj, "tone", 120, &mut field_errors);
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
                "formErrors": ["Isi topik/brief minimal 4 karakter atau judul artikel minimal 3 karakter."],
                "fieldErrors": {}
            }));
        }

        Ok(Self {
            brief,
            title,
            category,
            keywords_hint,
            tone,
            language,
        })
    }
}

/// `POST /api/ai/blog-autofill`: generates structured Indonesian/English blog article HTML and SEO metadata.
pub async fn autofill(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    if !can_use_blog_ai(&user) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "Forbidden: memerlukan izin blog atau ai:update untuk AI Auto-Fill Blog."
            })),
        )
            .into_response());
    }

    if !check_rate_limit(&format!("ai-blog-autofill:{}", user.employee.id), 15, 60_000).await? {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Terlalu banyak permintaan AI Artikel Blog. Tunggu sebentar." })),
        )
            .into_response());
    }

    let input = match BlogAutofillInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();
    let Some(eff) = resolve_effective_execution_config(&by_key, "blog_autofill") else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Konfigurasi AI Blog tidak ditemukan." })),
        )
            .into_response());
    };
    if !eff.is_enabled {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Fitur AI Auto-Fill Blog sedang dinonaktifkan di AI Management." })),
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
            Json(json!({ "error": "API key AI belum diatur di AI Management." })),
        )
            .into_response());
    };

    let messages = build_blog_autofill_messages(
        &BlogAutofillPromptInput {
            brief: &input.brief,
            title: &input.title,
            category: input.category.as_deref(),
            keywords_hint: &input.keywords_hint,
            tone: &input.tone,
            language: &input.language,
        },
        &eff.config_row.system_prompt,
        Some(&eff.config_row.extra_instructions),
    );

    let temperature = eff.config_row.temperature();
    let initial_max_tokens = eff.config_row.max_tokens.clamp(2500, 8192);
    let mut total_latency_ms = 0i64;

    let mut completion = call_ai_chat_completion(AiChatCompletionRequest {
        provider: &eff.provider,
        endpoint,
        api_key,
        model: &eff.model,
        messages: &messages,
        temperature,
        max_tokens: initial_max_tokens,
        timeout_ms: Some(60_000),
    })
    .await;

    let (content, usage, finish_reason) = match completion {
        AiCompletionResult::Err { error, latency_ms, .. } => {
            total_latency_ms += latency_ms;
            record_ai_usage(AiUsageEntry {
                feature_key: "blog_autofill",
                provider: &eff.provider,
                model: &eff.model,
                status: "error",
                latency_ms: total_latency_ms,
                prompt_tokens: None,
                completion_tokens: None,
                total_tokens: None,
                error_message: Some(&error),
                actor_id: Some(user.employee.id),
                source: "erp-blog",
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
    let mut draft_res = parse_blog_autofill_json(&content);

    if draft_res.is_err() && final_finish_reason.as_deref() == Some("length") && initial_max_tokens < 6144 {
        completion = call_ai_chat_completion(AiChatCompletionRequest {
            provider: &eff.provider,
            endpoint,
            api_key,
            model: &eff.model,
            messages: &messages,
            temperature,
            max_tokens: 6144,
            timeout_ms: Some(60_000),
        })
        .await;
        if let AiCompletionResult::Ok {
            content: retry_content,
            latency_ms,
            usage: retry_usage,
            finish_reason: retry_finish,
        } = completion
        {
            total_latency_ms += latency_ms;
            final_usage = retry_usage;
            final_finish_reason = retry_finish;
            draft_res = parse_blog_autofill_json(&retry_content);
        }
    }

    match draft_res {
        Ok(draft) => {
            record_ai_usage(AiUsageEntry {
                feature_key: "blog_autofill",
                provider: &eff.provider,
                model: &eff.model,
                status: "ok",
                latency_ms: total_latency_ms,
                prompt_tokens: final_usage.prompt_tokens,
                completion_tokens: final_usage.completion_tokens,
                total_tokens: final_usage.total_tokens,
                error_message: None,
                actor_id: Some(user.employee.id),
                source: "erp-blog",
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
                }
            }))
            .into_response())
        }
        Err(parse_err) => {
            let err_msg = if final_finish_reason.as_deref() == Some("length") {
                "Output JSON artikel AI terpotong karena batas Max Tokens habis. Naikkan Max Tokens Auto-Fill Blog di AI Management."
                    .to_owned()
            } else {
                parse_err
            };
            record_ai_usage(AiUsageEntry {
                feature_key: "blog_autofill",
                provider: &eff.provider,
                model: &eff.model,
                status: "error",
                latency_ms: total_latency_ms,
                prompt_tokens: final_usage.prompt_tokens,
                completion_tokens: final_usage.completion_tokens,
                total_tokens: final_usage.total_tokens,
                error_message: Some(&err_msg),
                actor_id: Some(user.employee.id),
                source: "erp-blog",
            })
            .await;
            Ok((StatusCode::BAD_GATEWAY, Json(json!({ "error": err_msg }))).into_response())
        }
    }
}

struct BlogCoverInput {
    title: String,
    slug: String,
    category: String,
    description: String,
    tags: Vec<String>,
    custom_prompt: Option<String>,
    style: Option<String>,
    theme: String,
    mode: String,
    model_override: Option<String>,
    post_id: Option<Uuid>,
    apply_to_post: bool,
}

impl BlogCoverInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let title = pick_str(obj, "title", 180, &mut field_errors);
        let slug = pick_str(obj, "slug", 140, &mut field_errors);
        let category = pick_str(obj, "category", 60, &mut field_errors);
        let description = pick_str(obj, "description", 500, &mut field_errors);
        let tags = obj
            .get("tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .take(10)
                    .collect()
            })
            .unwrap_or_default();
        let custom_prompt = obj
            .get("custom_prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(700).collect());
        let style = obj
            .get("style")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(80).collect());
        let theme = match obj.get("theme").and_then(Value::as_str) {
            Some("light") => "light".to_owned(),
            _ => "dark".to_owned(),
        };
        let mode = match obj.get("mode").and_then(Value::as_str) {
            Some("raster") => "raster".to_owned(),
            Some("studio") => "studio".to_owned(),
            _ => "auto".to_owned(),
        };
        let model_override = obj
            .get("model_override")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 140)
            .map(str::to_owned);
        let post_id = match obj
            .get("post_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => None,
            Some(raw) => match parse_uuid(raw) {
                Some(id) => Some(id),
                None => {
                    field_errors.insert("post_id".into(), json!(["post_id bukan UUID valid"]));
                    None
                }
            },
        };
        let apply_to_post = obj.get("apply_to_post").and_then(Value::as_bool).unwrap_or(false);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            title,
            slug,
            category,
            description,
            tags,
            custom_prompt,
            style,
            theme,
            mode,
            model_override,
            post_id,
            apply_to_post,
        })
    }
}

async fn apply_generated_cover_to_post(
    post_id: Uuid,
    actor_id: Option<Uuid>,
    platform: &str,
    image_key: &str,
    image_alt: &str,
    source_tag: &str,
) -> laravel::Result<bool> {
    let Some(existing) = db::query!("SELECT * FROM blog_posts WHERE id = {post_id} LIMIT 1")
        .select_one_as::<BlogPostRow>()
        .await?
    else {
        return Ok(false);
    };

    let now = laravel::now().timestamp();
    let entity_id = post_id.to_string();
    let next_alt = if existing
        .image_alt
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty())
    {
        existing.image_alt.clone()
    } else {
        Some(image_alt.to_owned())
    };
    let before_data = json!({
        "image_key": existing.image_key,
        "image_alt": existing.image_alt,
    });
    let after_data = json!({
        "image_key": image_key,
        "image_alt": next_alt,
        "generated_by": source_tag,
    });
    let image_key_owned = image_key.to_owned();
    let platform_owned = platform.to_owned();

    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE blog_posts
             SET image_key = {image_key_owned},
                 image_alt = {next_alt},
                 updated_by = {actor_id},
                 updated_at = {now}
             WHERE id = {post_id}"
        )
        .update()
        .await?;

        if let Some(actor) = actor_id {
            db::query!(
                tx,
                "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
                 VALUES ({actor}, {platform_owned}, 'blog', 'generate_blog_cover_ai', {entity_id}, {before_data}, {after_data})"
            )
            .insert()
            .await?;
        }
        Ok(())
    })
    .await?;

    Ok(true)
}

async fn discover_image_model_if_any(provider: &str, chat_endpoint: &str, api_key: &str) -> Option<String> {
    let models_url = resolve_models_endpoint_url("custom", Some(chat_endpoint))?;
    let list: Vec<AiRouterModelInfo> = fetch_ai_router_models(provider, &models_url, api_key).await.ok()?;
    list.into_iter().find(|m| m.is_image_capable).map(|m| m.id)
}

pub(crate) struct GeneratedCoverOutcome {
    pub mode: &'static str,
    pub model: String,
    pub provider: String,
    pub latency_ms: i64,
    pub used_prompt: String,
    pub image_alt: String,
    pub art_direction: BlogCoverArtDirection,
    pub image_key: Option<String>,
    pub image_preview_url: Option<String>,
    pub svg: Option<String>,
    pub raster_notice: Option<String>,
}

pub(crate) struct BlogCoverExecInput<'a> {
    pub by_key: &'a HashMap<String, AiConfigRow>,
    pub prefix: &'a str,
    pub actor_id: Option<Uuid>,
    pub source: &'a str,
    pub title: &'a str,
    pub slug: &'a str,
    pub category: &'a str,
    pub description: &'a str,
    pub tags: &'a [String],
    pub custom_prompt: Option<&'a str>,
    pub style: Option<&'a str>,
    pub theme: &'a str,
    pub mode: &'a str,
    pub model_override: Option<&'a str>,
    pub upload_studio_svg: bool,
}

pub(crate) async fn execute_blog_cover_generation(
    input: BlogCoverExecInput<'_>,
) -> Result<GeneratedCoverOutcome, (u16, String)> {
    let eff = resolve_effective_execution_config(input.by_key, "blog_cover")
        .ok_or_else(|| (404, "Konfigurasi AI Cover Blog tidak ditemukan.".to_owned()))?;
    if !eff.is_enabled {
        return Err((
            403,
            "Fitur AI Cover Blog sedang dinonaktifkan di AI Management.".to_owned(),
        ));
    }
    let endpoint = eff
        .endpoint
        .clone()
        .ok_or_else(|| (400, "Endpoint AI belum valid di AI Management.".to_owned()))?;
    let api_key = eff
        .api_key
        .clone()
        .ok_or_else(|| (422, "API key AI belum diatur di AI Management.".to_owned()))?;

    let mut fallback_dir = default_blog_cover_direction(
        input.title,
        input.category,
        input.description,
        input.tags,
        input.custom_prompt,
    );
    if let Some(cp) = input.custom_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        fallback_dir.image_prompt = format!(
            "Editorial technology blog cover 16:9 illustration for '{}': {}. Clean modern digital studio style, crisp depth, no cluttered text.",
            input.title.trim(),
            cp
        );
    }

    let mut raster_model: Option<String> = input
        .model_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| is_image_capable_model(&eff.model).then(|| eff.model.clone()));

    let mut raster_notice: Option<String> = None;

    if input.mode != "studio" {
        if raster_model.is_none() {
            raster_model = discover_image_model_if_any(&eff.provider, &endpoint, &api_key).await;
        }

        if let Some(ref img_model) = raster_model {
            let prompt_for_image = fallback_dir.image_prompt.clone();
            match call_ai_image_generation(
                &eff.provider,
                Some(&endpoint),
                &api_key,
                img_model,
                &prompt_for_image,
                "1792x1024",
            )
            .await
            {
                AiImageGenerationResult::Ok {
                    bytes,
                    mime,
                    latency_ms,
                    ..
                } => {
                    let object_key = build_blog_object_key(input.prefix, input.slug, mime.ext());
                    let preview_url = upload_and_sign_download(&object_key, bytes, mime.as_str(), 3600)
                        .await
                        .map_err(|err| (500, format!("Gagal menyimpan gambar AI ke Storage: {err}")))?;

                    record_ai_usage(AiUsageEntry {
                        feature_key: "blog_cover",
                        provider: &eff.provider,
                        model: img_model,
                        status: "ok",
                        latency_ms,
                        prompt_tokens: None,
                        completion_tokens: None,
                        total_tokens: None,
                        error_message: None,
                        actor_id: input.actor_id,
                        source: input.source,
                    })
                    .await;

                    return Ok(GeneratedCoverOutcome {
                        mode: "raster_ai",
                        model: img_model.clone(),
                        provider: eff.provider.clone(),
                        latency_ms,
                        used_prompt: prompt_for_image,
                        image_alt: fallback_dir.image_alt.clone(),
                        art_direction: fallback_dir,
                        image_key: Some(object_key),
                        image_preview_url: Some(preview_url),
                        svg: None,
                        raster_notice: None,
                    });
                }
                AiImageGenerationResult::Err {
                    error,
                    latency_ms,
                    status_code,
                    unsupported_endpoint,
                } => {
                    if input.mode == "raster" {
                        record_ai_usage(AiUsageEntry {
                            feature_key: "blog_cover",
                            provider: &eff.provider,
                            model: img_model,
                            status: "error",
                            latency_ms,
                            prompt_tokens: None,
                            completion_tokens: None,
                            total_tokens: None,
                            error_message: Some(&error),
                            actor_id: input.actor_id,
                            source: input.source,
                        })
                        .await;
                        return Err((
                            if status_code >= 400 { status_code } else { 502 },
                            format!("Model gambar AI ({img_model}) gagal: {error}"),
                        ));
                    }
                    raster_notice = Some(if unsupported_endpoint {
                        format!(
                            "Endpoint router saat ini hanya menyediakan model teks, dialihkan ke AI Studio Cover ({error})."
                        )
                    } else {
                        format!("Generasi raster ({img_model}) gagal ({error}), memakai AI Studio Cover.")
                    });
                }
            }
        } else if input.mode == "raster" {
            return Err((
                422,
                "Router/provider AI aktif belum mengekspos model image generator. Pilih model image di AI Management atau gunakan mode Studio AI."
                    .to_owned(),
            ));
        } else {
            raster_notice = Some(
                "Router AI aktif hanya memiliki model teks (belum ada model image/diffusion), memakai AI Studio Cover."
                    .to_owned(),
            );
        }
    }

    // Studio AI direction via configured text LLM + deterministic graceful fallback.
    let dir_cfg = resolve_text_direction_config(input.by_key, &eff).unwrap_or(eff);
    let dir_endpoint = dir_cfg.endpoint.as_deref().unwrap_or(&endpoint);
    let dir_key = dir_cfg.api_key.as_deref().unwrap_or(&api_key);

    let messages = build_blog_cover_direction_messages(
        &BlogCoverDirectionPromptInput {
            title: input.title,
            category: input.category,
            description: input.description,
            tags: input.tags,
            custom_prompt: input.custom_prompt,
            style: input.style,
        },
        &dir_cfg.config_row.system_prompt,
        Some(&dir_cfg.config_row.extra_instructions),
    );

    let (used_model, latency_ms, final_dir) = match call_ai_chat_completion(AiChatCompletionRequest {
        provider: &dir_cfg.provider,
        endpoint: dir_endpoint,
        api_key: dir_key,
        model: &dir_cfg.model,
        messages: &messages,
        temperature: dir_cfg.config_row.temperature(),
        max_tokens: dir_cfg.config_row.max_tokens.clamp(900, 4096),
        timeout_ms: Some(45_000),
    })
    .await
    {
        AiCompletionResult::Ok {
            content,
            latency_ms: lat,
            usage,
            ..
        } => {
            let dir = parse_blog_cover_direction_json(
                &content,
                input.title,
                input.category,
                input.description,
                input.tags,
                input.custom_prompt,
            );
            record_ai_usage(AiUsageEntry {
                feature_key: "blog_cover",
                provider: &dir_cfg.provider,
                model: &dir_cfg.model,
                status: "ok",
                latency_ms: lat,
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                total_tokens: usage.total_tokens,
                error_message: None,
                actor_id: input.actor_id,
                source: input.source,
            })
            .await;
            (dir_cfg.model.clone(), lat, dir)
        }
        AiCompletionResult::Err {
            error, latency_ms: lat, ..
        } => {
            record_ai_usage(AiUsageEntry {
                feature_key: "blog_cover",
                provider: &dir_cfg.provider,
                model: &dir_cfg.model,
                status: "fallback",
                latency_ms: lat,
                prompt_tokens: None,
                completion_tokens: None,
                total_tokens: None,
                error_message: Some(&error),
                actor_id: input.actor_id,
                source: input.source,
            })
            .await;
            (format!("{} (fallback)", dir_cfg.model), lat, fallback_dir)
        }
    };

    let svg = render_editorial_blog_svg(&final_dir, input.theme);
    let (image_key, image_preview_url) = if input.upload_studio_svg {
        let key = build_blog_object_key(input.prefix, input.slug, "svg");
        let preview = upload_and_sign_download(&key, svg.as_bytes().to_vec(), "image/svg+xml", 3600)
            .await
            .map_err(|err| (500, format!("Gagal menyimpan SVG studio ke Storage: {err}")))?;
        (Some(key), Some(preview))
    } else {
        (None, None)
    };

    Ok(GeneratedCoverOutcome {
        mode: "ai_studio",
        model: used_model,
        provider: dir_cfg.provider.clone(),
        latency_ms,
        used_prompt: final_dir.image_prompt.clone(),
        image_alt: final_dir.image_alt.clone(),
        art_direction: final_dir,
        image_key,
        image_preview_url,
        svg: Some(svg),
        raster_notice,
    })
}

/// `POST /api/ai/blog-cover`: generates either an AI raster image or AI Studio art-directed cover for an article.
pub async fn cover(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    if !can_use_blog_ai(&user) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "Forbidden: memerlukan izin blog atau ai:update untuk membuat Cover AI Blog."
            })),
        )
            .into_response());
    }

    if !check_rate_limit(&format!("ai-blog-cover:{}", user.employee.id), 25, 60_000).await? {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Terlalu banyak permintaan Cover AI. Tunggu sebentar." })),
        )
            .into_response());
    }

    let mut input = match BlogCoverInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    if input.apply_to_post && input.post_id.is_some() && !user.permissions.contains("blog:update") {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Forbidden: memerlukan izin blog:update untuk menyimpan cover ke artikel." })),
        )
            .into_response());
    }

    if let Some(pid) = input.post_id
        && let Some(row) = db::query!("SELECT * FROM blog_posts WHERE id = {pid} LIMIT 1")
            .select_one_as::<BlogPostRow>()
            .await?
    {
        if input.title.is_empty() {
            input.title = row.title;
        }
        if input.slug.is_empty() {
            input.slug = row.slug;
        }
        if input.category.is_empty() {
            input.category = row.category;
        }
        if input.description.is_empty() {
            input.description = row.description;
        }
        if input.tags.is_empty()
            && let Some(arr) = row.tags.as_array()
        {
            input.tags = arr.iter().filter_map(Value::as_str).map(str::to_owned).collect();
        }
    }

    if input.title.chars().count() < 3 && input.custom_prompt.as_deref().map_or(0, |s| s.chars().count()) < 4 {
        return Ok(invalid(json!({
            "formErrors": ["Isi judul artikel minimal 3 karakter atau prompt cover minimal 4 karakter."],
            "fieldErrors": {}
        })));
    }

    let slug_src = if input.slug.is_empty() {
        &input.title
    } else {
        &input.slug
    };
    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();
    let prefix = user.employee.id.to_string();

    let outcome = match execute_blog_cover_generation(BlogCoverExecInput {
        by_key: &by_key,
        prefix: &prefix,
        actor_id: Some(user.employee.id),
        source: "erp-blog-cover",
        title: &input.title,
        slug: slug_src,
        category: &input.category,
        description: &input.description,
        tags: &input.tags,
        custom_prompt: input.custom_prompt.as_deref(),
        style: input.style.as_deref(),
        theme: &input.theme,
        mode: &input.mode,
        model_override: input.model_override.as_deref(),
        upload_studio_svg: input.apply_to_post,
    })
    .await
    {
        Ok(res) => res,
        Err((status, err)) => {
            return Ok((
                StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
                Json(json!({ "error": err })),
            )
                .into_response());
        }
    };

    if input.apply_to_post
        && let (Some(pid), Some(key)) = (input.post_id, outcome.image_key.as_deref())
    {
        let _ = apply_generated_cover_to_post(
            pid,
            Some(user.employee.id),
            user.platform.as_str(),
            key,
            &outcome.image_alt,
            outcome.mode,
        )
        .await?;
    }

    Ok(Json(json!({
        "ok": true,
        "mode": outcome.mode,
        "provider": outcome.provider,
        "model": outcome.model,
        "latency_ms": outcome.latency_ms,
        "used_prompt": outcome.used_prompt,
        "image_alt": outcome.image_alt,
        "art_direction": outcome.art_direction,
        "image_key": outcome.image_key,
        "image_preview_url": outcome.image_preview_url,
        "svg": outcome.svg,
        "raster_notice": outcome.raster_notice,
    }))
    .into_response())
}

/// CLI helper: generates AI covers for all published/draft articles with `image_key IS NULL`.
pub(crate) async fn batch_generate_missing_covers(force: bool) -> laravel::Result<String> {
    let rows = ensure_ai_default_rows().await?;
    let by_key: HashMap<String, AiConfigRow> = rows.into_iter().map(|r| (r.feature_key.clone(), r)).collect();

    let mut discovered_image_model: Option<String> = None;
    let mut batch_mode = "studio";
    if let Some(eff) = resolve_effective_execution_config(&by_key, "blog_cover")
        && let (Some(chat_ep), Some(key)) = (eff.endpoint.as_deref(), eff.api_key.as_deref())
    {
        if is_image_capable_model(&eff.model) {
            discovered_image_model = Some(eff.model.clone());
            batch_mode = "auto";
        } else if let Some(models_url) = resolve_models_endpoint_url("custom", Some(chat_ep))
            && let Ok(list) = fetch_ai_router_models(&eff.provider, &models_url, key).await
        {
            let ids: Vec<String> = list.iter().map(|m| m.id.clone()).collect();
            let image_ids: Vec<String> = list
                .iter()
                .filter(|m| m.is_image_capable)
                .map(|m| m.id.clone())
                .collect();
            println!(
                "ROUTER_MODELS: total={} models={:?} image_models={:?}",
                ids.len(),
                ids,
                image_ids
            );
            if let Some(first_img) = image_ids.into_iter().next() {
                discovered_image_model = Some(first_img);
                batch_mode = "auto";
            }
        }
    }

    let posts = if force {
        db::query!("SELECT * FROM blog_posts ORDER BY publish_date DESC")
            .select_as::<BlogPostRow>()
            .await?
    } else {
        db::query!("SELECT * FROM blog_posts WHERE image_key IS NULL ORDER BY publish_date DESC")
            .select_as::<BlogPostRow>()
            .await?
    };

    if posts.is_empty() {
        return Ok("DONE: 0 articles needed cover generation.".to_owned());
    }

    let mut done = 0usize;
    let mut raster_count = 0usize;
    let mut studio_count = 0usize;
    let mut failed = 0usize;

    for (idx, post) in posts.iter().enumerate() {
        let tags: Vec<String> = post
            .tags
            .as_array()
            .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default();

        match execute_blog_cover_generation(BlogCoverExecInput {
            by_key: &by_key,
            prefix: "ai-cover",
            actor_id: None,
            source: "cli-batch-cover",
            title: &post.title,
            slug: &post.slug,
            category: &post.category,
            description: &post.description,
            tags: &tags,
            custom_prompt: None,
            style: None,
            theme: if idx % 4 == 3 { "light" } else { "dark" },
            mode: batch_mode,
            model_override: discovered_image_model.as_deref(),
            upload_studio_svg: true,
        })
        .await
        {
            Ok(outcome) => {
                if let Some(ref key) = outcome.image_key {
                    let _ = apply_generated_cover_to_post(post.id, None, "cli", key, &outcome.image_alt, outcome.mode)
                        .await?;
                    done += 1;
                    if outcome.mode == "raster_ai" {
                        raster_count += 1;
                    } else {
                        studio_count += 1;
                    }
                    println!(
                        "[{}/{}] OK ({}) {} -> {}",
                        idx + 1,
                        posts.len(),
                        outcome.mode,
                        post.slug,
                        key
                    );
                } else {
                    failed += 1;
                }
            }
            Err((status, err)) => {
                failed += 1;
                eprintln!("[{}/{}] ERR ({status}) {}: {err}", idx + 1, posts.len(), post.slug);
            }
        }
    }

    Ok(format!(
        "DONE: generated {done}/{} covers (raster={raster_count}, studio={studio_count}, failed={failed})",
        posts.len()
    ))
}

fn pick_str(obj: &Map<String, Value>, key: &str, max_len: usize, field_errors: &mut Map<String, Value>) -> String {
    match obj.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.chars().count() > max_len {
                field_errors.insert(key.into(), json!([format!("Expected at most {max_len} characters")]));
                String::new()
            } else {
                trimmed.to_owned()
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected string"]));
            String::new()
        }
    }
}
