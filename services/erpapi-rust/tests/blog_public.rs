mod support;

use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::json;

const PUBLIC_BLOG: &str = "/api/public/blog";

const BLOG_1: &str = "00000000-0000-4000-8000-00000000e101";
const BLOG_2: &str = "00000000-0000-4000-8000-00000000e102";
const BLOG_DRAFT: &str = "00000000-0000-4000-8000-00000000e103";
const BLOG_NOINDEX: &str = "00000000-0000-4000-8000-00000000e104";

fn with_public_blog_sessions() -> Application {
    support::sessions_builder(&[
        ("SUPABASE_INTERNAL_URL", "http://supabase.internal.test"),
        ("SUPABASE_SERVICE_ROLE_KEY", "service-role-secret"),
        ("PUBLIC_API_BASE_URL", "https://erp-api.ekalliptus.com"),
    ])
    .create()
}

async fn seed_blog_posts() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO blog_posts (
            id, slug, locale, title, description, body_html, publish_date,
            category, tags, author, image_key, image, image_alt, featured,
            seo_meta_title, seo_meta_description, seo_noindex, status
         ) VALUES
         (
            {BLOG_1}::uuid, 'panduan-nuxt-cloudflare', 'id', 'Panduan Nuxt Cloudflare',
            'Ringkasan Nuxt di edge.', '<h2>Judul</h2><p>Isi lengkap Nuxt Cloudflare.</p>',
            '2026-12-05T10:00:00Z'::timestamptz, 'Web Development',
            '[\"Nuxt\", \"SEO\"]'::jsonb, 'Haikal', 'blog/emp-1/cover.webp', null,
            'Ilustrasi Nuxt', true, 'Panduan Nuxt SEO', 'Meta Nuxt Cloudflare', false, 'published'
         ),
         (
            {BLOG_2}::uuid, 'optimasi-postgres-rust', 'id', 'Optimasi Postgres & Rust',
            'Tips query cepat.', '<p>Isi Postgres & Rust.</p>',
            '2026-12-03T10:00:00Z'::timestamptz, 'Tips & Tutorial',
            '[\"Postgres\", \"Rust\"]'::jsonb, 'Ekalliptus Digital', null, '/blog/kecepatan-website.svg',
            'Kecepatan Web', false, null, null, false, 'published'
         ),
         (
            {BLOG_DRAFT}::uuid, 'draft-belum-tayang', 'id', 'Draft Rahasia',
            'Draft', '<p>Jangan tampil.</p>',
            '2026-12-06T10:00:00Z'::timestamptz, 'Web Development',
            '[\"Draft\"]'::jsonb, 'Ekalliptus Digital', null, '/blog/placeholder.svg',
            null, true, null, null, false, 'draft'
         ),
         (
            {BLOG_NOINDEX}::uuid, 'artikel-tersembunyi', 'id', 'Artikel Noindex',
            'Tersembunyi dari listing.', '<p>Noindex body.</p>',
            '2026-12-04T10:00:00Z'::timestamptz, 'Web Development',
            '[\"SEO\"]'::jsonb, 'Ekalliptus Digital', null, '/blog/placeholder.svg',
            null, false, null, null, true, 'published'
         )"
    )
    .insert()
    .await?;

    Ok(())
}

#[laravel::test(app = with_public_blog_sessions)]
async fn public_blog_lists_published_filters_by_tag_and_serves_slug_detail(app: Application) -> laravel::Result<()> {
    seed_blog_posts().await?;

    let list_res = app.get(PUBLIC_BLOG).await;
    list_res.assert_ok();
    list_res.assert_header("cache-control", "public, max-age=30, s-maxage=60");
    let items = list_res.json()["items"].as_array().expect("items array").clone();
    assert_eq!(items.len(), 2);

    // Latest first, omits body_html when include_body is omitted, resolves image_key proxy URL.
    assert_eq!(items[0]["slug"], "panduan-nuxt-cloudflare");
    assert_eq!(items[0]["body_html"], "");
    assert_eq!(
        items[0]["image"],
        format!("https://erp-api.ekalliptus.com/api/public/blog/media/{BLOG_1}")
    );
    assert_eq!(items[1]["slug"], "optimasi-postgres-rust");
    assert_eq!(items[1]["image"], "/blog/kecepatan-website.svg");

    // Case-insensitive tag filter works without returning noindex or draft posts.
    let tag_res = app.get("/api/public/blog?locale=id&tag=seo").await;
    tag_res.assert_ok();
    let tag_json = tag_res.json();
    let tag_items = tag_json["items"].as_array().expect("tag items");
    assert_eq!(tag_items.len(), 1);
    assert_eq!(tag_items[0]["slug"], "panduan-nuxt-cloudflare");

    // Full slug detail includes complete body_html.
    let detail_res = app.get("/api/public/blog/panduan-nuxt-cloudflare?locale=id").await;
    detail_res.assert_ok();
    detail_res.assert_header("cache-control", "public, max-age=60, s-maxage=120");
    assert_eq!(
        detail_res.json()["item"]["body_html"],
        "<h2>Judul</h2><p>Isi lengkap Nuxt Cloudflare.</p>"
    );

    // Draft slug must return 404 publicly.
    app.get("/api/public/blog/draft-belum-tayang?locale=id")
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test(app = with_public_blog_sessions)]
async fn public_blog_media_redirects_to_signed_storage_url(app: Application) -> laravel::Result<()> {
    seed_blog_posts().await?;

    let _storage = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/*",
        |req: &client::Request| {
            let path = req.url().split("/storage/v1").nth(1).unwrap_or("");
            client::response().json(json!({ "url": format!("http://supabase-envoy:8000{path}?token=signed123") }))
        },
    );

    let media_res = app.get(format!("/api/public/blog/media/{BLOG_1}")).await;
    media_res.assert_status(302);
    media_res.assert_header(
        "location",
        "https://supabase.ekalliptus.com/storage/v1/object/sign/assets/blog/emp-1/cover.webp?token=signed123",
    );

    // Draft article media must return 404.
    app.get(format!("/api/public/blog/media/{BLOG_DRAFT}"))
        .await
        .assert_not_found();

    Ok(())
}
