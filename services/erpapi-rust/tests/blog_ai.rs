mod support;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::json;

const AI_BASE: &str = "/api/ai";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000b301";
const ROLE_BLOG_EDITOR: &str = "00000000-0000-4000-8000-00000000b302";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000b303";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000b311";
const EMP_EDITOR: &str = "00000000-0000-4000-8000-00000000b312";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000b313";
const BLOG_POST_ID: &str = "00000000-0000-4000-8000-00000000b399";

fn with_blog_ai_sessions() -> Application {
    use std::net::{IpAddr, Ipv4Addr};
    support::sessions_builder(&[
        ("AI_ENCRYPTION_KEY", "test-master-secret-32-chars-minimum"),
        ("SUPABASE_INTERNAL_URL", "http://supabase.internal.test"),
        ("SUPABASE_SERVICE_ROLE_KEY", "service-role-secret"),
    ])
    .with_services(|services| {
        services.instance(app::actions::web_fetch::PublicDnsResolver::from_fn(|_host| {
            Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
        }));
    })
    .create()
}

async fn seed_blog_ai_actors() -> laravel::Result<(String, String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_BLOG_EDITOR}::uuid, 'blog_editor', 'Blog Editor'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for (module, action) in [
        ("ai", "view"),
        ("ai", "update"),
        ("blog", "view"),
        ("blog", "create"),
        ("blog", "update"),
    ] {
        db::query!("INSERT INTO permissions (module, action) VALUES ({module}, {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
    }

    for action in ["view", "create", "update"] {
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {ROLE_BLOG_EDITOR}::uuid, id FROM permissions WHERE module = 'blog' AND action = {action}"
        )
        .insert()
        .await?;
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'blai-owner', 'EK-BA1', 'AI Owner', 'blaiowner@example.test'),
         ({EMP_EDITOR}::uuid, {ROLE_BLOG_EDITOR}::uuid, 'blai-editor', 'EK-BA2', 'Blog Editor', 'blaieditor@example.test'),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'blai-staff', 'EK-BA3', 'Staff', 'blaistaff@example.test')"
    )
    .insert()
    .await?;

    Ok((
        support::session_token("blai-owner").await,
        support::session_token("blai-editor").await,
        support::session_token("blai-staff").await,
    ))
}

async fn configure_router(app: &Application, owner_token: &str) {
    app.put(format!("{AI_BASE}/config"))
        .token(owner_token)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "custom",
            "custom_endpoint": "https://router.example.test/v1",
            "model": "glm/glm-5.3-flash",
            "api_key": "sk-router-secret-123456",
            "system_prompt": "Assist politely",
            "temperature": 0.6,
            "max_tokens": 768
        }))
        .await
        .assert_ok();
}

