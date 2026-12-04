use std::collections::HashSet;

use base64::Engine;
use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use serde_json::{Map, Value, json};

use super::agent_storage::upload_and_sign_download;
use super::portfolio::{PortfolioRow, format_admin_portfolio_row, validate_portfolio_media_keys};
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::ai_provider::{
    PORTFOLIO_AVAILABILITY_STATUSES, PORTFOLIO_CATEGORIES, PORTFOLIO_OFFER_TYPES, PORTFOLIO_PRICE_TYPES,
};
use crate::actions::finance::unique_constraint_name;
use crate::actions::rate_limit::check_rate_limit;
use crate::actions::web_fetch::{
    CaptureVariantResult, DemoCaptureVariant, capture_demo_variant, fetch_public_webpage_context,
    fetch_safe_remote_image, is_kebab_slug, is_safe_https_url, slugify_portfolio_title, validate_public_capture_url,
};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

#[laravel::query]
pub struct PortfolioListQuery {
    pub status: Option<String>,
    pub category: Option<String>,
    pub q: Option<String>,
}

/// `GET /api/portfolio`: lists portfolio items filtered by status, category, and search text.
pub async fn index(Query(query): Query<PortfolioListQuery>) -> laravel::Result<Json<Value>> {
    let status_param = query
        .status
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "all".to_owned());
    let status_filter = match status_param.as_str() {
        "published" | "draft" => Some(status_param.as_str()),
        _ => None,
    };

    let category_param = query
        .category
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "all" && PORTFOLIO_CATEGORIES.contains(&s.as_str()));

    let q_pattern = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let category_ref = category_param.as_deref();
    let q_ref = q_pattern.as_deref();

    let rows = db::query!(
        "SELECT *
         FROM portfolio_projects
         WHERE ({status_filter}::text IS NULL
                OR ({status_filter}::text = 'published' AND is_published = true)
                OR ({status_filter}::text = 'draft' AND is_published = false))
           AND ({category_ref}::text IS NULL OR category = {category_ref}::text)
           AND ({q_ref}::text IS NULL
                OR title ILIKE {q_ref}::text
                OR slug ILIKE {q_ref}::text
                OR tagline ILIKE {q_ref}::text)
         ORDER BY is_featured DESC, sort_order ASC, updated_at DESC
         LIMIT 100"
    )
    .select_as::<PortfolioRow>()
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        items.push(format_admin_portfolio_row(row).await);
    }

    Ok(Json(json!({ "items": items })))
}

/// `POST /api/portfolio`: validates, normalizes pricing/slug, creates a project, and writes `audit_logs`.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreatePortfolioInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    if let Some(media_err) =
        validate_portfolio_media_keys(input.cover_image_key.as_deref(), Some(&input.gallery_image_keys))
    {
        return Ok(invalid(json!(media_err)));
    }

    let slug = input.slug.unwrap_or_else(|| slugify_portfolio_title(&input.title));
    if slug.len() < 2 {
        return Ok(invalid(json!(
            "Judul atau slug harus menghasilkan minimal 2 karakter alfanumerik."
        )));
    }

    let has_positive_price = input.price_amount.is_some_and(|p| p > 0);
    let normalized_price_type = if has_positive_price && input.price_type != "negotiable" {
        input.price_type.clone()
    } else {
        "negotiable".to_owned()
    };
    let normalized_price_amount = if has_positive_price && normalized_price_type != "negotiable" {
        input.price_amount
    } else {
        None
    };
    let normalized_original_amount = if has_positive_price && normalized_price_type != "negotiable" {
        input.original_price_amount
    } else {
        None
    };

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let now = laravel::now().timestamp();
    let published_at = input.is_published.then_some(now);
    let gallery_keys_json = json!(input.gallery_image_keys);
    let gallery_urls_json = json!(input.gallery_image_urls);
    let tech_stack_json = json!(input.tech_stack);
    let highlights_json = json!(input.highlights);

    let outcome = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "INSERT INTO portfolio_projects (
                slug, title, tagline, summary, category, offer_type, availability_status,
                price_type, price_amount, original_price_amount, client_name, delivery_estimate,
                demo_url, cover_image_key, cover_image_url, gallery_image_keys, gallery_image_urls,
                tech_stack, highlights, whatsapp_prefill, is_featured, is_published, sort_order,
                published_at, created_by, updated_by, created_at, updated_at
             ) VALUES (
                {slug}, {input.title}, {input.tagline}, {input.summary}, {input.category},
                {input.offer_type}, {input.availability_status}, {normalized_price_type},
                {normalized_price_amount}, {normalized_original_amount}, {input.client_name},
                {input.delivery_estimate}, {input.demo_url}, {input.cover_image_key},
                {input.cover_image_url}, {gallery_keys_json}, {gallery_urls_json},
                {tech_stack_json}, {highlights_json}, {input.whatsapp_prefill},
                {input.is_featured}, {input.is_published}, {input.sort_order},
                {published_at}, {actor_id}, {actor_id}, {now}, {now}
             ) RETURNING *"
        )
        .insert_returning_as::<PortfolioRow>()
        .await?
        .expect("inserted portfolio row must be returned");

        let entity_id = row.id.to_string();
        let after_data = row.to_db_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor_id}, {platform}, 'portfolio', 'create_portfolio_project', {entity_id}, {after_data})"
        )
        .insert()
        .await?;

        Ok(row)
    })
    .await;

    let created = match outcome {
        Ok(row) => row,
        Err(error) if is_unique_violation(&error) => {
            return Ok((
                StatusCode::CONFLICT,
                Json(json!({ "error": "Slug portofolio sudah digunakan oleh project lain." })),
            )
                .into_response());
        }
        Err(error) => return Err(error),
    };

    let item = format_admin_portfolio_row(&created).await;
    Ok((StatusCode::CREATED, Json(json!({ "item": item }))).into_response())
}

