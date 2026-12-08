use std::collections::HashSet;

use laravel::db;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use super::blog::{BlogPostRow, format_admin_blog_row, is_safe_blog_object_key, is_valid_blog_image_ref};
use super::rbac_employees_input::{body_of, invalid};
use crate::actions::finance::unique_constraint_name;
use crate::actions::realtime::emit_erp_event_in_tx;
use crate::actions::web_fetch::{is_kebab_slug, slugify_portfolio_title};
use crate::http::guards::AuthenticatedEmployee;
use crate::models::print_device::parse_uuid;

const BLOG_STATUSES: [&str; 2] = ["draft", "published"];
const BLOG_LOCALES: [&str; 2] = ["id", "en"];

#[laravel::query]
pub struct BlogListQuery {
    pub status: Option<String>,
    pub locale: Option<String>,
    pub category: Option<String>,
    pub q: Option<String>,
}

/// `GET /api/blog`: lists blog articles for management (without heavy `body_html` payload).
pub async fn index(Query(query): Query<BlogListQuery>) -> laravel::Result<Json<Value>> {
    let status_param = query
        .status
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "all".to_owned());
    let status_filter = match status_param.as_str() {
        "published" | "draft" => Some(status_param.as_str()),
        _ => None,
    };

    let locale_param = query
        .locale
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| BLOG_LOCALES.contains(&s.as_str()));
    let locale_ref = locale_param.as_deref();

    let category_param = query
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));

    let q_pattern = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));
    let q_ref = q_pattern.as_deref();

    let rows = db::query!(
        "SELECT *
         FROM blog_posts
         WHERE ({status_filter}::text IS NULL OR status = {status_filter}::text)
           AND ({locale_ref}::text IS NULL OR locale = {locale_ref}::text)
           AND ({category_param}::text IS NULL OR lower(category) = lower({category_param}::text))
           AND ({q_ref}::text IS NULL
                OR title ILIKE {q_ref}::text
                OR slug ILIKE {q_ref}::text
                OR description ILIKE {q_ref}::text
                OR category ILIKE {q_ref}::text)
         ORDER BY updated_at DESC, publish_date DESC
         LIMIT 200"
    )
    .select_as::<BlogPostRow>()
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        items.push(format_admin_blog_row(row, false).await);
    }

    Ok(Json(json!({ "items": items })))
}

/// `GET /api/blog/{id}`: fetches a single blog post including full `body_html` for editing.
pub async fn show(Params(id): Params<String>) -> laravel::Result<Response> {
    let Some(post_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("ID artikel blog tidak valid.")));
    };

    let Some(row) = db::query!("SELECT * FROM blog_posts WHERE id = {post_id} LIMIT 1")
        .select_one_as::<BlogPostRow>()
        .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Artikel blog tidak ditemukan." })),
        )
            .into_response());
    };

    let item = format_admin_blog_row(&row, true).await;
    Ok(Json(json!({ "item": item })).into_response())
}

