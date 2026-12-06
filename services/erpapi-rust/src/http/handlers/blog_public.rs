use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::agent_storage::sign_download;
use super::blog::{BlogPostRow, format_public_blog_post, is_safe_blog_object_key};
use crate::actions::rate_limit::{check_rate_limit, client_ip};
use crate::models::print_device::parse_uuid;

#[laravel::query]
pub struct PublicBlogQuery {
    pub locale: Option<String>,
    pub limit: Option<String>,
    pub include_body: Option<String>,
    pub tag: Option<String>,
    pub category: Option<String>,
}

#[laravel::query]
pub struct PublicBlogShowQuery {
    pub locale: Option<String>,
}

async fn enforce_public_rate_limit(request: &Request) -> laravel::Result<Option<Response>> {
    let ip = client_ip(request);
    if !check_rate_limit(&format!("pub-blog:{ip}"), 120, 60_000).await? {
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

fn normalize_locale(raw: Option<&str>) -> &str {
    match raw.map(str::trim) {
        Some("en") => "en",
        _ => "id",
    }
}

/// `GET /api/public/blog`: lists published, indexable blog articles with optional category/tag/limit filters.
pub async fn index(Query(query): Query<PublicBlogQuery>, request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_public_rate_limit(&request).await? {
        return Ok(limited);
    }

    let locale = normalize_locale(query.locale.as_deref());
    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .map_or(100, |n| n.clamp(1, 100));
    let include_body = query
        .include_body
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("true"));
    let category_filter = query.category.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let tag_filter = query.tag.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let rows = db::query!(
        "SELECT *
         FROM blog_posts
         WHERE status = 'published'
           AND seo_noindex = false
           AND locale = {locale}
           AND ({category_filter}::text IS NULL OR lower(category) = lower({category_filter}::text))
           AND ({tag_filter}::text IS NULL OR EXISTS (
                SELECT 1
                FROM jsonb_array_elements_text(tags) AS t(val)
                WHERE lower(t.val) = lower({tag_filter}::text)
           ))
         ORDER BY publish_date DESC, created_at DESC
         LIMIT {limit}"
    )
    .select_as::<BlogPostRow>()
    .await?;

    let items: Vec<Value> = rows
        .iter()
        .map(|row| format_public_blog_post(&request, row, include_body))
        .collect();

    Ok(with_public_cache(
        Json(json!({ "items": items })).into_response(),
        "public, max-age=30, s-maxage=60",
    ))
}

#[derive(db::FromRow)]
struct PublicBlogMediaRow {
    image_key: Option<String>,
}

/// `GET /api/public/blog/media/{postId}`: 302 redirects to a short-lived signed storage URL for published articles.
pub async fn media(Params(post_id_raw): Params<String>, request: Request) -> laravel::Result<Response> {
    if let Some(limited) = enforce_public_rate_limit(&request).await? {
        return Ok(limited);
    }

    let Some(post_id) = parse_uuid(&post_id_raw) else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Media artikel tidak ditemukan." })),
        )
            .into_response());
    };

    let Some(row) = db::query!(
        "SELECT image_key
         FROM blog_posts
         WHERE id = {post_id} AND status = 'published'
         LIMIT 1"
    )
    .select_one_as::<PublicBlogMediaRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Media artikel tidak ditemukan." })),
        )
            .into_response());
    };

    let Some(key) = row.image_key.filter(|k| is_safe_blog_object_key(k)) else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Media artikel tidak tersedia." })),
        )
            .into_response());
    };

    let signed_url = sign_download(&key, 900).await?;
    let mut response = StatusCode::FOUND.into_response();
    response
        .headers_mut()
        .insert("location", signed_url.parse().expect("valid signed download URL"));
    response.headers_mut().insert(
        "cache-control",
        "public, max-age=300".parse().expect("valid media cache header"),
    );
    Ok(response)
}

/// `GET /api/public/blog/{slug}`: returns a single published article with full `body_html` by slug and locale.
pub async fn show(
    Params(slug_raw): Params<String>,
    Query(query): Query<PublicBlogShowQuery>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(limited) = enforce_public_rate_limit(&request).await? {
        return Ok(limited);
    }

    let slug = slug_raw.trim();
    if slug.is_empty() || slug.len() > 160 {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Artikel blog tidak ditemukan." })),
        )
            .into_response());
    }
    let locale = normalize_locale(query.locale.as_deref());

    let Some(row) = db::query!(
        "SELECT *
         FROM blog_posts
         WHERE slug = {slug} AND locale = {locale} AND status = 'published'
         LIMIT 1"
    )
    .select_one_as::<BlogPostRow>()
    .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Artikel blog tidak ditemukan." })),
        )
            .into_response());
    };

    let item = format_public_blog_post(&request, &row, true);
    Ok(with_public_cache(
        Json(json!({ "item": item })).into_response(),
        "public, max-age=60, s-maxage=120",
    ))
}