/// `POST /api/portfolio/capture-demo`: captures desktop/mobile screenshots + optional subpage/OG image via SSRF-safe providers.
pub async fn capture_demo(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let can_capture = user.permissions.contains("portfolio:create") || user.permissions.contains("portfolio:update");
    if !can_capture {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "Forbidden: Anda tidak memiliki izin membuat media portofolio."
            })),
        )
            .into_response());
    }

    if !check_rate_limit(&format!("portfolio-capture:{}", user.employee.id), 12, 60_000).await? {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "error": "Terlalu banyak permintaan capture. Coba lagi sebentar."
            })),
        )
            .into_response());
    }

    let input = match CaptureDemoInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    let validation = match validate_public_capture_url(&input.demo_url).await {
        Ok(v) => v,
        Err(msg) => return Ok(invalid(json!(msg))),
    };

    let want_desktop = input.variants.contains(&DemoCaptureVariant::Desktop);
    let want_mobile = input.variants.contains(&DemoCaptureVariant::Mobile);
    let want_gallery_extras = want_mobile && (input.include_subpage || input.include_og_image);

    let webpage = if want_gallery_extras {
        fetch_public_webpage_context(&validation.url).await
    } else {
        None
    };

    let subpage_target_url = if want_mobile && input.include_subpage {
        webpage.as_ref().and_then(|w| w.subpage_urls.first().cloned())
    } else {
        None
    };
    let og_image_target_url = if want_mobile && input.include_og_image {
        webpage.as_ref().and_then(|w| w.og_image_url.clone())
    } else {
        None
    };

    let (desktop_res, mobile_res, subpage_res, og_image_res) = tokio::join!(
        async {
            if want_desktop {
                Some(capture_demo_variant(&validation.url, DemoCaptureVariant::Desktop).await)
            } else {
                None
            }
        },
        async {
            if want_mobile {
                Some(capture_demo_variant(&validation.url, DemoCaptureVariant::Mobile).await)
            } else {
                None
            }
        },
        async {
            if let Some(sub_url) = subpage_target_url.as_deref() {
                Some(capture_demo_variant(sub_url, DemoCaptureVariant::Desktop).await)
            } else {
                None
            }
        },
        async {
            if let Some(og_url) = og_image_target_url.as_deref() {
                Some(fetch_safe_remote_image(og_url).await)
            } else {
                None
            }
        },
    );

    let emp_id = user.employee.id;
    let desktop_out = persist_capture_to_storage(emp_id, desktop_res, "demo-desktop", None).await?;
    let subpage_out =
        persist_capture_to_storage(emp_id, subpage_res, "demo-subpage", subpage_target_url.as_deref()).await?;
    let og_image_out =
        persist_capture_to_storage(emp_id, og_image_res, "demo-og", og_image_target_url.as_deref()).await?;

    let mobile_out = match mobile_res {
        None => Value::Null,
        Some(CaptureVariantResult::Err { reason }) => json!({ "ok": false, "reason": reason }),
        Some(CaptureVariantResult::Ok { bytes, mime, provider }) => {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            json!({
                "ok": true,
                "data_url": format!("data:{};base64,{b64}", mime.as_str()),
                "mime": mime.as_str(),
                "provider": provider.as_str(),
                "bytes": bytes.len(),
            })
        }
    };

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let entity_id = desktop_out
        .get("object_key")
        .and_then(Value::as_str)
        .unwrap_or(&validation.url);
    let after_data = json!({
        "demo_url": validation.url,
        "hostname": validation.hostname,
        "desktop_ok": desktop_out["ok"].as_bool().unwrap_or(false),
        "desktop_provider": desktop_out.get("provider").cloned().unwrap_or(Value::Null),
        "desktop_reason": desktop_out.get("reason").cloned().unwrap_or(Value::Null),
        "mobile_ok": mobile_out["ok"].as_bool().unwrap_or(false),
        "mobile_provider": mobile_out.get("provider").cloned().unwrap_or(Value::Null),
        "mobile_reason": mobile_out.get("reason").cloned().unwrap_or(Value::Null),
        "subpage_ok": subpage_out["ok"].as_bool().unwrap_or(false),
        "subpage_url": subpage_target_url,
        "og_image_ok": og_image_out["ok"].as_bool().unwrap_or(false),
        "og_image_url": og_image_target_url,
    });
    db::query!(
        "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
         VALUES ({actor_id}, {platform}, 'portfolio', 'capture_portfolio_demo', {entity_id}, {after_data})"
    )
    .insert()
    .await?;

    Ok(Json(json!({
        "demo_url": validation.url,
        "hostname": validation.hostname,
        "desktop": desktop_out,
        "mobile": mobile_out,
        "subpage": subpage_out,
        "og_image": og_image_out,
    }))
    .into_response())
}