/// `POST /api/blog`: validates and creates a blog article, recording audit logs and realtime event.
pub async fn store(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
) -> laravel::Result<Response> {
    let input = match CreateBlogInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    if let Some(key) = input.image_key.as_deref()
        && !is_safe_blog_object_key(key)
    {
        return Ok(invalid(json!("Object key gambar blog tidak valid.")));
    }
    if let Some(img) = input.image.as_deref()
        && !is_valid_blog_image_ref(img)
    {
        return Ok(invalid(json!(
            "URL gambar harus berupa path /blog/... atau URL https:// yang valid."
        )));
    }

    let slug = input.slug.unwrap_or_else(|| slugify_portfolio_title(&input.title));
    if slug.len() < 2 {
        return Ok(invalid(json!(
            "Judul atau slug harus menghasilkan minimal 2 karakter alfanumerik."
        )));
    }

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let clean_body_html = crate::actions::blog_ai::sanitize_blog_html(&input.body_html);
    let now = laravel::now().timestamp();
    let publish_date = input.publish_date.unwrap_or(now);
    let tags_json = json!(input.tags);

    let outcome = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "INSERT INTO blog_posts (
                slug, locale, title, description, body_html, publish_date, update_date,
                category, tags, author, image_key, image, image_alt, featured,
                seo_meta_title, seo_meta_description, seo_noindex, status,
                created_by, updated_by, created_at, updated_at
             ) VALUES (
                {slug}, {input.locale}, {input.title}, {input.description}, {clean_body_html},
                {publish_date}, NULL, {input.category}, {tags_json}, {input.author},
                {input.image_key}, {input.image}, {input.image_alt}, {input.featured},
                {input.seo_meta_title}, {input.seo_meta_description}, {input.seo_noindex},
                {input.status}, {actor_id}, {actor_id}, {now}, {now}
             ) RETURNING *"
        )
        .insert_returning_as::<BlogPostRow>()
        .await?
        .expect("inserted blog row must be returned");

        let entity_id = row.id.to_string();
        let after_data = row.to_db_json(false);
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, after_data)
             VALUES ({actor_id}, {platform}, 'blog', 'create_blog_post', {entity_id}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({ "id": entity_id, "slug": row.slug, "status": row.status });
        emit_erp_event_in_tx(tx, "erp:blog", "blog_post_created", &event_payload).await?;

        Ok(row)
    })
    .await;

    let created = match outcome {
        Ok(row) => row,
        Err(error) if is_unique_violation(&error) => {
            return Ok((
                StatusCode::CONFLICT,
                Json(json!({ "error": "Slug artikel sudah digunakan oleh artikel lain." })),
            )
                .into_response());
        }
        Err(error) => return Err(error),
    };

    let item = format_admin_blog_row(&created, true).await;
    Ok((StatusCode::CREATED, Json(json!({ "item": item }))).into_response())
}

