mod support;

use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const ADMIN_BLOG: &str = "/api/blog";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000e201";
const ROLE_VIEWER: &str = "00000000-0000-4000-8000-00000000e202";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000e203";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000e211";
const EMP_VIEWER: &str = "00000000-0000-4000-8000-00000000e212";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000e213";

struct Actors {
    owner: String,
    viewer: String,
    staff: String,
}

fn with_blog_sessions() -> Application {
    support::sessions_builder(&[
        ("SUPABASE_INTERNAL_URL", "http://supabase.internal.test"),
        ("SUPABASE_SERVICE_ROLE_KEY", "service-role-secret"),
    ])
    .create()
}

async fn seed_actors() -> laravel::Result<Actors> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_VIEWER}::uuid, 'blog_viewer', 'Blog Viewer'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for action in ["view", "create", "update", "delete"] {
        db::query!("INSERT INTO permissions (module, action) VALUES ('blog', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
    }

    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT {ROLE_VIEWER}::uuid, id FROM permissions WHERE module = 'blog' AND action = 'view'"
    )
    .insert()
    .await?;

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'blog-owner', 'EK-BL1', 'Blog Owner', 'blogowner@example.test'),
         ({EMP_VIEWER}::uuid, {ROLE_VIEWER}::uuid, 'blog-viewer', 'EK-BL2', 'Blog Viewer', 'blogviewer@example.test'),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'blog-staff', 'EK-BL3', 'Blog Staff', 'blogstaff@example.test')"
    )
    .insert()
    .await?;

    Ok(Actors {
        owner: support::session_token("blog-owner").await,
        viewer: support::session_token("blog-viewer").await,
        staff: support::session_token("blog-staff").await,
    })
}

fn sample_create_payload() -> Value {
    json!({
        "title": "Panduan Arsitektur Web Modern 2026",
        "locale": "id",
        "status": "published",
        "category": "Web Development",
        "tags": ["Nuxt", "SEO", "Cloudflare"],
        "author": "Haikal",
        "description": "Ringkasan panduan arsitektur web.",
        "body_html": "<h2>Arsitektur Modern</h2><p>Konten artikel lengkap.</p>",
        "image": "/blog/kecepatan-website.svg",
        "image_alt": "Ilustrasi Web Modern",
        "featured": true,
        "seo_meta_title": "Panduan Arsitektur Web Modern 2026 | Ekalliptus",
        "seo_meta_description": "Meta deskripsi panduan web modern."
    })
}

#[laravel::test(app = with_blog_sessions)]
async fn blog_admin_routes_enforce_rbac_and_full_crud_lifecycle_with_audit_logs(
    app: Application,
) -> laravel::Result<()> {
    let actors = seed_actors().await?;

    // Unauthenticated & forbidden checks.
    app.get(ADMIN_BLOG).await.assert_unauthorized();
    app.get(ADMIN_BLOG).token(&actors.staff).await.assert_forbidden();
    app.post(ADMIN_BLOG)
        .token(&actors.viewer)
        .json(sample_create_payload())
        .await
        .assert_forbidden();

    // Owner creates article cleanly with auto-generated slug.
    let create_res = app
        .post(ADMIN_BLOG)
        .token(&actors.owner)
        .json(sample_create_payload())
        .await;
    create_res.assert_status(201);
    let created = create_res.json()["item"].clone();
    let post_id = created["id"].as_str().expect("id").to_owned();
    assert_eq!(created["slug"], "panduan-arsitektur-web-modern-2026");
    assert_eq!(created["status"], "published");
    assert_eq!(
        created["body_html"],
        "<h2>Arsitektur Modern</h2><p>Konten artikel lengkap.</p>"
    );

    // Duplicate slug returns 409 Conflict.
    app.post(ADMIN_BLOG)
        .token(&actors.owner)
        .json(sample_create_payload())
        .await
        .assert_status(409);

    // Viewer can list (lightweight without body_html) and read detail (full body_html).
    let list_res = app.get(ADMIN_BLOG).token(&actors.viewer).await;
    list_res.assert_ok();
    let list_json = list_res.json();
    let list_items = list_json["items"].as_array().expect("items");
    assert_eq!(list_items.len(), 1);
    assert_eq!(list_items[0]["body_html"], "");

    let detail_res = app.get(format!("{ADMIN_BLOG}/{post_id}")).token(&actors.viewer).await;
    detail_res.assert_ok();
    assert_eq!(
        detail_res.json()["item"]["body_html"],
        "<h2>Arsitektur Modern</h2><p>Konten artikel lengkap.</p>"
    );

    // Owner updates title, tags, and status -> draft.
    let patch_res = app
        .patch(format!("{ADMIN_BLOG}/{post_id}"))
        .token(&actors.owner)
        .json(json!({
            "title": "Panduan Arsitektur Web Terbarui",
            "status": "draft",
            "tags": ["Rust", "Vue"]
        }))
        .await;
    patch_res.assert_ok();
    let updated = patch_res.json()["item"].clone();
    assert_eq!(updated["title"], "Panduan Arsitektur Web Terbarui");
    assert_eq!(updated["status"], "draft");
    assert_eq!(updated["tags"], json!(["Rust", "Vue"]));

    // Owner deletes article.
    let del_res = app.delete(format!("{ADMIN_BLOG}/{post_id}")).token(&actors.owner).await;
    del_res.assert_ok();
    assert_eq!(del_res.json()["ok"], true);

    let audit_count =
        db::query!("SELECT count(*)::bigint FROM audit_logs WHERE module = 'blog' AND entity_id = {post_id}")
            .scalar::<i64>()
            .await?
            .unwrap_or(0);
    assert_eq!(audit_count, 3);

    Ok(())
}

