mod support;

use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

const PUBLIC_PORTFOLIO: &str = "/api/public/portfolio";

const PF_1: &str = "00000000-0000-4000-8000-00000000d101";
const PF_2: &str = "00000000-0000-4000-8000-00000000d102";
const PF_DRAFT: &str = "00000000-0000-4000-8000-00000000d103";

fn with_public_portfolio_sessions() -> Application {
    support::sessions_builder(&[
        ("SUPABASE_INTERNAL_URL", "http://supabase.internal.test"),
        ("SUPABASE_SERVICE_ROLE_KEY", "service-role-secret"),
        ("PUBLIC_API_BASE_URL", "https://erp-api.ekalliptus.com"),
    ])
    .create()
}

async fn seed_portfolio_projects() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO portfolio_projects (
            id, slug, title, tagline, summary, category, offer_type, availability_status,
            price_type, price_amount, original_price_amount, demo_url,
            cover_image_key, cover_image_url, gallery_image_keys, gallery_image_urls,
            tech_stack, highlights, whatsapp_prefill, is_featured, is_published, sort_order, published_at
         ) VALUES
         (
            {PF_1}::uuid, 'pos-kasir-web', 'POS Kasir Web', 'Kasir cepat', 'Ringkasan', 'web_mobile', 'hybrid', 'available',
            'fixed', 3500000, 4500000, 'https://demo.ekalliptus.com',
            'portfolio/emp-1/cover.webp', 'https://fallback.example/cover.png',
            '[\"bad-key/nope.png\", \"portfolio/emp-1/gal1.png\"]'::jsonb, '[\"https://cdn.ekalliptus.com/ext.jpg\"]'::jsonb,
            '[\"Rust\", \"Vue\"]'::jsonb, '[\"Realtime\"]'::jsonb, 'Halo Ekalliptus', true, true, 1, '2026-12-03T10:00:00Z'::timestamptz
         ),
         (
            {PF_2}::uuid, 'erp-gudang', 'ERP Gudang', 'Stok gudang', 'Ringkasan ERP', 'erp_system', 'custom_similar', 'custom_only',
            'negotiable', null, null, null,
            null, 'https://cdn.ekalliptus.com/erp.png',
            '[]'::jsonb, '[]'::jsonb,
            '[\"Postgres\"]'::jsonb, '[\"Audit trail\"]'::jsonb, null, false, true, 5, '2026-12-02T10:00:00Z'::timestamptz
         ),
         (
            {PF_DRAFT}::uuid, 'draft-rahasia', 'Draft Rahasia', '', '', 'website', 'hybrid', 'available',
            'negotiable', null, null, null,
            'portfolio/emp-1/draft.webp', null,
            '[]'::jsonb, '[]'::jsonb,
            '[]'::jsonb, '[]'::jsonb, null, true, false, 0, null
         )"
    )
    .insert()
    .await?;

    Ok(())
}