/// `PATCH /api/blog/{id}`: partially updates a blog post, refreshes `update_date` when published, and audits.
pub async fn update(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(post_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("ID artikel blog tidak valid.")));
    };

    let input = match UpdateBlogInput::read(&request) {
        Ok(input) => input,
        Err(error) => return Ok(invalid(error)),
    };

    if let Some(Some(ref key)) = input.image_key
        && !is_safe_blog_object_key(key)
    {
        return Ok(invalid(json!("Object key gambar blog tidak valid.")));
    }
    if let Some(Some(ref img)) = input.image
        && !is_valid_blog_image_ref(img)
    {
        return Ok(invalid(json!(
            "URL gambar harus berupa path /blog/... atau URL https:// yang valid."
        )));
    }

    let Some(target) = db::query!("SELECT * FROM blog_posts WHERE id = {post_id} LIMIT 1")
        .select_one_as::<BlogPostRow>()
        .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Artikel blog tidak ditemukan." })),
        )
            .into_response());
    };

    let now = laravel::now().timestamp();
    let content_changed = input.title.is_some() || input.body_html.is_some() || input.description.is_some();
    let next_status = input.status.unwrap_or_else(|| target.status.clone());
    let next_locale = input.locale.unwrap_or_else(|| target.locale.clone());
    let next_title = input.title.unwrap_or_else(|| target.title.clone());
    let next_slug = input.slug.unwrap_or_else(|| target.slug.clone());
    let next_description = input.description.unwrap_or_else(|| target.description.clone());
    let next_body_html =
        crate::actions::blog_ai::sanitize_blog_html(&input.body_html.unwrap_or_else(|| target.body_html.clone()));
    let next_publish_date = input.publish_date.unwrap_or(target.publish_date);
    let next_update_date = if next_status == "published" && content_changed {
        Some(now)
    } else {
        target.update_date
    };
    let next_category = input.category.unwrap_or_else(|| target.category.clone());
    let next_tags = input.tags.map(|t| json!(t)).unwrap_or_else(|| target.tags.clone());
    let next_author = input.author.unwrap_or_else(|| target.author.clone());
    let next_image_key = input.image_key.unwrap_or_else(|| target.image_key.clone());
    let next_image = input.image.unwrap_or_else(|| target.image.clone());
    let next_image_alt = input.image_alt.unwrap_or_else(|| target.image_alt.clone());
    let next_featured = input.featured.unwrap_or(target.featured);
    let next_seo_title = input.seo_meta_title.unwrap_or_else(|| target.seo_meta_title.clone());
    let next_seo_desc = input
        .seo_meta_description
        .unwrap_or_else(|| target.seo_meta_description.clone());
    let next_seo_noindex = input.seo_noindex.unwrap_or(target.seo_noindex);

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let before_data = target.to_db_json(false);

    let outcome = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "UPDATE blog_posts
             SET slug = {next_slug},
                 locale = {next_locale},
                 title = {next_title},
                 description = {next_description},
                 body_html = {next_body_html},
                 publish_date = {next_publish_date},
                 update_date = {next_update_date},
                 category = {next_category},
                 tags = {next_tags},
                 author = {next_author},
                 image_key = {next_image_key},
                 image = {next_image},
                 image_alt = {next_image_alt},
                 featured = {next_featured},
                 seo_meta_title = {next_seo_title},
                 seo_meta_description = {next_seo_desc},
                 seo_noindex = {next_seo_noindex},
                 status = {next_status},
                 updated_by = {actor_id},
                 updated_at = {now}
             WHERE id = {post_id}
             RETURNING *"
        )
        .update_returning_as::<BlogPostRow>()
        .await?
        .expect("updated blog row must be returned");

        let after_data = row.to_db_json(false);
        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor_id}, {platform}, 'blog', 'update_blog_post', {id}, {before_data}, {after_data})"
        )
        .insert()
        .await?;

        let event_payload = json!({ "id": id, "slug": row.slug, "status": row.status });
        emit_erp_event_in_tx(tx, "erp:blog", "blog_post_updated", &event_payload).await?;

        Ok(row)
    })
    .await;

    let updated = match outcome {
        Ok(row) => row,
        Err(error) if is_unique_violation(&error) => {
            return Ok((
                StatusCode::CONFLICT,
                Json(json!({ "error": "Slug artikel sudah digunakan oleh artikel lain." })),
            )
                .into_response());
        }
        Err(error) => return Err(error),
    };

    let item = format_admin_blog_row(&updated, true).await;
    Ok(Json(json!({ "item": item })).into_response())
}