async fn persist_capture_to_storage(
    employee_id: laravel::str::Uuid,
    result: Option<CaptureVariantResult>,
    suffix: &str,
    source_url: Option<&str>,
) -> laravel::Result<Value> {
    let Some(result) = result else {
        return Ok(Value::Null);
    };
    let CaptureVariantResult::Ok { bytes, mime, provider } = result else {
        let CaptureVariantResult::Err { reason } = result else {
            unreachable!();
        };
        return Ok(json!({ "ok": false, "reason": reason }));
    };

    let ts_ms = laravel::now().timestamp().as_millisecond();
    let full_uuid = laravel::str::uuid().to_string();
    let short_uuid = &full_uuid[..8];
    let key = format!("portfolio/{employee_id}/{ts_ms}-{short_uuid}-{suffix}.{}", mime.ext());
    let byte_len = bytes.len();
    let preview_url = upload_and_sign_download(&key, bytes, mime.as_str(), 3600).await?;

    let mut obj = Map::new();
    obj.insert("ok".to_owned(), json!(true));
    obj.insert("object_key".to_owned(), json!(key));
    obj.insert("preview_url".to_owned(), json!(preview_url));
    obj.insert("provider".to_owned(), json!(provider.as_str()));
    obj.insert("bytes".to_owned(), json!(byte_len));
    if let Some(src) = source_url {
        obj.insert("source_url".to_owned(), json!(src));
    }
    Ok(Value::Object(obj))
}

