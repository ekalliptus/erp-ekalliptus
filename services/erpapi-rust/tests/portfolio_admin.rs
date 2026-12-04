mod support;

use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const ADMIN_PORTFOLIO: &str = "/api/portfolio";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000c101";
const ROLE_VIEWER: &str = "00000000-0000-4000-8000-00000000c102";
const ROLE_UPDATER: &str = "00000000-0000-4000-8000-00000000c103";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000c104";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000c111";
const EMP_VIEWER: &str = "00000000-0000-4000-8000-00000000c112";
const EMP_UPDATER: &str = "00000000-0000-4000-8000-00000000c113";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000c114";

struct Actors {
    owner: String,
    viewer: String,
    updater: String,
    staff: String,
}

fn with_portfolio_sessions() -> Application {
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
         ({ROLE_VIEWER}::uuid, 'portfolio_viewer', 'Portfolio Viewer'),
         ({ROLE_UPDATER}::uuid, 'portfolio_updater', 'Portfolio Updater'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for action in ["view", "create", "update", "delete"] {
        db::query!("INSERT INTO permissions (module, action) VALUES ('portfolio', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
    }

    for (role_id, actions) in [(ROLE_VIEWER, &["view"][..]), (ROLE_UPDATER, &["view", "update"][..])] {
        for &action in actions {
            db::query!(
                "INSERT INTO role_permissions (role_id, permission_id)
                 SELECT {role_id}::uuid, id FROM permissions WHERE module = 'portfolio' AND action = {action}"
            )
            .insert()
            .await?;
        }
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'pf-owner', 'EK-PF1', 'Portfolio Owner', 'pfowner@example.test'),
         ({EMP_VIEWER}::uuid, {ROLE_VIEWER}::uuid, 'pf-viewer', 'EK-PF2', 'Portfolio Viewer', 'pfviewer@example.test'),
         ({EMP_UPDATER}::uuid, {ROLE_UPDATER}::uuid, 'pf-updater', 'EK-PF3', 'Portfolio Updater', 'pfupd@example.test'),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'pf-staff', 'EK-PF4', 'Portfolio Staff', 'pfstaff@example.test')"
    )
    .insert()
    .await?;

    Ok(Actors {
        owner: support::session_token("pf-owner").await,
        viewer: support::session_token("pf-viewer").await,
        updater: support::session_token("pf-updater").await,
        staff: support::session_token("pf-staff").await,
    })
}