/// `DELETE /api/blog/{id}`: deletes a blog post and records an audit log + realtime event.
pub async fn destroy(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    Params(id): Params<String>,
) -> laravel::Result<Response> {
    let Some(post_id) = parse_uuid(&id) else {
        return Ok(invalid(json!("ID artikel blog tidak valid.")));
    };

    let Some(target) = db::query!("SELECT * FROM blog_posts WHERE id = {post_id} LIMIT 1")
        .select_one_as::<BlogPostRow>()
        .await?
    else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Artikel blog tidak ditemukan." })),
        )
            .into_response());
    };

    let actor_id = user.employee.id;
    let platform = user.platform.as_str();
    let before_data = target.to_db_json(false);

    db::transaction(async |tx| {
        db::query!(tx, "DELETE FROM blog_posts WHERE id = {post_id}")
            .delete()
            .await?;

        db::query!(
            tx,
            "INSERT INTO audit_logs (actor_id, platform, module, action, entity_id, before_data, after_data)
             VALUES ({actor_id}, {platform}, 'blog', 'delete_blog_post', {id}, {before_data}, NULL)"
        )
        .insert()
        .await?;

        let event_payload = json!({ "id": id });
        emit_erp_event_in_tx(tx, "erp:blog", "blog_post_deleted", &event_payload).await?;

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

struct CreateBlogInput {
    title: String,
    slug: Option<String>,
    locale: String,
    description: String,
    body_html: String,
    category: String,
    tags: Vec<String>,
    author: String,
    image_key: Option<String>,
    image: Option<String>,
    image_alt: Option<String>,
    featured: bool,
    seo_meta_title: Option<String>,
    seo_meta_description: Option<String>,
    seo_noindex: bool,
    status: String,
    publish_date: Option<Timestamp>,
}

impl CreateBlogInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let title = parse_req_str(obj, "title", 2, 200, &mut field_errors);
        let slug = parse_opt_slug(obj, &mut field_errors);
        let locale = parse_opt_enum(obj, "locale", &BLOG_LOCALES, &mut field_errors).unwrap_or_else(|| "id".to_owned());
        let status =
            parse_opt_enum(obj, "status", &BLOG_STATUSES, &mut field_errors).unwrap_or_else(|| "draft".to_owned());
        let description = parse_opt_str_default(obj, "description", 500, "", &mut field_errors);
        let body_html = parse_opt_str_default(obj, "body_html", 200_000, "", &mut field_errors);
        let category = parse_opt_str_default(obj, "category", 60, "Web Development", &mut field_errors);
        let author = parse_opt_str_default(obj, "author", 100, "Ekalliptus Digital", &mut field_errors);
        let tags = parse_opt_string_array(obj, "tags", 12, 50, &mut field_errors).unwrap_or_default();
        let image_key = parse_opt_nullable_str(obj, "image_key", 3, 255, &mut field_errors).flatten();
        let image = parse_opt_nullable_str(obj, "image", 1, 500, &mut field_errors).flatten();
        let image_alt = parse_opt_nullable_str(obj, "image_alt", 0, 220, &mut field_errors).flatten();
        let seo_meta_title = parse_opt_nullable_str(obj, "seo_meta_title", 0, 160, &mut field_errors).flatten();
        let seo_meta_description =
            parse_opt_nullable_str(obj, "seo_meta_description", 0, 320, &mut field_errors).flatten();
        let featured = parse_opt_bool(obj, "featured", &mut field_errors).unwrap_or(false);
        let seo_noindex = parse_opt_bool(obj, "seo_noindex", &mut field_errors).unwrap_or(false);
        let publish_date = parse_opt_timestamp(obj, "publish_date", &mut field_errors);

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }

        Ok(Self {
            title: title.expect("validated"),
            slug,
            locale,
            description,
            body_html,
            category: if category.is_empty() {
                "Web Development".to_owned()
            } else {
                category
            },
            tags,
            author: if author.is_empty() {
                "Ekalliptus Digital".to_owned()
            } else {
                author
            },
            image_key,
            image,
            image_alt,
            featured,
            seo_meta_title,
            seo_meta_description,
            seo_noindex,
            status,
            publish_date,
        })
    }
}

struct UpdateBlogInput {
    title: Option<String>,
    slug: Option<String>,
    locale: Option<String>,
    description: Option<String>,
    body_html: Option<String>,
    category: Option<String>,
    tags: Option<Vec<String>>,
    author: Option<String>,
    image_key: Option<Option<String>>,
    image: Option<Option<String>>,
    image_alt: Option<Option<String>>,
    featured: Option<bool>,
    seo_meta_title: Option<Option<String>>,
    seo_meta_description: Option<Option<String>>,
    seo_noindex: Option<bool>,
    status: Option<String>,
    publish_date: Option<Timestamp>,
}