/// `PATCH /api/portfolio/{id}`: partially updates a project, preserves omitted fields, clears explicit nulls, and audits.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(project_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("ID portofolio tidak valid.")));
    };

    let input = match UpdatePortfolioInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    if let Some(media_err) = validate_portfolio_media_keys(
        input.cover_image_key.as_ref().and_then(|o| o.as_deref()),
        input.gallery_image_keys.as_deref(),
    ) {
        return Ok(invalid(json!(media_err)));
    }

    let Some(target) = db::query!("SELECT * FROM portfolio_projects WHERE id = {project_id} LIMIT 1")
        .select_one_as::<PortfolioRow>()
        .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Project portofolio tidak ditemukan." })),
        )
            .into_response());
    };

    let next_price_type_raw = input.price_type.as_deref().unwrap_or(&target.price_type);
    let next_price_amount_raw = match input.price_amount {
        Some(opt) => opt,
        None => target.price_amount,
    };
    let has_positive_price = next_price_amount_raw.is_some_and(|p| p > 0);
    let normalized_price_type = if has_positive_price && next_price_type_raw != "negotiable" {
        next_price_type_raw.to_owned()
    } else {
        "negotiable".to_owned()
    };
    let normalized_price_amount = if has_positive_price && normalized_price_type != "negotiable" {
        next_price_amount_raw
    } else {
        None
    };

    let (next_price_type, next_price_amount, next_original_price_amount) =
        if input.price_type.is_some() || input.price_amount.is_some() {
            let orig = if normalized_price_amount.is_none() {
                None
            } else {
                match input.original_price_amount {
                    Some(opt) => opt,
                    None => target.original_price_amount,
                }
            };
            (normalized_price_type, normalized_price_amount, orig)
        } else {
            let orig = match input.original_price_amount {
                Some(opt) => opt,
                None => target.original_price_amount,
            };
            (target.price_type.clone(), target.price_amount, orig)
        };

    let now = laravel::now().timestamp();
    let next_published = input.is_published.unwrap_or(target.is_published);
    let next_published_at = if next_published {
        target.published_at.or(Some(now))
    } else {
        None
    };

    let next_title = input.title.unwrap_or_else(|| target.title.clone());
    let next_slug = input.slug.unwrap_or_else(|| target.slug.clone());
    let next_tagline = input.tagline.unwrap_or_else(|| target.tagline.clone());
    let next_summary = input.summary.unwrap_or_else(|| target.summary.clone());
    let next_category = input.category.unwrap_or_else(|| target.category.clone());
    let next_offer_type = input.offer_type.unwrap_or_else(|| target.offer_type.clone());
    let next_availability_status = input
        .availability_status
        .unwrap_or_else(|| target.availability_status.clone());
    let next_client_name = input.client_name.unwrap_or_else(|| target.client_name.clone());
    let next_delivery_estimate = input
        .delivery_estimate
        .unwrap_or_else(|| target.delivery_estimate.clone());
    let next_demo_url = input.demo_url.unwrap_or_else(|| target.demo_url.clone());
    let next_cover_key = input.cover_image_key.unwrap_or_else(|| target.cover_image_key.clone());
    let next_cover_url = input.cover_image_url.unwrap_or_else(|| target.cover_image_url.clone());
    let next_gallery_keys = input
        .gallery_image_keys
        .map(|v| json!(v))
        .unwrap_or_else(|| target.gallery_image_keys.clone());
    let next_gallery_urls = input
        .gallery_image_urls
        .map(|v| json!(v))
        .unwrap_or_else(|| target.gallery_image_urls.clone());
    let next_tech_stack = input
        .tech_stack
        .map(|v| json!(v))
        .unwrap_or_else(|| target.tech_stack.clone());
    let next_highlights = input
        .highlights
        .map(|v| json!(v))
        .unwrap_or_else(|| target.highlights.clone());
    let next_whatsapp_prefill = input
        .whatsapp_prefill
        .unwrap_or_else(|| target.whatsapp_prefill.clone());
    let next_is_featured = input.is_featured.unwrap_or(target.is_featured);
    let next_sort_order = input.sort_order.unwrap_or(target.sort_order);

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let before_data = target.to_db_json();

    let outcome = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "UPDATE portfolio_projects
             SET slug = {next_slug},
                 title = {next_title},
                 tagline = {next_tagline},
                 summary = {next_summary},
                 category = {next_category},
                 offer_type = {next_offer_type},
                 availability_status = {next_availability_status},
                 price_type = {next_price_type},
                 price_amount = {next_price_amount},
                 original_price_amount = {next_original_price_amount},
                 client_name = {next_client_name},
                 delivery_estimate = {next_delivery_estimate},
                 demo_url = {next_demo_url},
                 cover_image_key = {next_cover_key},
                 cover_image_url = {next_cover_url},
                 gallery_image_keys = {next_gallery_keys},
                 gallery_image_urls = {next_gallery_urls},
                 tech_stack = {next_tech_stack},
                 highlights = {next_highlights},
                 whatsapp_prefill = {next_whatsapp_prefill},
                 is_featured = {next_is_featured},
                 is_published = {next_published},
                 sort_order = {next_sort_order},
                 published_at = {next_published_at},
                 updated_by = {actor_id},
                 updated_at = {now}
             WHERE id = {project_id}
             RETURNING *"
        )
        .update_returning_as::<PortfolioRow>()
        .await?
        .expect("updated portfolio row must be returned");

        let after_data = row.to_db_json();
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor_id}, {platform}, 'portfolio', 'update_portfolio_project', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        Ok(row)
    })
    .await;

    let updated = match outcome {
        Ok(row) => row,
        Err(error) if is_unique_violation(&error) => {
            return Ok((
                StatusCode::CONFLICT,
                Json(json!({ "error": "Slug portofolio sudah digunakan oleh project lain." })),
            )
                .into_response());
        }
        Err(error) => return Err(error),
    };

    let item = format_admin_portfolio_row(&updated).await;
    Ok(Json(json!({ "item": item })).into_response())
}

/// `DELETE /api/portfolio/{id}`: deletes a portfolio project and records an audit snapshot.
pub async fn destroy(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(project_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("ID portofolio tidak valid.")));
    };

    let Some(target) = db::query!("SELECT * FROM portfolio_projects WHERE id = {project_id} LIMIT 1")
        .select_one_as::<PortfolioRow>()
        .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Project portofolio tidak ditemukan." })),
        )
            .into_response());
    };

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let before_data = target.to_db_json();

    db::transaction(async |tx| {
        db::query!(tx, "DELETE FROM portfolio_projects WHERE id = {project_id}")
            .delete()
            .await?;

        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor_id}, {platform}, 'portfolio', 'delete_portfolio_project', {id}, {before_data}, NULL)"
        )
        .insert()
        .await?;

        Ok(())
    })
    .await?;

    Ok(Json(json!({ "ok": true, "id": id })).into_response())
}