#[laravel::test(app = with_public_portfolio_sessions)]
async fn public_portfolio_lists_published_filters_hides_internal_fields_and_serves_slug_detail(
    app: Application,
) -> laravel::Result<()> {
    seed_portfolio_projects().await?;

    let list_res = app.get(PUBLIC_PORTFOLIO).await;
    list_res.assert_ok();
    list_res.assert_header("cache-control", "public, max-age=30, s-maxage=60");
    let body = list_res.json();
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 2);

    let first = &items[0];
    assert_eq!(first["id"], PF_1);
    assert_eq!(first["slug"], "pos-kasir-web");
    assert_eq!(first["price_amount"], "3500000");
    assert_eq!(first["original_price_amount"], "4500000");
    assert_eq!(
        first["cover_image_url"],
        format!("https://erp-api.ekalliptus.com/api/public/portfolio/media/{PF_1}/cover")
    );
    // Slot 0 was unsafe ("bad-key/nope.png"), so slot 1 preserves its original index `/1` before external URL.
    assert_eq!(
        first["gallery_image_urls"],
        json!([
            format!("https://erp-api.ekalliptus.com/api/public/portfolio/media/{PF_1}/1"),
            "https://cdn.ekalliptus.com/ext.jpg"
        ])
    );
    // Internal keys and metadata must never be exposed publicly.
    assert!(first.get("cover_image_key").is_none());
    assert!(first.get("gallery_image_keys").is_none());
    assert!(first.get("is_published").is_none());
    assert!(first.get("created_by").is_none());

    // Fallback external cover URL when cover_image_key is null
    assert_eq!(items[1]["cover_image_url"], "https://cdn.ekalliptus.com/erp.png");

    // Unknown category returns empty array with 200 and cache header (matching Node)
    let bad_cat = app.get(format!("{PUBLIC_PORTFOLIO}?category=bogus")).await;
    bad_cat.assert_ok();
    bad_cat.assert_header("cache-control", "public, max-age=30, s-maxage=60");
    assert_eq!(bad_cat.json(), json!({ "items": [] }));

    // Featured filter & limit clamping
    let featured = app.get(format!("{PUBLIC_PORTFOLIO}?featured=true&limit=1")).await;
    featured.assert_ok();
    assert_eq!(featured.json()["items"].as_array().unwrap().len(), 1);
    assert_eq!(featured.json()["items"][0]["id"], PF_1);

    // Slug detail routes
    app.get(format!("{PUBLIC_PORTFOLIO}/pos-kasir-web"))
        .await
        .assert_ok()
        .assert_header("cache-control", "public, max-age=30, s-maxage=60");
    app.get(format!("{PUBLIC_PORTFOLIO}/draft-rahasia"))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Project portofolio tidak ditemukan." }));
    app.get(format!("{PUBLIC_PORTFOLIO}/Invalid_Slug!!"))
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test(app = with_public_portfolio_sessions)]
async fn public_portfolio_media_redirects_to_signed_url_and_blocks_draft_or_bad_slots(
    app: Application,
) -> laravel::Result<()> {
    seed_portfolio_projects().await?;

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/*",
        |req: &client::Request| {
            assert_eq!(req.data()["expiresIn"], 900);
            let path = req.url().split("/storage/v1").nth(1).unwrap_or("");
            client::response().json(json!({ "url": format!("http://supabase-envoy:8000{path}?token=pubdl") }))
        },
    );

    app.get(format!("{PUBLIC_PORTFOLIO}/media/bukan-uuid/cover"))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Media portofolio tidak ditemukan." }));

    app.get(format!("{PUBLIC_PORTFOLIO}/media/{PF_DRAFT}/cover"))
        .await
        .assert_not_found();

    // Slot 0 has invalid object key -> 404
    app.get(format!("{PUBLIC_PORTFOLIO}/media/{PF_1}/0"))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Media portofolio tidak tersedia." }));

    // Out of bounds / unsupported slot -> 404
    app.get(format!("{PUBLIC_PORTFOLIO}/media/{PF_1}/8"))
        .await
        .assert_not_found();

    let cover_res = app.get(format!("{PUBLIC_PORTFOLIO}/media/{PF_1}/cover")).await;
    cover_res.assert_status(302);
    cover_res.assert_header("cache-control", "public, max-age=300, s-maxage=300");
    cover_res.assert_header(
        "location",
        "https://supabase.ekalliptus.com/storage/v1/object/sign/assets/portfolio/emp-1/cover.webp?token=pubdl",
    );

    let gal_res = app.get(format!("{PUBLIC_PORTFOLIO}/media/{PF_1}/1")).await;
    gal_res.assert_status(302);
    gal_res.assert_header(
        "location",
        "https://supabase.ekalliptus.com/storage/v1/object/sign/assets/portfolio/emp-1/gal1.png?token=pubdl",
    );

    Ok(())
}

#[laravel::test(app = with_public_portfolio_sessions)]
async fn public_portfolio_enforces_ip_rate_limit_120_per_minute(app: Application) -> laravel::Result<()> {
    seed_portfolio_projects().await?;

    let ip = "198.51.100.25";
    for _ in 0..120 {
        app.get(PUBLIC_PORTFOLIO)
            .header("cf-ray", "test-ray")
            .header("cf-connecting-ip", ip)
            .await
            .assert_ok();
    }

    app.get(PUBLIC_PORTFOLIO)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", ip)
        .await
        .assert_status(429)
        .assert_exact_json(json!({ "error": "Terlalu banyak permintaan. Coba lagi sebentar." }));

    app.get(PUBLIC_PORTFOLIO)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.26")
        .await
        .assert_ok();

    app.travel(61.seconds());
    app.get(PUBLIC_PORTFOLIO)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", ip)
        .await
        .assert_ok();

    Ok(())
}
