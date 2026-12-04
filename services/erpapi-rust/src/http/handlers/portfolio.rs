use laravel::db;
use laravel::http::Request;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use super::agent_storage::sign_download_optional;
use super::storage::is_safe_object_key;
use crate::actions::web_fetch::{is_safe_https_url, resolve_public_origin};

const PUBLIC_WEB_ORIGIN: &str = "https://ekalliptus.com";

/// Validates that an uploaded portfolio object key lives under `portfolio/` with safe segments.
pub(super) fn is_safe_portfolio_object_key(key: &str) -> bool {
    is_safe_object_key(key) && key.starts_with("portfolio/")
}

pub(super) fn validate_portfolio_media_keys(
    cover_key: Option<&str>,
    gallery_keys: Option<&[String]>,
) -> Option<&'static str> {
    if let Some(key) = cover_key
        && !is_safe_portfolio_object_key(key)
    {
        return Some("Cover object key portofolio tidak valid.");
    }
    if let Some(keys) = gallery_keys {
        for key in keys {
            if !is_safe_portfolio_object_key(key) {
                return Some("Salah satu gallery object key portofolio tidak valid.");
            }
        }
    }
    None
}

#[derive(Clone, Debug, db::FromRow)]
pub(super) struct PortfolioRow {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub tagline: String,
    pub summary: String,
    pub category: String,
    pub offer_type: String,
    pub availability_status: String,
    pub price_type: String,
    pub price_amount: Option<i64>,
    pub original_price_amount: Option<i64>,
    pub currency: String,
    pub client_name: Option<String>,
    pub delivery_estimate: Option<String>,
    pub demo_url: Option<String>,
    pub cover_image_key: Option<String>,
    pub cover_image_url: Option<String>,
    #[db(json)]
    pub gallery_image_keys: Value,
    #[db(json)]
    pub gallery_image_urls: Value,
    #[db(json)]
    pub tech_stack: Value,
    #[db(json)]
    pub highlights: Value,
    pub whatsapp_prefill: Option<String>,
    pub is_featured: bool,
    pub is_published: bool,
    pub sort_order: i32,
    pub published_at: Option<Timestamp>,
    pub created_by: Option<Uuid>,
    pub updated_by: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PortfolioRow {
    pub fn gallery_keys_vec(&self) -> Vec<String> {
        string_vec(&self.gallery_image_keys)
    }

    pub fn gallery_urls_vec(&self) -> Vec<String> {
        string_vec(&self.gallery_image_urls)
    }

    /// Serializes database columns matching Drizzle `jsonSafe(row)` (bigint amounts as strings).
    pub fn to_db_json(&self) -> Value {
        json!({
            "id": self.id,
            "slug": self.slug,
            "title": self.title,
            "tagline": self.tagline,
            "summary": self.summary,
            "category": self.category,
            "offer_type": self.offer_type,
            "availability_status": self.availability_status,
            "price_type": self.price_type,
            "price_amount": self.price_amount.map(|n| n.to_string()),
            "original_price_amount": self.original_price_amount.map(|n| n.to_string()),
            "currency": self.currency,
            "client_name": self.client_name,
            "delivery_estimate": self.delivery_estimate,
            "demo_url": self.demo_url,
            "cover_image_key": self.cover_image_key,
            "cover_image_url": self.cover_image_url,
            "gallery_image_keys": self.gallery_image_keys,
            "gallery_image_urls": self.gallery_image_urls,
            "tech_stack": self.tech_stack,
            "highlights": self.highlights,
            "whatsapp_prefill": self.whatsapp_prefill,
            "is_featured": self.is_featured,
            "is_published": self.is_published,
            "sort_order": self.sort_order,
            "published_at": self.published_at.map(|ts| format!("{ts:.3}")),
            "created_by": self.created_by,
            "updated_by": self.updated_by,
            "created_at": format!("{:.3}", self.created_at),
            "updated_at": format!("{:.3}", self.updated_at),
        })
    }
}

async fn safe_presign_download(key: Option<&str>) -> Option<String> {
    let key = key.filter(|k| is_safe_portfolio_object_key(k))?;
    sign_download_optional(Some(key), 3600).await
}

/// Formats an admin portfolio item with 1h signed preview URLs and public storefront link.
pub(super) async fn format_admin_portfolio_row(row: &PortfolioRow) -> Value {
    let cover_key_url = safe_presign_download(row.cover_image_key.as_deref()).await;
    let cover_ext_url = row
        .cover_image_url
        .as_deref()
        .filter(|u| is_safe_https_url(u))
        .map(str::to_owned);
    let cover_preview_url = cover_key_url.or(cover_ext_url);

    let mut gallery_preview_urls = Vec::new();
    for key in row.gallery_keys_vec() {
        if let Some(signed) = safe_presign_download(Some(&key)).await {
            gallery_preview_urls.push(signed);
        }
    }
    for url in row.gallery_urls_vec() {
        if is_safe_https_url(&url) {
            gallery_preview_urls.push(url);
        }
    }

    let mut map = match row.to_db_json() {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    map.insert("cover_preview_url".to_owned(), json!(cover_preview_url));
    map.insert("gallery_preview_urls".to_owned(), json!(gallery_preview_urls));
    map.insert(
        "public_url".to_owned(),
        json!(format!("{PUBLIC_WEB_ORIGIN}/id/portfolio/{}", row.slug)),
    );
    Value::Object(map)
}

/// Formats a public storefront portfolio item using `/api/public/portfolio/media/{id}/{slot}` proxy URLs.
pub(super) fn format_public_portfolio_item(request: &Request, row: &PortfolioRow) -> Value {
    let origin = resolve_public_origin(request);
    let build_media_url = |slot: &str| -> String {
        if origin.is_empty() {
            format!("/api/public/portfolio/media/{}/{slot}", row.id)
        } else {
            format!("{origin}/api/public/portfolio/media/{}/{slot}", row.id)
        }
    };

    let cover_ext_url = row
        .cover_image_url
        .as_deref()
        .filter(|u| is_safe_https_url(u))
        .map(str::to_owned);
    let cover_url = match row.cover_image_key.as_deref() {
        Some(key) if is_safe_portfolio_object_key(key) => Some(build_media_url("cover")),
        _ => cover_ext_url,
    };

    let mut gallery_urls = Vec::new();
    for (index, key) in row.gallery_keys_vec().iter().enumerate() {
        if is_safe_portfolio_object_key(key) {
            gallery_urls.push(build_media_url(&index.to_string()));
        }
    }
    for url in row.gallery_urls_vec() {
        if is_safe_https_url(&url) {
            gallery_urls.push(url);
        }
    }

    json!({
        "id": row.id,
        "slug": row.slug,
        "title": row.title,
        "tagline": row.tagline,
        "summary": row.summary,
        "category": row.category,
        "offer_type": row.offer_type,
        "availability_status": row.availability_status,
        "price_type": row.price_type,
        "price_amount": row.price_amount.map(|n| n.to_string()),
        "original_price_amount": row.original_price_amount.map(|n| n.to_string()),
        "currency": row.currency,
        "client_name": row.client_name,
        "delivery_estimate": row.delivery_estimate,
        "demo_url": row.demo_url.as_deref().filter(|u| is_safe_https_url(u)),
        "cover_image_url": cover_url,
        "gallery_image_urls": gallery_urls,
        "tech_stack": row.tech_stack,
        "highlights": row.highlights,
        "whatsapp_prefill": row.whatsapp_prefill,
        "is_featured": row.is_featured,
        "sort_order": row.sort_order,
        "published_at": row.published_at.map(|ts| format!("{ts:.3}")),
        "updated_at": format!("{:.3}", row.updated_at),
    })
}

fn string_vec(val: &Value) -> Vec<String> {
    val.as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}