fn is_unique_violation(error: &laravel::Error) -> bool {
    unique_constraint_name(error).is_some()
        || error
            .to_string()
            .contains("duplicate key value violates unique constraint")
}

struct CreatePortfolioInput {
    title: String,
    slug: Option<String>,
    tagline: String,
    summary: String,
    category: String,
    offer_type: String,
    availability_status: String,
    price_type: String,
    price_amount: Option<i64>,
    original_price_amount: Option<i64>,
    client_name: Option<String>,
    delivery_estimate: Option<String>,
    demo_url: Option<String>,
    cover_image_key: Option<String>,
    cover_image_url: Option<String>,
    gallery_image_keys: Vec<String>,
    gallery_image_urls: Vec<String>,
    tech_stack: Vec<String>,
    highlights: Vec<String>,
    whatsapp_prefill: Option<String>,
    is_featured: bool,
    is_published: bool,
    sort_order: i32,
}

impl CreatePortfolioInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let title = parse_req_str(obj, "title", 3, 140, &mut field_errors);
        let slug = parse_opt_slug(obj, &mut field_errors);
        let tagline = parse_default_str(obj, "tagline", "", 220, &mut field_errors);
        let summary = parse_default_str(obj, "summary", "", 5000, &mut field_errors);
        let category = parse_default_enum(obj, "category", &PORTFOLIO_CATEGORIES, "website", &mut field_errors);
        let offer_type = parse_default_enum(obj, "offer_type", &PORTFOLIO_OFFER_TYPES, "hybrid", &mut field_errors);
        let availability_status = parse_default_enum(
            obj,
            "availability_status",
            &PORTFOLIO_AVAILABILITY_STATUSES,
            "available",
            &mut field_errors,
        );
        let price_type = parse_default_enum(
            obj,
            "price_type",
            &PORTFOLIO_PRICE_TYPES,
            "negotiable",
            &mut field_errors,
        );
        let price_amount = parse_opt_nullable_nonneg_i64(obj, "price_amount", &mut field_errors).flatten();
        let original_price_amount =
            parse_opt_nullable_nonneg_i64(obj, "original_price_amount", &mut field_errors).flatten();
        let client_name = parse_opt_nullable_str(obj, "client_name", 0, 120, &mut field_errors).flatten();
        let delivery_estimate = parse_opt_nullable_str(obj, "delivery_estimate", 0, 80, &mut field_errors).flatten();
        let demo_url = parse_opt_nullable_https_url(obj, "demo_url", &mut field_errors).flatten();
        let cover_image_key = parse_opt_nullable_str(obj, "cover_image_key", 3, 255, &mut field_errors).flatten();
        let cover_image_url = parse_opt_nullable_https_url(obj, "cover_image_url", &mut field_errors).flatten();
        let gallery_image_keys =
            parse_opt_str_array(obj, "gallery_image_keys", 3, 255, 8, false, &mut field_errors).unwrap_or_default();
        let gallery_image_urls =
            parse_opt_str_array(obj, "gallery_image_urls", 1, 500, 8, true, &mut field_errors).unwrap_or_default();
        let tech_stack =
            parse_opt_str_array(obj, "tech_stack", 1, 40, 16, false, &mut field_errors).unwrap_or_default();
        let highlights =
            parse_opt_str_array(obj, "highlights", 1, 200, 16, false, &mut field_errors).unwrap_or_default();
        let whatsapp_prefill = parse_opt_nullable_str(obj, "whatsapp_prefill", 0, 300, &mut field_errors).flatten();
        let is_featured = parse_default_bool(obj, "is_featured", false, &mut field_errors);
        let is_published = parse_default_bool(obj, "is_published", false, &mut field_errors);
        let sort_order = parse_default_i32_range(obj, "sort_order", 0, -999, 9999, &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            title: title.expect("validated"),
            slug,
            tagline,
            summary,
            category,
            offer_type,
            availability_status,
            price_type,
            price_amount,
            original_price_amount,
            client_name,
            delivery_estimate,
            demo_url,
            cover_image_key,
            cover_image_url,
            gallery_image_keys,
            gallery_image_urls,
            tech_stack,
            highlights,
            whatsapp_prefill,
            is_featured,
            is_published,
            sort_order,
        })
    }
}