impl UpdateBlogInput {
    fn read(request: &Request) -> Result<Self, Value> {
        let body = body_of(request);
        let Some(obj) = body.as_object() else {
            return Err(json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }));
        };

        let mut field_errors = Map::new();
        let mut any_present = false;
        let non_null = |k: &str| obj.get(k).is_some_and(|v| !v.is_null());

        let title = if let Some(val) = obj.get("title") {
            any_present = true;
            parse_val_str(val, "title", 2, 200, &mut field_errors)
        } else {
            None
        };
        let slug = if non_null("slug") {
            any_present = true;
            parse_opt_slug(obj, &mut field_errors)
        } else {
            None
        };
        let locale = if obj.contains_key("locale") {
            any_present = true;
            parse_opt_enum(obj, "locale", &BLOG_LOCALES, &mut field_errors)
        } else {
            None
        };
        let status = if obj.contains_key("status") {
            any_present = true;
            parse_opt_enum(obj, "status", &BLOG_STATUSES, &mut field_errors)
        } else {
            None
        };
        let description = if non_null("description") {
            any_present = true;
            parse_val_str(
                obj.get("description").unwrap(),
                "description",
                0,
                500,
                &mut field_errors,
            )
        } else {
            None
        };
        let body_html = if non_null("body_html") {
            any_present = true;
            parse_val_str(
                obj.get("body_html").unwrap(),
                "body_html",
                0,
                200_000,
                &mut field_errors,
            )
        } else {
            None
        };
        let category = if non_null("category") {
            any_present = true;
            parse_val_str(obj.get("category").unwrap(), "category", 1, 60, &mut field_errors)
        } else {
            None
        };
        let author = if non_null("author") {
            any_present = true;
            parse_val_str(obj.get("author").unwrap(), "author", 1, 100, &mut field_errors)
        } else {
            None
        };
        let tags = if obj.contains_key("tags") {
            any_present = true;
            parse_opt_string_array(obj, "tags", 12, 50, &mut field_errors)
        } else {
            None
        };
        let image_key = if obj.contains_key("image_key") {
            any_present = true;
            parse_opt_nullable_str(obj, "image_key", 3, 255, &mut field_errors)
        } else {
            None
        };
        let image = if obj.contains_key("image") {
            any_present = true;
            parse_opt_nullable_str(obj, "image", 1, 500, &mut field_errors)
        } else {
            None
        };
        let image_alt = if obj.contains_key("image_alt") {
            any_present = true;
            parse_opt_nullable_str(obj, "image_alt", 0, 220, &mut field_errors)
        } else {
            None
        };
        let seo_meta_title = if obj.contains_key("seo_meta_title") {
            any_present = true;
            parse_opt_nullable_str(obj, "seo_meta_title", 0, 160, &mut field_errors)
        } else {
            None
        };
        let seo_meta_description = if obj.contains_key("seo_meta_description") {
            any_present = true;
            parse_opt_nullable_str(obj, "seo_meta_description", 0, 320, &mut field_errors)
        } else {
            None
        };
        let featured = if obj.contains_key("featured") {
            any_present = true;
            parse_opt_bool(obj, "featured", &mut field_errors)
        } else {
            None
        };
        let seo_noindex = if obj.contains_key("seo_noindex") {
            any_present = true;
            parse_opt_bool(obj, "seo_noindex", &mut field_errors)
        } else {
            None
        };
        let publish_date = if non_null("publish_date") {
            any_present = true;
            parse_opt_timestamp(obj, "publish_date", &mut field_errors)
        } else {
            None
        };

        if !field_errors.is_empty() {
            return Err(json!({ "formErrors": [], "fieldErrors": field_errors }));
        }
        if !any_present {
            return Err(json!({
                "formErrors": ["Minimal satu field artikel blog harus diperbarui."],
                "fieldErrors": {}
            }));
        }

        Ok(Self {
            title,
            slug,
            locale,
            description,
            body_html,
            category,
            tags,
            author,
            image_key,
            image,
            image_alt,
            featured,
            seo_meta_title,
            seo_meta_description,
            seo_noindex,
            status,
            publish_date,
        })
    }
}

fn push_err(errors: &mut Map<String, Value>, key: &str, msg: &str) {
    errors
        .entry(key)
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .expect("array")
        .push(Value::String(msg.to_owned()));
}

fn parse_req_str(
    obj: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    errors: &mut Map<String, Value>,
) -> Option<String> {
    let Some(val) = obj.get(key) else {
        push_err(errors, key, &format!("{key} wajib diisi."));
        return None;
    };
    parse_val_str(val, key, min, max, errors)
}

fn parse_val_str(val: &Value, key: &str, min: usize, max: usize, errors: &mut Map<String, Value>) -> Option<String> {
    let Some(raw) = val.as_str() else {
        push_err(errors, key, "Expected string");
        return None;
    };
    let trimmed = raw.trim();
    let len = trimmed.chars().count();
    if len < min || len > max {
        push_err(errors, key, &format!("{key} harus {min}-{max} karakter."));
        return None;
    }
    Some(trimmed.to_owned())
}