#[laravel::test(app = with_blog_sessions)]
async fn storage_presign_supports_blog_category_with_permission_and_mime_checks(
    app: Application,
) -> laravel::Result<()> {
    let actors = seed_actors().await?;

    let _storage = client::fake().with(
        "supabase.internal.test/storage/v1/object/upload/sign/*",
        |req: &client::Request| {
            let path = req.url().split("/storage/v1").nth(1).unwrap_or("");
            client::response().json(json!({ "url": format!("{path}?token=up123") }))
        },
    );

    app.post("/api/storage/presign-upload")
        .token(&actors.viewer)
        .json(json!({
            "category": "blog",
            "filename": "cover.webp",
            "content_type": "image/webp"
        }))
        .await
        .assert_forbidden();

    let ok_res = app
        .post("/api/storage/presign-upload")
        .token(&actors.owner)
        .json(json!({
            "category": "blog",
            "filename": "cover.webp",
            "content_type": "image/webp"
        }))
        .await;
    ok_res.assert_ok();
    let key = ok_res.json()["object_key"].as_str().expect("object_key").to_owned();
    assert!(key.starts_with(&format!("blog/{EMP_OWNER}/")));

    Ok(())
}

#[laravel::test(app = with_blog_sessions)]
async fn blog_admin_sanitizes_xss_from_body_html_on_create_and_update(app: Application) -> laravel::Result<()> {
    let actors = seed_actors().await?;

    let created = app
        .post(ADMIN_BLOG)
        .token(&actors.owner)
        .json(json!({
            "title": "Artikel Aman XSS",
            "slug": "artikel-aman-xss",
            "category": "Web Development",
            "description": "Pengujian sanitasi HTML pada endpoint admin blog.",
            "body_html": "<h2>Aman</h2><p onclick=\"alert(1)\">Isi paragraf</p><script>alert(1)</script><img src=\"x\" onerror=\"alert(2)\">",
            "status": "draft"
        }))
        .await;
    created.assert_status(201);
    let post = created.json()["item"].clone();
    let post_id = post["id"].as_str().expect("post id").to_owned();
    let stored_html = post["body_html"].as_str().expect("body_html").to_ascii_lowercase();
    assert!(!stored_html.contains("<script"));
    assert!(!stored_html.contains("onclick"));
    assert!(!stored_html.contains("onerror"));
    assert!(stored_html.contains("<h2>aman</h2>"));

    let updated = app
        .patch(format!("{ADMIN_BLOG}/{post_id}"))
        .token(&actors.owner)
        .json(json!({
            "body_html": "<a href=\"javascript:alert(1)\">Klik</a><svg onload=alert(1)></svg><p>Update aman</p>"
        }))
        .await;
    updated.assert_ok();
    let next_html = updated.json()["item"]["body_html"]
        .as_str()
        .expect("updated body_html")
        .to_ascii_lowercase();
    assert!(!next_html.contains("javascript:"));
    assert!(!next_html.contains("<svg"));
    assert!(next_html.contains("<p>update aman</p>"));

    Ok(())
}