struct UpdatePortfolioInput {
    title: Option<String>,
    slug: Option<String>,
    tagline: Option<String>,
    summary: Option<String>,
    category: Option<String>,
    offer_type: Option<String>,
    availability_status: Option<String>,
    price_type: Option<String>,
    price_amount: Option<Option<i64>>,
    original_price_amount: Option<Option<i64>>,
    client_name: Option<Option<String>>,
    delivery_estimate: Option<Option<String>>,
    demo_url: Option<Option<String>>,
    cover_image_key: Option<Option<String>>,
    cover_image_url: Option<Option<String>>,
    gallery_image_keys: Option<Vec<String>>,
    gallery_image_urls: Option<Vec<String>>,
    tech_stack: Option<Vec<String>>,
    highlights: Option<Vec<String>>,
    whatsapp_prefill: Option<Option<String>>,
    is_featured: Option<bool>,
    is_published: Option<bool>,
    sort_order: Option<i32>,
}

impl UpdatePortfolioInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let mut any_present = false;
        let has = |k: &str| obj.get(k).is_some_and(|v| !v.is_null());

        let title = if let Some(val) = obj.get("title") {
            any_present = true;
            parse_val_str(val, "title", 3, 140, &mut field_errors)
        } else {
            None
        };
        let slug = if has("slug") {
            any_present = true;
            parse_opt_slug(obj, &mut field_errors)
        } else {
            None
        };
        let tagline = if has("tagline") {
            any_present = true;
            parse_val_str(obj.get("tagline").unwrap(), "tagline", 0, 220, &mut field_errors)
        } else {
            None
        };
        let summary = if has("summary") {
            any_present = true;
            parse_val_str(obj.get("summary").unwrap(), "summary", 0, 5000, &mut field_errors)
        } else {
            None
        };
        let category = if obj.contains_key("category") {
            any_present = true;
            parse_opt_enum(obj, "category", &PORTFOLIO_CATEGORIES, &mut field_errors)
        } else {
            None
        };
        let offer_type = if obj.contains_key("offer_type") {
            any_present = true;
            parse_opt_enum(obj, "offer_type", &PORTFOLIO_OFFER_TYPES, &mut field_errors)
        } else {
            None
        };
        let availability_status = if obj.contains_key("availability_status") {
            any_present = true;
            parse_opt_enum(
                obj,
                "availability_status",
                &PORTFOLIO_AVAILABILITY_STATUSES,
                &mut field_errors,
            )
        } else {
            None
        };
        let price_type = if obj.contains_key("price_type") {
            any_present = true;
            parse_opt_enum(obj, "price_type", &PORTFOLIO_PRICE_TYPES, &mut field_errors)
        } else {
            None
        };

        let price_amount = if obj.contains_key("price_amount") {
            any_present = true;
            parse_opt_nullable_nonneg_i64(obj, "price_amount", &mut field_errors)
        } else {
            None
        };
        let original_price_amount = if obj.contains_key("original_price_amount") {
            any_present = true;
            parse_opt_nullable_nonneg_i64(obj, "original_price_amount", &mut field_errors)
        } else {
            None
        };
        let client_name = if obj.contains_key("client_name") {
            any_present = true;
            parse_opt_nullable_str(obj, "client_name", 0, 120, &mut field_errors)
        } else {
            None
        };
        let delivery_estimate = if obj.contains_key("delivery_estimate") {
            any_present = true;
            parse_opt_nullable_str(obj, "delivery_estimate", 0, 80, &mut field_errors)
        } else {
            None
        };
        let demo_url = if obj.contains_key("demo_url") {
            any_present = true;
            parse_opt_nullable_https_url(obj, "demo_url", &mut field_errors)
        } else {
            None
        };
        let cover_image_key = if obj.contains_key("cover_image_key") {
            any_present = true;
            parse_opt_nullable_str(obj, "cover_image_key", 3, 255, &mut field_errors)
        } else {
            None
        };
        let cover_image_url = if obj.contains_key("cover_image_url") {
            any_present = true;
            parse_opt_nullable_https_url(obj, "cover_image_url", &mut field_errors)
        } else {
            None
        };
        let gallery_image_keys = if obj.contains_key("gallery_image_keys") {
            any_present = true;
            parse_opt_str_array(obj, "gallery_image_keys", 3, 255, 8, false, &mut field_errors)
        } else {
            None
        };
        let gallery_image_urls = if obj.contains_key("gallery_image_urls") {
            any_present = true;
            parse_opt_str_array(obj, "gallery_image_urls", 1, 500, 8, true, &mut field_errors)
        } else {
            None
        };
        let tech_stack = if obj.contains_key("tech_stack") {
            any_present = true;
            parse_opt_str_array(obj, "tech_stack", 1, 40, 16, false, &mut field_errors)
        } else {
            None
        };
        let highlights = if obj.contains_key("highlights") {
            any_present = true;
            parse_opt_str_array(obj, "highlights", 1, 200, 16, false, &mut field_errors)
        } else {
            None
        };
        let whatsapp_prefill = if obj.contains_key("whatsapp_prefill") {
            any_present = true;
            parse_opt_nullable_str(obj, "whatsapp_prefill", 0, 300, &mut field_errors)
        } else {
            None
        };
        let is_featured = if obj.contains_key("is_featured") {
            any_present = true;
            parse_opt_bool_Strict(obj, "is_featured", &mut field_errors)
        } else {
            None
        };
        let is_published = if obj.contains_key("is_published") {
            any_present = true;
            parse_opt_bool_Strict(obj, "is_published", &mut field_errors)
        } else {
            None
        };
        let sort_order = if obj.contains_key("sort_order") {
            any_present = true;
            parse_opt_i32_strict(obj, "sort_order", -999, 9999, &mut field_errors)
        } else {
            None
        };

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }
        if !any_present {
            return Err(json!({
                "formErrors": ["Minimal satu field portofolio harus diperbarui."],
                "fieldErrors": {}
            }));
        }

        Ok(Self {
            title,
            slug,
            tagline,
            summary,
            category,
            offer_type,
            availability_status,
            price_type,
            price_amount,
            original_price_amount,
            client_name,
            delivery_estimate,
            demo_url,
            cover_image_key,
            cover_image_url,
            gallery_image_keys,
            gallery_image_urls,
            tech_stack,
            highlights,
            whatsapp_prefill,
            is_featured,
            is_published,
            sort_order,
        })
    }
}