fn fake_storage_signing() -> client::HttpFake {
    client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/sign/*",
            |req: &client::Request| {
                let path = req.url().split("/storage/v1").nth(1).unwrap_or("");
                client::response().json(json!({ "url": format!("http://supabase-envoy:8000{path}?token=signed") }))
            },
        )
        .with(
            "supabase.internal.test/storage/v1/object/*",
            |_req: &client::Request| client::response().json(json!({ "Key": "assets/portfolio/mock.jpg" })),
        )
}

#[laravel::test(app = with_portfolio_sessions)]
async fn portfolio_admin_auth_and_rbac_gates(app: Application) -> laravel::Result<()> {
    let actors = seed_actors().await?;
    let fake_id = "00000000-0000-4000-8000-00000000c999";

    app.get(ADMIN_PORTFOLIO).await.assert_unauthorized();
    app.post(ADMIN_PORTFOLIO).json(json!({})).await.assert_unauthorized();
    app.post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
        .json(json!({}))
        .await
        .assert_unauthorized();
    app.patch(format!("{ADMIN_PORTFOLIO}/{fake_id}"))
        .json(json!({}))
        .await
        .assert_unauthorized();
    app.delete(format!("{ADMIN_PORTFOLIO}/{fake_id}"))
        .await
        .assert_unauthorized();

    app.get(ADMIN_PORTFOLIO).token(&actors.staff).await.assert_forbidden();
    app.post(ADMIN_PORTFOLIO)
        .token(&actors.viewer)
        .json(json!({ "title": "Web Studio" }))
        .await
        .assert_forbidden();
    app.patch(format!("{ADMIN_PORTFOLIO}/{fake_id}"))
        .token(&actors.viewer)
        .json(json!({ "title": "Update" }))
        .await
        .assert_forbidden();
    app.delete(format!("{ADMIN_PORTFOLIO}/{fake_id}"))
        .token(&actors.updater)
        .await
        .assert_forbidden();
    app.post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
        .token(&actors.viewer)
        .json(json!({ "demo_url": "https://ekalliptus.com" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: Anda tidak memiliki izin membuat media portofolio."
        }));

    // Holder of portfolio:update passes capture-demo RBAC check and hits input validation (400).
    app.post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
        .token(&actors.updater)
        .json(json!({ "demo_url": "http://ekalliptus.com" }))
        .await
        .assert_bad_request();

    Ok(())
}

#[laravel::test(app = with_portfolio_sessions)]
async fn portfolio_create_normalizes_prices_slugs_validates_media_and_audits(app: Application) -> laravel::Result<()> {
    let actors = seed_actors().await?;
    let _http = fake_storage_signing();

    // Unsafe media key -> 400
    app.post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({
            "title": "Kasir Pro",
            "cover_image_key": "selfie/emp-1/photo.png"
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Cover object key portofolio tidak valid." }));

    app.post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({
            "title": "Kasir Pro",
            "gallery_image_keys": ["portfolio/emp-1/ok.png", "../bad.png"]
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Salah satu gallery object key portofolio tidak valid." }));

    // Title that yields < 2 alphanumeric chars for slug -> 400
    app.post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({ "title": "A!!" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Judul atau slug harus menghasilkan minimal 2 karakter alfanumerik."
        }));

    // Create fixed-price published item with cover + gallery keys & external gallery url
    let cover_key = "portfolio/emp-1/cover.webp";
    let gal_key = "portfolio/emp-1/gal1.png";
    let res1 = app
        .post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({
            "title": "Sistem Kasir & Gudang Modern! (v2)",
            "tagline": "POS & stok real-time",
            "summary": "Aplikasi web & Android.",
            "category": "web_mobile",
            "offer_type": "hybrid",
            "availability_status": "available",
            "price_type": "fixed",
            "price_amount": "4500000",
            "original_price_amount": 5500000,
            "client_name": "Retail",
            "delivery_estimate": "5 hari kerja",
            "demo_url": "https://demo.ekalliptus.com",
            "cover_image_key": cover_key,
            "gallery_image_keys": [gal_key],
            "gallery_image_urls": ["https://cdn.ekalliptus.com/shot.webp"],
            "tech_stack": ["React", "Rust"],
            "highlights": ["Offline first"],
            "is_featured": true,
            "is_published": true,
            "sort_order": 1
        }))
        .await;
    res1.assert_created();
    let item1 = &res1.json()["item"];
    assert_eq!(item1["slug"], "sistem-kasir-gudang-modern-v2");
    assert_eq!(item1["price_type"], "fixed");
    assert_eq!(item1["price_amount"], "4500000");
    assert_eq!(item1["original_price_amount"], "5500000");
    assert_eq!(
        item1["public_url"],
        "https://ekalliptus.com/id/portfolio/sistem-kasir-gudang-modern-v2"
    );
    assert!(
        item1["cover_preview_url"]
            .as_str()
            .unwrap()
            .starts_with("https://supabase.ekalliptus.com/storage/v1/object/sign/assets/portfolio/emp-1/cover.webp")
    );
    assert_eq!(item1["gallery_preview_urls"].as_array().unwrap().len(), 2);
    assert!(item1["published_at"].is_string());

    // Duplicate slug -> 409
    app.post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({
            "title": "Clone",
            "slug": "sistem-kasir-gudang-modern-v2"
        }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({
            "error": "Slug portofolio sudah digunakan oleh project lain."
        }));

    // Price normalization: starting_from with price 0/null coerces to negotiable + null amounts
    let res2 = app
        .post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({
            "title": "Konsultasi Custom API",
            "price_type": "starting_from",
            "price_amount": 0,
            "original_price_amount": 1000000,
            "is_published": false
        }))
        .await;
    res2.assert_created();
    let item2 = &res2.json()["item"];
    assert_eq!(item2["price_type"], "negotiable");
    assert_eq!(item2["price_amount"], Value::Null);
    assert_eq!(item2["original_price_amount"], Value::Null);
    assert_eq!(item2["published_at"], Value::Null);

    app.assert_database_has(
        "audit_logs",
        json!({
            "module": "portfolio",
            "action": "create_portfolio_project",
            "entity_id": item1["id"].as_str().unwrap()
        }),
    )
    .await;

    Ok(())
}

#[laravel::test(app = with_portfolio_sessions)]
async fn portfolio_admin_list_filters_searches_and_orders_correctly(app: Application) -> laravel::Result<()> {
    let actors = seed_actors().await?;
    let _http = fake_storage_signing();

    db::query!(
        "INSERT INTO portfolio_projects (slug, title, tagline, category, is_featured, is_published, sort_order) VALUES
         ('web-biasa', 'Website Biasa', 'Profil toko', 'website', false, true, 10),
         ('erp-featured', 'ERP Unggulan', 'Sistem stok', 'erp_system', true, true, 5),
         ('draft-app', 'Draft Mobile', 'Aplikasi gudang', 'mobile_app', false, false, 1)"
    )
    .insert()
    .await?;

    let all = app.get(ADMIN_PORTFOLIO).token(&actors.viewer).await;
    all.assert_ok();
    let all_items = all.json()["items"].as_array().unwrap().clone();
    assert_eq!(all_items.len(), 3);
    assert_eq!(all_items[0]["slug"], "erp-featured");

    let pub_only = app
        .get(format!("{ADMIN_PORTFOLIO}?status=published&category=erp_system"))
        .token(&actors.viewer)
        .await;
    pub_only.assert_ok();
    assert_eq!(pub_only.json()["items"].as_array().unwrap().len(), 1);

    let draft_q = app
        .get(format!("{ADMIN_PORTFOLIO}?status=draft&q=gudang"))
        .token(&actors.viewer)
        .await;
    draft_q.assert_ok();
    assert_eq!(draft_q.json()["items"][0]["slug"], "draft-app");

    // Admin list ignores unrecognized category instead of returning empty
    let unknown_cat = app
        .get(format!("{ADMIN_PORTFOLIO}?category=invalid_cat"))
        .token(&actors.viewer)
        .await;
    unknown_cat.assert_ok();
    assert_eq!(unknown_cat.json()["items"].as_array().unwrap().len(), 3);

    Ok(())
}

#[laravel::test(app = with_portfolio_sessions)]
async fn portfolio_patch_and_delete_preserve_omitted_clear_nulls_and_audit(app: Application) -> laravel::Result<()> {
    let actors = seed_actors().await?;
    let _http = fake_storage_signing();

    let created1 = app
        .post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({
            "title": "Project Pertama",
            "slug": "project-pertama",
            "price_type": "fixed",
            "price_amount": "2000000",
            "original_price_amount": "2500000",
            "client_name": "PT Maju",
            "is_published": false
        }))
        .await;
    created1.assert_created();
    let id1 = created1.json()["item"]["id"].as_str().unwrap().to_owned();

    app.post(ADMIN_PORTFOLIO)
        .token(&actors.owner)
        .json(json!({ "title": "Project Kedua", "slug": "project-kedua" }))
        .await
        .assert_created();

    let missing = "00000000-0000-4000-8000-00000000c999";
    app.patch(format!("{ADMIN_PORTFOLIO}/bukan-uuid"))
        .token(&actors.updater)
        .json(json!({ "title": "Valid" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "ID portofolio tidak valid." }));

    app.patch(format!("{ADMIN_PORTFOLIO}/{id1}"))
        .token(&actors.updater)
        .json(json!({}))
        .await
        .assert_bad_request();

    app.patch(format!("{ADMIN_PORTFOLIO}/{missing}"))
        .token(&actors.updater)
        .json(json!({ "title": "Valid" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Project portofolio tidak ditemukan." }));

    // Conflicting slug on patch -> 409
    app.patch(format!("{ADMIN_PORTFOLIO}/{id1}"))
        .token(&actors.updater)
        .json(json!({ "slug": "project-kedua" }))
        .await
        .assert_status(409);

    // Partial update: publish + clear client_name to null + drop price via negotiable
    let patched = app
        .patch(format!("{ADMIN_PORTFOLIO}/{id1}"))
        .token(&actors.updater)
        .json(json!({
            "client_name": null,
            "price_type": "negotiable",
            "is_published": true
        }))
        .await;
    patched.assert_ok();
    let p_item = &patched.json()["item"];
    assert_eq!(p_item["title"], "Project Pertama");
    assert_eq!(p_item["client_name"], Value::Null);
    assert_eq!(p_item["price_type"], "negotiable");
    assert_eq!(p_item["price_amount"], Value::Null);
    assert_eq!(p_item["original_price_amount"], Value::Null);
    assert!(p_item["published_at"].is_string());

    // Delete 400 / 404 / 200
    app.delete(format!("{ADMIN_PORTFOLIO}/bukan-uuid"))
        .token(&actors.owner)
        .await
        .assert_bad_request();
    app.delete(format!("{ADMIN_PORTFOLIO}/{missing}"))
        .token(&actors.owner)
        .await
        .assert_not_found();

    let deleted = app
        .delete(format!("{ADMIN_PORTFOLIO}/{id1}"))
        .token(&actors.owner)
        .await;
    deleted.assert_ok();
    assert_eq!(deleted.json(), json!({ "ok": true, "id": id1 }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "module": "portfolio",
            "action": "delete_portfolio_project",
            "entity_id": id1
        }),
    )
    .await;

    Ok(())
}

fn with_capture_sessions() -> Application {
    use std::net::{IpAddr, Ipv4Addr};
    support::sessions_builder(&[
        ("SUPABASE_INTERNAL_URL", "http://supabase.internal.test"),
        ("SUPABASE_SERVICE_ROLE_KEY", "service-role-secret"),
    ])
    .with_services(|services| {
        services.instance(app::actions::web_fetch::PublicDnsResolver::from_fn(|host| {
            if host == "ssrf-host.example.test" {
                Ok(vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))])
            } else {
                Ok(vec![IpAddr::V4(Ipv4Addr::new(104, 21, 45, 12))])
            }
        }));
        services.instance(app::actions::web_fetch::CaptureSleeper::noop());
    })
    .create()
}

fn fake_raster(header: &[u8], len: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; len];
    bytes[..header.len()].copy_from_slice(header);
    bytes
}

#[laravel::test(app = with_capture_sessions)]
async fn portfolio_capture_demo_enforces_ssrf_rate_limit_fallback_and_persists_assets(
    app: Application,
) -> laravel::Result<()> {
    let actors = seed_actors().await?;

    // Private DNS host rejected with 400 SSRF error BEFORE calling external providers.
    app.post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
        .token(&actors.updater)
        .json(json!({ "demo_url": "https://ssrf-host.example.test/app" }))
        .await
        .assert_bad_request();

    let png = fake_raster(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 4500);
    let jpg = fake_raster(&[0xff, 0xd8, 0xff, 0xe0], 4500);
    let mshots_calls = std::sync::atomic::AtomicUsize::new(0);
    let mshots_jpg = jpg.clone();
    let png_clone = png.clone();
    let og_png = png.clone();

    let _http = client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/sign/*",
            |req: &client::Request| {
                let path = req.url().split("/storage/v1").nth(1).unwrap_or("");
                client::response().json(json!({ "url": format!("http://supabase-envoy:8000{path}?token=cap") }))
            },
        )
        .with(
            "supabase.internal.test/storage/v1/object/*",
            |_req: &client::Request| client::response().json(json!({ "Key": "assets/portfolio/cap.jpg" })),
        )
        .with("saver.ekalliptus.com/", |_req: &client::Request| {
            client::response()
                .status(200)
                .header("content-type", "text/html; charset=utf-8")
                .body(concat!(
                    "<html><head><title>EL-Saver</title>",
                    "<meta property=\"og:image\" content=\"/og-cover.png\" /></head>",
                    "<body><a href=\"/fitur\">Fitur</a></body></html>"
                ))
        })
        .with("saver.ekalliptus.com/og-cover.png", move |_req: &client::Request| {
            client::response()
                .status(200)
                .header("content-type", "image/png")
                .body(og_png.clone())
        })
        .with("s0.wp.com/mshots/v1/*", move |req: &client::Request| {
            if req.url().contains("w%3D480") || req.url().contains("w=480") {
                // Force mobile capture to fall back from mShots to Microlink.
                return client::response().status(502).body("mobile busy");
            }
            let n = mshots_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if n < 3 {
                client::response().status(307).body("")
            } else {
                client::response()
                    .status(200)
                    .header("content-type", "image/jpeg")
                    .body(mshots_jpg.clone())
            }
        })
        .with("api.microlink.io/*", |_req: &client::Request| {
            client::response().json(json!({
                "status": "success",
                "data": { "screenshot": { "url": "https://iad.microlink.io/mobile-shot.png" } }
            }))
        })
        .with("iad.microlink.io/mobile-shot.png", move |_req: &client::Request| {
            client::response()
                .status(200)
                .header("content-type", "image/png")
                .body(png_clone.clone())
        });

    let res = app
        .post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
        .token(&actors.updater)
        .json(json!({
            "demo_url": "https://saver.ekalliptus.com/",
            "variants": ["desktop", "mobile"],
            "include_subpage": true,
            "include_og_image": true
        }))
        .await;
    res.assert_ok();
    let body = res.json();
    assert_eq!(body["demo_url"], "https://saver.ekalliptus.com/");
    assert_eq!(body["hostname"], "saver.ekalliptus.com");
    assert_eq!(body["desktop"]["ok"], true);
    assert_eq!(body["desktop"]["provider"], "mshots");
    assert!(
        body["desktop"]["object_key"]
            .as_str()
            .unwrap()
            .starts_with(&format!("portfolio/{EMP_UPDATER}/"))
    );
    assert_eq!(body["mobile"]["ok"], true);
    assert_eq!(body["mobile"]["provider"], "microlink");
    assert!(
        body["mobile"]["data_url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    assert_eq!(body["subpage"]["ok"], true);
    assert_eq!(body["subpage"]["source_url"], "https://saver.ekalliptus.com/fitur");
    assert_eq!(body["og_image"]["ok"], true);
    assert_eq!(body["og_image"]["provider"], "og_image");

    app.assert_database_has(
        "audit_logs",
        json!({
            "module": "portfolio",
            "action": "capture_portfolio_demo",
            "entity_id": body["desktop"]["object_key"].as_str().unwrap()
        }),
    )
    .await;

    // Rate limit 12 per minute per employee (1 bad SSRF + 1 success = 2 used; 10 more -> 12, 13th -> 429).
    for _ in 0..10 {
        app.post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
            .token(&actors.updater)
            .json(json!({ "demo_url": "https://ssrf-host.example.test/app" }))
            .await
            .assert_bad_request();
    }
    app.post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
        .token(&actors.updater)
        .json(json!({ "demo_url": "https://saver.ekalliptus.com/" }))
        .await
        .assert_status(429);

    app.travel(laravel::time::ToSpan::seconds(61));
    app.post(format!("{ADMIN_PORTFOLIO}/capture-demo"))
        .token(&actors.updater)
        .json(json!({ "demo_url": "https://ssrf-host.example.test/app" }))
        .await
        .assert_bad_request();

    Ok(())
}
