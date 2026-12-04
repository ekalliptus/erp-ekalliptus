use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::agent_storage::sign_download;
use super::portfolio::{PortfolioRow, format_public_portfolio_item, is_safe_portfolio_object_key};
use crate::actions::ai_provider::PORTFOLIO_CATEGORIES;
use crate::actions::rate_limit::{check_rate_limit, client_ip};
use crate::actions::web_fetch::is_kebab_slug;
use crate::models::print_device::parse_uuid;

#[laravel::query]
pub struct PublicPortfolioQuery {
    pub category: Option<String>,
    pub featured: Option<String>,
    pub limit: Option<String>,
}

async fn enforce_public_rate_limit(request: &Request) -> laravel::Result<Option<Response>> {
    let ip = client_ip(request);
    if !check_rate_limit(&format!("pub-portfolio:{ip}"), 120, 60_000).await? {
        return Ok(Some(
            (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "error": "Terlalu banyak permintaan. Coba lagi sebentar." })),
            )
                .into_response(),
        ));
    }
    Ok(None)
}

fn with_public_cache(mut response: Response, value: &'static str) -> Response {
    response.headers_mut().insert(
        "cache-control",
        value.parse().expect("valid public cache-control header"),
    );
    response
}

/// `GET /api/public/portfolio`: lists published portfolio items with public proxy media URLs.
pub async fn index(Query(query): Query<PublicPortfolioQuery>, request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_public_rate_limit(&request).await? {
        return Ok(limited);
    }

    let category_param = query
        .category
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "all".to_owned());
    let category_filter = if !category_param.is_empty() && category_param != "all" {
        if !PORTFOLIO_CATEGORIES.contains(&category_param.as_str()) {
            return Ok(with_public_cache(
                Json(json!({ "items": [] })).into_response(),
                "public, max-age=30, s-maxage=60",
            ));
        }
        Some(category_param.as_str())
    } else {
        None
    };

    let featured_only = query
        .featured
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("true"));
    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .map_or(50, |n| n.clamp(1, 50));

    let rows = db::query!(
        "SELECT *
         FROM portfolio_projects
         WHERE is_published = true
           AND ({category_filter}::text IS NULL OR category = {category_filter}::text)
           AND ({featured_only} = false OR is_featured = true)
         ORDER BY is_featured DESC, sort_order ASC, coalesce(published_at, created_at) DESC
         LIMIT {limit}"
    )
    .select_as::<PortfolioRow>()
    .await?;

    let items: Vec<Value> = rows
        .iter()
        .map(|row| format_public_portfolio_item(&request, row))
        .collect();

    Ok(with_public_cache(
        Json(json!({ "items": items })).into_response(),
        "public, max-age=30, s-maxage=60",
    ))
}

#[derive(db::FromRow)]
struct PublicMediaRow {
    cover_image_key: Option<String>,
    #[db(json)]
    gallery_image_keys: Value,
}

/// `GET /api/public/portfolio/media/{projectId}/{slot}`: 302 redirects to a short-lived signed storage URL.
pub async fn media(
    Params((project_id_raw, slot)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(limited) = enforce_public_rate_limit(&request).await? {
        return Ok(limited);
    }

    let Some(project_id) = parse_uuid(&project_id_raw) else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Media portofolio tidak ditemukan." })),
        )
            .into_response());
    };

    let Some(row) = db::query!(
        "SELECT cover_image_key, gallery_image_keys
         FROM portfolio_projects
         WHERE id = {project_id} AND is_published = true
         LIMIT 1"
    )
    .select_one_as::<PublicMediaRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Media portofolio tidak ditemukan." })),
        )
            .into_response());
    };

    let target_key: Option<String> = if slot == "cover" {
        row.cover_image_key
    } else if slot.len() == 1 && matches!(slot.as_bytes()[0], b'0'..=b'7') {
        let idx = (slot.as_bytes()[0] - b'0') as usize;
        row.gallery_image_keys
            .as_array()
            .and_then(|arr| arr.get(idx))
            .and_then(Value::as_str)
            .map(str::to_owned)
    } else {
        None
    };

    let Some(target_key) = target_key.filter(|k| is_safe_portfolio_object_key(k)) else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Media portofolio tidak tersedia." })),
        )
            .into_response());
    };

    let signed_url = sign_download(&target_key, 900).await?;
    let mut response = StatusCode::FOUND.into_response();
    response
        .headers_mut()
        .insert("location", signed_url.parse().expect("valid redirect location"));
    Ok(with_public_cache(response, "public, max-age=300, s-maxage=300"))
}

/// `GET /api/public/portfolio/{slug}`: returns a single published portfolio project by kebab-case slug.
pub async fn show(Params(slug_raw): Params<String>, request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_public_rate_limit(&request).await? {
        return Ok(limited);
    }

    let slug = slug_raw.trim().to_ascii_lowercase();
    if !is_kebab_slug(&slug) {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Project portofolio tidak ditemukan." })),
        )
            .into_response());
    }

    let Some(row) = db::query!(
        "SELECT *
         FROM portfolio_projects
         WHERE slug = {slug} AND is_published = true
         LIMIT 1"
    )
    .select_one_as::<PortfolioRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Project portofolio tidak ditemukan." })),
        )
            .into_response());
    };

    Ok(with_public_cache(
        Json(json!({ "item": format_public_portfolio_item(&request, &row) })).into_response(),
        "public, max-age=30, s-maxage=60",
    ))
}