struct CaptureDemoInput {
    demo_url: String,
    variants: Vec<DemoCaptureVariant>,
    include_subpage: bool,
    include_og_image: bool,
}

impl CaptureDemoInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let demo_url = match obj.get("demo_url").and_then(Value::as_str) {
            Some(s) => {
                let trimmed = s.trim();
                if trimmed.chars().count() <= 500 && is_safe_https_url(trimmed) {
                    Some(trimmed.to_owned())
                } else {
                    field_errors.insert("demo_url".into(), json!(["URL harus memakai https:// yang valid."]));
                    None
                }
            }
            None => {
                field_errors.insert("demo_url".into(), json!(["URL harus memakai https:// yang valid."]));
                None
            }
        };

        let variants = match obj.get("variants") {
            None => vec![DemoCaptureVariant::Desktop, DemoCaptureVariant::Mobile],
            Some(Value::Array(arr)) if !arr.is_empty() && arr.len() <= 2 => {
                let mut seen = HashSet::new();
                let mut out = Vec::new();
                let mut ok = true;
                for item in arr {
                    match item.as_str() {
                        Some("desktop") => {
                            if seen.insert("desktop") {
                                out.push(DemoCaptureVariant::Desktop);
                            }
                        }
                        Some("mobile") => {
                            if seen.insert("mobile") {
                                out.push(DemoCaptureVariant::Mobile);
                            }
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok {
                    field_errors.insert("variants".into(), json!(["Expected array of 'desktop' or 'mobile'"]));
                    Vec::new()
                } else {
                    out
                }
            }
            Some(_) => {
                field_errors.insert("variants".into(), json!(["Expected 1 to 2 capture variants"]));
                Vec::new()
            }
        };

        let include_subpage = parse_default_bool(obj, "include_subpage", true, &mut field_errors);
        let include_og_image = parse_default_bool(obj, "include_og_image", true, &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            demo_url: demo_url.expect("validated"),
            variants,
            include_subpage,
            include_og_image,
        })
    }
}

fn parse_req_str(
    obj: &Map<String, Value>,
    key: &str,
    min_len: usize,
    max_len: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    match obj.get(key) {
        Some(val) => parse_val_str(val, key, min_len, max_len, field_errors),
        None => {
            field_errors.insert(key.into(), json!([format!("Expected string ({min_len}..={max_len})")]));
            None
        }
    }
}

fn parse_val_str(
    val: &Value,
    key: &str,
    min_len: usize,
    max_len: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<String> {
    let Some(s) = val.as_str() else {
        field_errors.insert(key.into(), json!(["Expected string"]));
        return None;
    };
    let trimmed = s.trim();
    let count = trimmed.chars().count();
    if count < min_len || count > max_len {
        field_errors.insert(
            key.into(),
            json!([format!("Expected string with {min_len}..={max_len} characters")]),
        );
        return None;
    }
    Some(trimmed.to_owned())
}

fn parse_opt_slug(obj: &Map<String, Value>, field_errors: &mut Map<String, Value>) -> Option<String> {
    let val = obj.get("slug")?;
    let Some(raw) = val.as_str() else {
        field_errors.insert("slug".into(), json!(["Expected string"]));
        return None;
    };
    let norm = raw.trim().to_ascii_lowercase();
    let len = norm.chars().count();
    if !(2..=96).contains(&len) || !is_kebab_slug(&norm) {
        field_errors.insert(
            "slug".into(),
            json!(["Slug hanya boleh huruf kecil, angka, dan tanda hubung."]),
        );
        return None;
    }
    Some(norm)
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
        Some(val) => parse_val_str(val, key, 0, max_len, field_errors).unwrap_or_else(|| default.to_owned()),
    }
}