fn parse_opt_str_default(
    obj: &Map<String, Value>,
    key: &str,
    max: usize,
    default_val: &str,
    errors: &mut Map<String, Value>,
) -> String {
    match obj.get(key) {
        None | Some(Value::Null) => default_val.to_owned(),
        Some(val) => parse_val_str(val, key, 0, max, errors).unwrap_or_else(|| default_val.to_owned()),
    }
}

fn parse_opt_nullable_str(
    obj: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
    errors: &mut Map<String, Value>,
) -> Option<Option<String>> {
    match obj.get(key)? {
        Value::Null => Some(None),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Some(None);
            }
            let len = trimmed.chars().count();
            if len < min || len > max {
                push_err(errors, key, &format!("{key} harus {min}-{max} karakter."));
                return None;
            }
            Some(Some(trimmed.to_owned()))
        }
        _ => {
            push_err(errors, key, "Expected string or null");
            None
        }
    }
}

fn parse_opt_slug(obj: &Map<String, Value>, errors: &mut Map<String, Value>) -> Option<String> {
    let raw = obj.get("slug")?.as_str()?;
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() < 2 || trimmed.len() > 140 || !is_kebab_slug(&trimmed) {
        push_err(errors, "slug", "Slug harus kebab-case huruf kecil & angka.");
        return None;
    }
    Some(trimmed)
}

fn parse_opt_enum(
    obj: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
    errors: &mut Map<String, Value>,
) -> Option<String> {
    let val = obj.get(key)?;
    let Some(s) = val.as_str() else {
        push_err(errors, key, "Expected string");
        return None;
    };
    let normalized = s.trim().to_ascii_lowercase();
    if !allowed.contains(&normalized.as_str()) {
        push_err(errors, key, &format!("Nilai {key} tidak valid."));
        return None;
    }
    Some(normalized)
}

fn parse_opt_bool(obj: &Map<String, Value>, key: &str, errors: &mut Map<String, Value>) -> Option<bool> {
    let val = obj.get(key)?;
    match val.as_bool() {
        Some(b) => Some(b),
        None => {
            push_err(errors, key, "Expected boolean");
            None
        }
    }
}

fn parse_opt_string_array(
    obj: &Map<String, Value>,
    key: &str,
    max_items: usize,
    max_item_len: usize,
    errors: &mut Map<String, Value>,
) -> Option<Vec<String>> {
    let val = obj.get(key)?;
    let Some(arr) = val.as_array() else {
        push_err(errors, key, "Expected array");
        return None;
    };
    if arr.len() > max_items {
        push_err(errors, key, &format!("Maksimal {max_items} item untuk {key}."));
        return None;
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            push_err(errors, key, "Item harus berupa teks.");
            return None;
        };
        let trimmed = s.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > max_item_len {
            push_err(errors, key, &format!("Maksimal {max_item_len} karakter per item."));
            return None;
        }
        let dedup_key = trimmed.to_ascii_lowercase();
        if seen.insert(dedup_key) {
            out.push(trimmed.to_owned());
        }
    }
    Some(out)
}

fn parse_opt_timestamp(obj: &Map<String, Value>, key: &str, errors: &mut Map<String, Value>) -> Option<Timestamp> {
    let val = obj.get(key)?;
    if val.is_null() {
        return None;
    }
    let Some(raw) = val.as_str() else {
        push_err(errors, key, "Expected ISO timestamp string");
        return None;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.len() == 10 && trimmed.as_bytes().get(4) == Some(&b'-') {
        format!("{trimmed}T00:00:00Z")
    } else {
        trimmed.to_owned()
    };
    match candidate.parse::<Timestamp>() {
        Ok(ts) => Some(ts),
        Err(_) => {
            push_err(errors, key, "Format tanggal publish_date tidak valid.");
            None
        }
    }
}