fn make_fake_png_b64() -> String {
    let mut bytes = vec![0x89u8, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
    bytes.resize(4500, 0x2a);
    BASE64_STANDARD.encode(bytes)
}

#[laravel::test(app = with_blog_ai_sessions)]
async fn blog_ai_endpoints_enforce_rbac_and_list_router_models(app: Application) -> laravel::Result<()> {
    let (tok_owner, tok_editor, tok_staff) = seed_blog_ai_actors().await?;

    app.get(format!("{AI_BASE}/models")).await.assert_unauthorized();
    app.post(format!("{AI_BASE}/blog-autofill"))
        .json(json!({}))
        .await
        .assert_unauthorized();
    app.post(format!("{AI_BASE}/blog-cover"))
        .json(json!({}))
        .await
        .assert_unauthorized();

    app.get(format!("{AI_BASE}/models"))
        .token(&tok_staff)
        .await
        .assert_forbidden();
    app.post(format!("{AI_BASE}/blog-autofill"))
        .token(&tok_staff)
        .json(json!({ "brief": "Panduan SEO Website" }))
        .await
        .assert_forbidden();
    app.post(format!("{AI_BASE}/blog-cover"))
        .token(&tok_staff)
        .json(json!({ "title": "Panduan SEO Website" }))
        .await
        .assert_forbidden();

    configure_router(&app, &tok_owner).await;

    let _http = client::fake().with("router.example.test/v1/models", |req: &client::Request| {
        assert_eq!(req.header("authorization"), Some("Bearer sk-router-secret-123456"));
        client::response().json(json!({
            "data": [
                { "id": "glm/glm-5.3-flash" },
                { "id": "black-forest-labs/flux-1-schnell" },
                { "id": "google/gemini-2.5-flash-image" }
            ]
        }))
    });

    let models_res = app
        .get(format!("{AI_BASE}/models?feature=blog_cover"))
        .token(&tok_editor)
        .await;
    models_res.assert_ok();
    let body = models_res.json();
    assert_eq!(body["ok"], true);
    assert_eq!(
        body["image_models"],
        json!(["black-forest-labs/flux-1-schnell", "google/gemini-2.5-flash-image"])
    );

    Ok(())
}

#[laravel::test(app = with_blog_ai_sessions)]
async fn blog_ai_autofill_and_cover_support_both_raster_upload_and_studio_fallback(
    app: Application,
) -> laravel::Result<()> {
    let (tok_owner, tok_editor, _tok_staff) = seed_blog_ai_actors().await?;
    configure_router(&app, &tok_owner).await;

    let now = laravel::now().timestamp();
    db::query!(
        "INSERT INTO blog_posts (
            id, slug, locale, title, description, body_html, publish_date,
            category, tags, author, status, created_at, updated_at
         ) VALUES (
            {BLOG_POST_ID}::uuid, 'panduan-kecepatan-website', 'id',
            'Panduan Kecepatan Website 2026', 'Optimasi Core Web Vitals untuk bisnis.',
            '<p>Isi awal</p>', {now}, 'Web Development', '[\"SEO\",\"Performa\"]'::jsonb,
            'Ekalliptus Digital', 'published', {now}, {now}
         )"
    )
    .insert()
    .await?;

    let fake_png = make_fake_png_b64();
    let _http = client::fake()
        .with("router.example.test/v1/models", |_req: &client::Request| {
            client::response().json(json!({
                "data": [{ "id": "glm/glm-5.3-flash" }]
            }))
        })
        .with("router.example.test/v1/chat/completions", |req: &client::Request| {
            let req_data = req.data();
            let sys = req_data["messages"][0]["content"].as_str().unwrap_or("");
            if sys.contains("art director editorial studio") {
                client::response().json(json!({
                    "choices": [{
                        "finish_reason": "stop",
                        "message": {
                            "content": r#"{"eyebrow":"WEB PERFORMA","headline":"Panduan Kecepatan Website","subtitle":"Tingkatkan Core Web Vitals untuk konversi.","motif":"code-speed","palette":"amber","accent_chips":["Core Web Vitals","SEO 2026"],"metric_badge":"SCORE 99","image_alt":"Ilustrasi performa website cepat","image_prompt":"Minimalist glowing speedometer geometric server artwork"}"#
                        }
                    }]
                }))
            } else {
                client::response().json(json!({
                    "choices": [{
                        "finish_reason": "stop",
                        "message": {
                            "content": r#"{"title":"Cara Optimasi Website — Cepat","slug":"Cara Optimasi Website Cepat","category":"Web Development","description":"Panduan lengkap meningkatkan speed website modern.","body_html":"<h2>Audit Performa</h2><p>Gunakan caching edge dan optimasi gambar modern WebP untuk hasil terbaik.</p>","tags":["Performa","Web"],"image_alt":"Diagram optimasi kecepatan web","seo_meta_title":"Optimasi Speed Website | Ekalliptus","seo_meta_description":"Tips meningkatkan kecepatan website untuk SEO."}"#
                        }
                    }]
                }))
            }
        })
        .with(
            "router.example.test/v1/images/generations",
            move |req: &client::Request| {
                assert_eq!(req.data()["model"], "black-forest-labs/flux-1-schnell");
                client::response().json(json!({
                    "data": [{ "b64_json": fake_png }]
                }))
            },
        )
        .with("supabase.internal.test/storage/v1/object/sign/*", |req: &client::Request| {
            let path = req.url().split("/storage/v1").nth(1).unwrap_or("");
            client::response().json(json!({ "url": format!("http://supabase-envoy:8000{path}?token=covsigned") }))
        })
        .with("supabase.internal.test/storage/v1/object/*", |_req: &client::Request| {
            client::response().json(json!({ "Key": "assets/blog/generated.png" }))
        });

    // 1. AI Blog Autofill
    let auto_res = app
        .post(format!("{AI_BASE}/blog-autofill"))
        .token(&tok_editor)
        .json(json!({ "brief": "Cara meningkatkan kecepatan website modern untuk UMKM" }))
        .await;
    auto_res.assert_ok();
    let auto_body = auto_res.json();
    assert_eq!(auto_body["ok"], true);
    assert_eq!(auto_body["draft"]["slug"], "cara-optimasi-website-cepat");
    assert!(!auto_body["draft"]["title"].as_str().unwrap().contains('\u{2014}'));

    // 2. Auto fallback to AI Studio when router only has text models
    let studio_res = app
        .post(format!("{AI_BASE}/blog-cover"))
        .token(&tok_editor)
        .json(json!({
            "title": "Panduan Kecepatan Website 2026",
            "category": "Web Development",
            "mode": "auto",
            "theme": "dark"
        }))
        .await;
    studio_res.assert_ok();
    let studio_body = studio_res.json();
    assert_eq!(studio_body["ok"], true);
    assert_eq!(studio_body["mode"], "ai_studio");
    assert_eq!(studio_body["art_direction"]["motif"], "code-speed");
    assert!(studio_body["svg"].as_str().unwrap().starts_with("<svg"));

    // 3. Explicit raster AI image generation + apply_to_post updates blog_posts.image_key
    let raster_res = app
        .post(format!("{AI_BASE}/blog-cover"))
        .token(&tok_editor)
        .json(json!({
            "post_id": BLOG_POST_ID,
            "mode": "raster",
            "model_override": "black-forest-labs/flux-1-schnell",
            "apply_to_post": true
        }))
        .await;
    raster_res.assert_ok();
    let raster_body = raster_res.json();
    assert_eq!(raster_body["ok"], true);
    assert_eq!(raster_body["mode"], "raster_ai");
    let uploaded_key = raster_body["image_key"].as_str().expect("image_key");
    assert!(uploaded_key.starts_with(&format!("blog/{EMP_EDITOR}/")));
    assert!(uploaded_key.ends_with(".png"));

    let saved_key = db::query!("SELECT image_key FROM blog_posts WHERE id = {BLOG_POST_ID}::uuid")
        .scalar::<Option<String>>()
        .await?
        .flatten();
    assert_eq!(saved_key.as_deref(), Some(uploaded_key));

    Ok(())
}