fn parse_default_enum(
    obj: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
    default: &str,
    field_errors: &mut Map<String, Value>,
) -> String {
    match obj.get(key) {
        None => default.to_owned(),
        Some(_) => parse_opt_enum(obj, key, allowed, field_errors).unwrap_or_else(|| default.to_owned()),
    }
}

fn parse_opt_enum(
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

fn parse_opt_nullable_str(
    obj: &Map<String, Value>,
    key: &str,
    min_len: usize,
    max_len: usize,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(val) => Some(parse_val_str(val, key, min_len, max_len, field_errors)),
    }
}

fn parse_opt_nullable_https_url(
    obj: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.chars().count() <= 500 && is_safe_https_url(trimmed) {
                Some(Some(trimmed.to_owned()))
            } else {
                field_errors.insert(key.into(), json!(["URL harus memakai https:// yang valid."]));
                Some(None)
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["URL harus memakai https:// yang valid."]));
            Some(None)
        }
    }
}

fn parse_opt_nullable_nonneg_i64(
    obj: &Map<String, Value>,
    key: &str,
    field_errors: &mut Map<String, Value>,
) -> Option<Option<i64>> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Number(n)) if n.as_i64().is_some_and(|v| v >= 0) => Some(Some(n.as_i64().unwrap())),
        Some(Value::String(s)) if !s.trim().is_empty() && s.trim().bytes().all(|b| b.is_ascii_digit()) => {
            match s.trim().parse::<i64>() {
                Ok(v) if v >= 0 => Some(Some(v)),
                _ => {
                    field_errors.insert(key.into(), json!(["Expected non-negative integer"]));
                    Some(None)
                }
            }
        }
        Some(_) => {
            field_errors.insert(key.into(), json!(["Expected non-negative integer"]));
            Some(None)
        }
    }
}

fn parse_opt_str_array(
    obj: &Map<String, Value>,
    key: &str,
    min_item_len: usize,
    max_item_len: usize,
    max_items: usize,
    require_https_url: bool,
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
        if len < min_item_len || len > max_item_len || (require_https_url && !is_safe_https_url(trimmed)) {
            let msg = if require_https_url {
                "URL harus memakai https:// yang valid.".to_owned()
            } else {
                format!("Each item must be {min_item_len}..={max_item_len} characters")
            };
            field_errors.insert(key.into(), json!([msg]));
            return None;
        }
        out.push(trimmed.to_owned());
    }
    Some(out)
}

fn parse_default_bool(
    obj: &Map<String, Value>,
    key: &str,
    default: bool,
    field_errors: &mut Map<String, Value>,
) -> bool {
    match obj.get(key) {
        None => default,
        Some(_) => parse_opt_bool_strict(obj, key, field_errors).unwrap_or(default),
    }
}

#[allow(non_snake_case)]
fn parse_opt_bool_Strict(obj: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<bool> {
    parse_opt_bool_strict(obj, key, field_errors)
}

fn parse_opt_bool_strict(obj: &Map<String, Value>, key: &str, field_errors: &mut Map<String, Value>) -> Option<bool> {
    match obj.get(key).and_then(Value::as_bool) {
        Some(b) => Some(b),
        None => {
            field_errors.insert(key.into(), json!(["Expected boolean"]));
            None
        }
    }
}

fn parse_default_i32_range(
    obj: &Map<String, Value>,
    key: &str,
    default: i32,
    min: i64,
    max: i64,
    field_errors: &mut Map<String, Value>,
) -> i32 {
    match obj.get(key) {
        None => default,
        Some(_) => parse_opt_i32_strict(obj, key, min, max, field_errors).unwrap_or(default),
    }
}

fn parse_opt_i32_strict(
    obj: &Map<String, Value>,
    key: &str,
    min: i64,
    max: i64,
    field_errors: &mut Map<String, Value>,
) -> Option<i32> {
    match obj.get(key).and_then(Value::as_i64) {
        Some(v) if (min..=max).contains(&v) => Some(v as i32),
        _ => {
            field_errors.insert(key.into(), json!([format!("Expected integer from {min} to {max}")]));
            None
        }
    }
}
