use laravel::db;
use laravel::http::Request;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use super::agent_storage::sign_download_optional;
use super::storage::is_safe_object_key;
use crate::actions::web_fetch::{is_safe_https_url, resolve_public_origin};

const PUBLIC_WEB_ORIGIN: &str = "https://ekalliptus.com";

pub(crate) fn is_safe_blog_object_key(key: &str) -> bool {
    is_safe_object_key(key) && key.starts_with("blog/")
}

pub(super) fn is_valid_blog_image_ref(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 500 {
        return false;
    }
    if trimmed.starts_with('/') {
        return !trimmed.starts_with("//")
            && !trimmed.contains("..")
            && !trimmed.contains('\\')
            && !trimmed.bytes().any(|b| b <= 0x1f || b == 0x7f);
    }
    is_safe_https_url(trimmed)
}

#[derive(Clone, Debug, db::FromRow)]
pub(crate) struct BlogPostRow {
    pub id: Uuid,
    pub slug: String,
    pub locale: String,
    pub title: String,
    pub description: String,
    pub body_html: String,
    pub publish_date: Timestamp,
    pub update_date: Option<Timestamp>,
    pub category: String,
    #[db(json)]
    pub tags: Value,
    pub author: String,
    pub image_key: Option<String>,
    pub image: Option<String>,
    pub image_alt: Option<String>,
    pub featured: bool,
    pub seo_meta_title: Option<String>,
    pub seo_meta_description: Option<String>,
    pub seo_noindex: bool,
    pub status: String,
    pub created_by: Option<Uuid>,
    pub updated_by: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl BlogPostRow {
    pub fn to_db_json(&self, include_body: bool) -> Value {
        json!({
            "id": self.id,
            "slug": self.slug,
            "locale": self.locale,
            "title": self.title,
            "description": self.description,
            "body_html": if include_body { self.body_html.as_str() } else { "" },
            "publish_date": format!("{:.3}", self.publish_date),
            "update_date": self.update_date.map(|ts| format!("{ts:.3}")),
            "category": self.category,
            "tags": self.tags,
            "author": self.author,
            "image_key": self.image_key,
            "image": self.image,
            "image_alt": self.image_alt,
            "featured": self.featured,
            "seo_meta_title": self.seo_meta_title,
            "seo_meta_description": self.seo_meta_description,
            "seo_noindex": self.seo_noindex,
            "status": self.status,
            "created_by": self.created_by,
            "updated_by": self.updated_by,
            "created_at": format!("{:.3}", self.created_at),
            "updated_at": format!("{:.3}", self.updated_at),
        })
    }
}

async fn safe_presign_blog_download(key: Option<&str>) -> Option<String> {
    let key = key.filter(|k| is_safe_blog_object_key(k))?;
    sign_download_optional(Some(key), 3600).await
}

pub(super) async fn format_admin_blog_row(row: &BlogPostRow, include_body: bool) -> Value {
    let key_preview = safe_presign_blog_download(row.image_key.as_deref()).await;
    let fallback_preview = row.image.as_deref().and_then(|img| {
        let trimmed = img.trim();
        if trimmed.starts_with('/') && is_valid_blog_image_ref(trimmed) {
            Some(format!("{PUBLIC_WEB_ORIGIN}{trimmed}"))
        } else if is_safe_https_url(trimmed) {
            Some(trimmed.to_owned())
        } else {
            None
        }
    });
    let image_preview_url = key_preview.or(fallback_preview);

    let mut map = match row.to_db_json(include_body) {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    map.insert("image_preview_url".to_owned(), json!(image_preview_url));
    map.insert(
        "public_url".to_owned(),
        json!(format!("{PUBLIC_WEB_ORIGIN}/{}/blog/{}", row.locale, row.slug)),
    );
    Value::Object(map)
}

pub(super) fn resolve_public_blog_image(request: &Request, row: &BlogPostRow) -> Option<String> {
    if let Some(key) = row.image_key.as_deref()
        && is_safe_blog_object_key(key)
    {
        let origin = resolve_public_origin(request);
        return Some(if origin.is_empty() {
            format!("/api/public/blog/media/{}", row.id)
        } else {
            format!("{origin}/api/public/blog/media/{}", row.id)
        });
    }
    row.image
        .as_deref()
        .map(str::trim)
        .filter(|u| is_valid_blog_image_ref(u))
        .map(str::to_owned)
}

pub(super) fn format_public_blog_post(request: &Request, row: &BlogPostRow, include_body: bool) -> Value {
    let image = resolve_public_blog_image(request, row);
    json!({
        "id": row.id,
        "slug": row.slug,
        "locale": row.locale,
        "title": row.title,
        "description": row.description,
        "body_html": if include_body { row.body_html.as_str() } else { "" },
        "publish_date": format!("{:.3}", row.publish_date),
        "update_date": row.update_date.map(|ts| format!("{ts:.3}")),
        "category": row.category,
        "tags": row.tags,
        "author": row.author,
        "image": image,
        "image_alt": row.image_alt,
        "featured": row.featured,
        "seo_meta_title": row.seo_meta_title,
        "seo_meta_description": row.seo_meta_description,
        "seo_noindex": row.seo_noindex,
        "status": row.status,
        "created_at": format!("{:.3}", row.created_at),
        "updated_at": format!("{:.3}", row.updated_at),
    })
}
