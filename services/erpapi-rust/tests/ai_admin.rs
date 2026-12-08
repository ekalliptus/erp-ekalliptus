mod support;

use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};

const AI_BASE: &str = "/api/ai";

const ROLE_AI_ADMIN: &str = "00000000-0000-4000-8000-00000000a101";
const ROLE_AI_VIEWER: &str = "00000000-0000-4000-8000-00000000a102";
const ROLE_PORTFOLIO: &str = "00000000-0000-4000-8000-00000000a103";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000a104";

const EMP_ADMIN: &str = "00000000-0000-4000-8000-00000000a111";
const EMP_VIEWER: &str = "00000000-0000-4000-8000-00000000a112";
const EMP_PORTFOLIO: &str = "00000000-0000-4000-8000-00000000a113";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000a114";

fn with_ai_sessions() -> Application {
    use std::net::{IpAddr, Ipv4Addr};
    support::sessions_builder(&[("AI_ENCRYPTION_KEY", "test-master-secret-32-chars-minimum")])
        .with_services(|services| {
            services.instance(app::actions::web_fetch::PublicDnsResolver::from_fn(|_host| {
                Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
            }));
        })
        .create()
}

async fn seed_ai_actors() -> laravel::Result<(String, String, String, String)> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_AI_ADMIN}::uuid, 'owner', 'Owner'),
         ({ROLE_AI_VIEWER}::uuid, 'ai_viewer', 'AI Viewer'),
         ({ROLE_PORTFOLIO}::uuid, 'portfolio_editor', 'Portfolio Editor'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for (module, action) in [
        ("ai", "view"),
        ("ai", "update"),
        ("portfolio", "create"),
        ("portfolio", "update"),
    ] {
        db::query!("INSERT INTO permissions (module, action) VALUES ({module}, {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
    }

    for (role_id, module, action) in [
        (ROLE_AI_ADMIN, "ai", "view"),
        (ROLE_AI_ADMIN, "ai", "update"),
        (ROLE_AI_VIEWER, "ai", "view"),
        (ROLE_PORTFOLIO, "portfolio", "create"),
    ] {
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {role_id}::uuid, id FROM permissions WHERE module = {module} AND action = {action}"
        )
        .insert()
        .await?;
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({EMP_ADMIN}::uuid, {ROLE_AI_ADMIN}::uuid, 'ai-admin', 'EK-A01', 'AI Admin', 'aiadmin@example.test'),
         ({EMP_VIEWER}::uuid, {ROLE_AI_VIEWER}::uuid, 'ai-viewer', 'EK-A02', 'AI Viewer', 'aiviewer@example.test'),
         ({EMP_PORTFOLIO}::uuid, {ROLE_PORTFOLIO}::uuid, 'ai-portfolio', 'EK-A03', 'AI Portfolio', 'aiport@example.test'),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'ai-staff', 'EK-A04', 'AI Staff', 'aistaff@example.test')"
    )
    .insert()
    .await?;

    Ok((
        support::session_token("ai-admin").await,
        support::session_token("ai-viewer").await,
        support::session_token("ai-portfolio").await,
        support::session_token("ai-staff").await,
    ))
}

#[laravel::test(app = with_ai_sessions)]
async fn ai_admin_auth_and_rbac_gates(app: Application) -> laravel::Result<()> {
    let (_tok_admin, tok_viewer, tok_portfolio, tok_staff) = seed_ai_actors().await?;

    app.get(format!("{AI_BASE}/config")).await.assert_unauthorized();
    app.put(format!("{AI_BASE}/config"))
        .json(json!({}))
        .await
        .assert_unauthorized();
    app.post(format!("{AI_BASE}/test"))
        .json(json!({}))
        .await
        .assert_unauthorized();
    app.get(format!("{AI_BASE}/logs")).await.assert_unauthorized();
    app.post(format!("{AI_BASE}/portfolio-autofill"))
        .json(json!({}))
        .await
        .assert_unauthorized();

    app.get(format!("{AI_BASE}/config"))
        .token(&tok_staff)
        .await
        .assert_forbidden();
    app.get(format!("{AI_BASE}/logs"))
        .token(&tok_staff)
        .await
        .assert_forbidden();
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_viewer)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.post(format!("{AI_BASE}/test"))
        .token(&tok_viewer)
        .json(json!({ "feature_key": "consult", "prompt": "halo" }))
        .await
        .assert_forbidden();

    app.post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_staff)
        .json(json!({ "brief": "Project web company profile" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: memerlukan izin portfolio atau ai:update untuk auto-fill AI."
        }));
    app.post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_viewer)
        .json(json!({ "brief": "Project web company profile" }))
        .await
        .assert_forbidden();

    // Holder of portfolio:create passes RBAC gate and hits input/config validation instead of 403 RBAC.
    app.post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_portfolio)
        .json(json!({ "brief": "hi", "title": "" }))
        .await
        .assert_bad_request();

    Ok(())
}

#[laravel::test(app = with_ai_sessions)]
async fn ai_config_seeds_defaults_encrypts_masks_shares_and_audits(app: Application) -> laravel::Result<()> {
    let (tok_admin, tok_viewer, _tok_portfolio, _tok_staff) = seed_ai_actors().await?;

    let res = app.get(format!("{AI_BASE}/config")).token(&tok_viewer).await;
    res.assert_ok();
    let body = res.json();
    assert_eq!(body["presets"]["zai"]["defaultModel"], "glm-4.5-air");
    assert_eq!(
        body["presets"]["openrouter"]["endpoint"],
        "https://openrouter.ai/api/v1/chat/completions"
    );
    assert_eq!(body["configs"]["consult"]["feature_key"], "consult");
    assert_eq!(body["configs"]["consult"]["has_api_key"], false);
    assert_eq!(body["configs"]["consult"]["api_key_masked"], "");
    assert_eq!(body["configs"]["consult"]["temperature"], 0.7);
    assert_eq!(body["configs"]["consult"]["max_tokens"], 512);
    assert_eq!(body["configs"]["portfolio_autofill"]["use_shared_key"], true);
    assert_eq!(body["configs"]["blog_autofill"]["feature_key"], "blog_autofill");
    assert_eq!(body["configs"]["blog_cover"]["feature_key"], "blog_cover");
    app.assert_database_count("ai_feature_configs", 4).await;

    // Custom provider requires HTTPS custom_endpoint unless shared key.
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "custom",
            "custom_endpoint": "",
            "model": "my-model",
            "system_prompt": "Prompt",
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_bad_request();

    // Private/SSRF endpoints must be rejected.
    for bad_url in [
        "http://api.openai.com/v1/chat/completions",
        "https://localhost/v1/chat",
        "https://127.0.0.1/v1/chat",
        "https://169.254.169.254/latest/meta-data",
        "https://user:pass@api.openai.com/v1",
        "https://api.openai.com:8443/v1",
    ] {
        app.put(format!("{AI_BASE}/config"))
            .token(&tok_admin)
            .json(json!({
                "feature_key": "consult",
                "is_enabled": true,
                "provider": "custom",
                "custom_endpoint": bad_url,
                "model": "my-model",
                "system_prompt": "Prompt",
                "temperature": 0.7,
                "max_tokens": 512
            }))
            .await
            .assert_bad_request();
    }

    // Valid update on consult with API key + em-dash sanitization + custom endpoint.
    let raw_key = "sk-proj-abc123456789xyz";
    let updated = app
        .put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "custom",
            "custom_endpoint": "https://router.ekalliptus.com/v1",
            "model": "glm/glm-5.3-flash",
            "api_key": raw_key,
            "system_prompt": "Halo \u{2014} sistem",
            "greeting_message": "Selamat datang \u{2014} eBot",
            "extra_instructions": "Fokus \u{2014} singkat",
            "temperature": 0.6,
            "max_tokens": 768
        }))
        .await;
    updated.assert_ok();
    let cfg = &updated.json()["config"];
    assert_eq!(cfg["has_api_key"], true);
    assert_eq!(cfg["api_key_masked"], "sk-p\u{2022}\u{2022}\u{2022}\u{2022}9xyz");
    assert_eq!(cfg["system_prompt"], "Halo ,  sistem");
    assert_eq!(cfg["greeting_message"], "Selamat datang ,  eBot");
    assert_eq!(cfg["extra_instructions"], "Fokus ,  singkat");
    assert!(cfg.get("api_key_encrypted").is_none());

    let stored_cipher = db::query!("SELECT api_key_encrypted FROM ai_feature_configs WHERE feature_key = 'consult'")
        .scalar::<String>()
        .await?
        .expect("encrypted key saved");
    assert!(stored_cipher.starts_with("v1:"));
    assert!(!stored_cipher.contains(raw_key));

    // Shared portfolio_autofill inherits consult provider/custom_endpoint.
    let shared_update = app
        .put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "portfolio_autofill",
            "is_enabled": true,
            "provider": "zai",
            "use_shared_key": true,
            "model": "glm-5.3-flash",
            "system_prompt": "JSON output",
            "temperature": 0.4,
            "max_tokens": 2048
        }))
        .await;
    shared_update.assert_ok();
    let shared_cfg = &shared_update.json()["config"];
    assert_eq!(shared_cfg["provider"], "custom");
    assert_eq!(shared_cfg["custom_endpoint"], "https://router.ekalliptus.com/v1");
    assert_eq!(shared_cfg["use_shared_key"], true);

    // clear_api_key wipes encrypted & masked fields and logs audit api_key_changed = true.
    let cleared = app
        .put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "zai",
            "model": "glm-4.5-air",
            "clear_api_key": true,
            "system_prompt": "Bersih",
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await;
    cleared.assert_ok();
    assert_eq!(cleared.json()["config"]["has_api_key"], false);
    assert_eq!(cleared.json()["config"]["api_key_masked"], "");

    let audit_rows = db::query!(
        "SELECT after_data->>'api_key_changed' AS changed FROM audit_logs
         WHERE module = 'ai' AND action = 'update' AND entity_id = 'consult'
         ORDER BY created_at DESC LIMIT 1"
    )
    .scalar::<String>()
    .await?;
    assert_eq!(audit_rows.as_deref(), Some("true"));

    Ok(())
}

#[laravel::test(app = with_ai_sessions)]
async fn ai_test_connection_handles_missing_key_retry_on_length_errors_and_rate_limit(
    app: Application,
) -> laravel::Result<()> {
    let (tok_admin, _tok_viewer, _tok_portfolio, _tok_staff) = seed_ai_actors().await?;

    // Unconfigured API key -> 422
    app.post(format!("{AI_BASE}/test"))
        .token(&tok_admin)
        .json(json!({ "feature_key": "consult", "prompt": "Halo tes" }))
        .await
        .assert_status(422)
        .assert_exact_json(json!({
            "ok": false,
            "error": "API key AI belum tersimpan. Isi lalu simpan konfigurasi dahulu."
        }));

    // Configure consult with custom router and portfolio_autofill with use_shared_key.
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "custom",
            "custom_endpoint": "https://router.ekalliptus.com/v1",
            "model": "glm/glm-5.3-flash",
            "api_key": "sk-router-secret-1234",
            "system_prompt": "Asisten konsultasi",
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_ok();

    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "portfolio_autofill",
            "is_enabled": true,
            "provider": "zai",
            "use_shared_key": true,
            "model": "glm-5.3-flash",
            "system_prompt": "Penulis katalog",
            "temperature": 0.4,
            "max_tokens": 2048
        }))
        .await
        .assert_ok();

    // Portfolio test: first call hits finish_reason="length" with truncated JSON, retries at 4096 and parses preview!
    let http = client::fake().with(
        "router.ekalliptus.com/v1/chat/completions",
        client::sequence()
            .push(json!({
                "choices": [{
                    "finish_reason": "length",
                    "message": { "content": "{\"title\":\"Terpotong" }
                }],
                "usage": { "prompt_tokens": 20, "completion_tokens": 100, "total_tokens": 120 }
            }))
            .push(json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "content": "{\"title\":\"Kasir Cloud Pro\",\"slug\":\"kasir-cloud-pro\",\"category\":\"web_mobile\",\"tech_stack\":[\"Rust\",\"React\"]}" }
                }],
                "usage": { "prompt_tokens": 25, "completion_tokens": 80, "total_tokens": 105 }
            }))
            .push(client::response().status(500).body("upstream crash"))
            .when_empty(json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "content": "Halo dari eBot!" }
                }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 }
            })),
    );

    let autofill_res = app
        .post(format!("{AI_BASE}/test"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "portfolio_autofill",
            "prompt": "Buat draft untuk aplikasi kasir multi cabang"
        }))
        .await;
    autofill_res.assert_ok();
    let autofill_json = autofill_res.json();
    assert_eq!(autofill_json["ok"], true);
    assert_eq!(autofill_json["provider"], "custom");
    assert_eq!(autofill_json["model"], "glm/glm-5.3-flash");
    assert_eq!(autofill_json["parsed_preview"]["title"], "Kasir Cloud Pro");
    assert_eq!(autofill_json["usage"]["total_tokens"], 105);

    // Third call returns 500 -> handler responds 502 and records status='error'.
    let err_res = app
        .post(format!("{AI_BASE}/test"))
        .token(&tok_admin)
        .json(json!({ "feature_key": "consult", "prompt": "Tes gagal" }))
        .await;
    err_res.assert_status(502);
    assert_eq!(err_res.json()["ok"], false);
    assert!(err_res.json()["error"].as_str().unwrap().contains("HTTP 500"));

    // Switch consult to OpenRouter and verify headers + remaining rate-limit budget.
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "openrouter",
            "api_key": "sk-router-secret-1234",
            "model": "openai/gpt-4o-mini",
            "system_prompt": "Asisten OpenRouter",
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_ok();

    let _http_or = client::fake().with("openrouter.ai/api/v1/chat/completions", |req: &client::Request| {
        assert!(req.has_header("http-referer", "https://ekalliptus.com"));
        assert!(req.has_header("x-title", "Ekalliptus Digital"));
        assert!(req.has_header("authorization", "Bearer sk-router-secret-1234"));
        client::response().json(json!({
            "choices": [{ "finish_reason": "stop", "message": { "content": "Siap!" } }],
            "usage": { "prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7 }
        }))
    });

    // Calls 1..=3 were already made above; calls 4..=15 succeed, then 16th hits 429 rate limit.
    for _ in 0..12 {
        app.post(format!("{AI_BASE}/test"))
            .token(&tok_admin)
            .json(json!({ "feature_key": "consult", "prompt": "Tes kuota" }))
            .await
            .assert_ok();
    }
    app.post(format!("{AI_BASE}/test"))
        .token(&tok_admin)
        .json(json!({ "feature_key": "consult", "prompt": "Melebihi kuota" }))
        .await
        .assert_status(429);

    app.travel(61.seconds());
    app.post(format!("{AI_BASE}/test"))
        .token(&tok_admin)
        .json(json!({ "feature_key": "consult", "prompt": "Reset kuota" }))
        .await
        .assert_ok();

    http.assert_sent(|req| req.data()["max_tokens"] == 4096 && req.data()["model"] == "glm/glm-5.3-flash");
    Ok(())
}

#[laravel::test(app = with_ai_sessions)]
async fn ai_logs_filters_by_feature_clamps_limit_and_summarizes_7d(app: Application) -> laravel::Result<()> {
    let (_tok_admin, tok_viewer, _tok_portfolio, _tok_staff) = seed_ai_actors().await?;

    let now = laravel::now().timestamp();
    let eight_days_ago = laravel::now().minus(8.days()).timestamp();
    let two_days_ago = laravel::now().minus(2.days()).timestamp();
    let one_day_ago = laravel::now().minus(1.days()).timestamp();

    db::query!(
        "INSERT INTO ai_usage_logs (feature_key, provider, model, status, latency_ms, total_tokens, source, created_at) VALUES
         ('consult', 'zai', 'glm-4.5-air', 'ok', 100, 50, 'ekalliptus-web', {two_days_ago}),
         ('consult', 'zai', 'glm-4.5-air', 'handoff', 0, null, 'ekalliptus-web', {one_day_ago}),
         ('portfolio_autofill', 'openrouter', 'gpt-4o-mini', 'error', 200, 30, 'erp-portfolio', {now}),
         ('consult', 'zai', 'glm-4.5-air', 'fallback', 300, null, 'ekalliptus-web', {now}),
         ('consult', 'zai', 'glm-4.5-air', 'ok', 900, 999, 'ekalliptus-web', {eight_days_ago})"
    )
    .insert()
    .await?;

    let all_res = app.get(format!("{AI_BASE}/logs")).token(&tok_viewer).await;
    all_res.assert_ok();
    let body = all_res.json();
    assert_eq!(
        body["summary_7d"],
        json!({
            "total": 4,
            "success": 2,
            "failed": 2,
            "avg_latency_ms": 150,
            "total_tokens": 80
        })
    );
    assert_eq!(body["logs"].as_array().unwrap().len(), 5);

    let filtered = app
        .get(format!("{AI_BASE}/logs?feature=portfolio_autofill&limit=1"))
        .token(&tok_viewer)
        .await;
    filtered.assert_ok();
    let f_logs = filtered.json()["logs"].as_array().unwrap().clone();
    assert_eq!(f_logs.len(), 1);
    assert_eq!(f_logs[0]["feature_key"], "portfolio_autofill");

    let low_limit = app.get(format!("{AI_BASE}/logs?limit=0")).token(&tok_viewer).await;
    low_limit.assert_ok();
    assert_eq!(low_limit.json()["logs"].as_array().unwrap().len(), 1);

    Ok(())
}

#[laravel::test(app = with_ai_sessions)]
async fn ai_portfolio_autofill_checks_config_parses_draft_and_retries_length(app: Application) -> laravel::Result<()> {
    let (tok_admin, _tok_viewer, tok_portfolio, _tok_staff) = seed_ai_actors().await?;

    // Initialize default configs first.
    app.get(format!("{AI_BASE}/config")).token(&tok_admin).await.assert_ok();

    // Missing API key -> 422
    app.post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_portfolio)
        .json(json!({ "brief": "Aplikasi gudang dan POS retail" }))
        .await
        .assert_status(422);

    // Disable portfolio_autofill -> 403
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "portfolio_autofill",
            "is_enabled": false,
            "provider": "openai",
            "use_shared_key": false,
            "model": "gpt-4o-mini",
            "api_key": "sk-openai-autofill-9999",
            "system_prompt": "Penulis katalog",
            "temperature": 0.4,
            "max_tokens": 2048
        }))
        .await
        .assert_ok();

    app.post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_portfolio)
        .json(json!({ "brief": "Aplikasi gudang dan POS retail" }))
        .await
        .assert_forbidden();

    // Enable and test full draft parsing + em-dash removal + think tag strip + trailing comma + fallback demo url.
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "portfolio_autofill",
            "is_enabled": true,
            "provider": "zai",
            "use_shared_key": false,
            "model": "glm-4.5-air",
            "api_key": "sk-zai-autofill-8888",
            "system_prompt": "Penulis katalog",
            "temperature": 0.4,
            "max_tokens": 2048
        }))
        .await
        .assert_ok();

    let http = client::fake().with(
        "api.z.ai/api/paas/v4/chat/completions",
        client::sequence()
            .push(json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": {
                        "content": "<think>Analisis singkat</think>\n```json\n{\"title\":\"POS Retail \u{2014} Web & Mobile\",\"slug\":\"POS Retail!\",\"category\":\"web_mobile\",\"offer_type\":\"hybrid\",\"availability_status\":\"available\",\"price_type\":\"starting_from\",\"price_amount\":\"Rp 5.500.000\",\"tech_stack\":[\"Rust\",\"Flutter\",\"Rust\",],\"highlights\":[\"Kasir \u{2014} real-time\",],}\n```"
                    }
                }],
                "usage": { "prompt_tokens": 40, "completion_tokens": 90, "total_tokens": 130 }
            }))
            .push(json!({
                "choices": [{
                    "finish_reason": "length",
                    "message": { "content": "{\"title\":\"Terpotong" }
                }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 50, "total_tokens": 60 }
            }))
            .push(json!({
                "choices": [{
                    "finish_reason": "length",
                    "message": { "content": "{\"title\":\"Masih Terpotong" }
                }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 60, "total_tokens": 70 }
            })),
    );

    let ok_res = app
        .post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_portfolio)
        .json(json!({
            "brief": "Aplikasi POS retail multi outlet",
            "category": "web_mobile",
            "language": "id"
        }))
        .await;
    ok_res.assert_ok();
    let ok_body = ok_res.json();
    assert_eq!(ok_body["ok"], true);
    assert_eq!(ok_body["draft"]["title"], "POS Retail,  Web & Mobile");
    assert_eq!(ok_body["draft"]["slug"], "pos-retail");
    assert_eq!(ok_body["draft"]["price_amount"], "5500000");
    assert_eq!(ok_body["draft"]["tech_stack"], json!(["Rust", "Flutter"]));
    assert_eq!(ok_body["meta"]["provider"], "zai");
    assert_eq!(ok_body["meta"]["total_tokens"], 130);
    assert_eq!(ok_body["meta"]["source_url_fetched"], Value::Null);

    // Second request hits finish_reason="length" twice -> 502 error message mentioning Max Tokens.
    let truncated = app
        .post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_portfolio)
        .json(json!({
            "brief": "Sistem logistik terintegrasi"
        }))
        .await;
    truncated.assert_status(502);
    assert!(truncated.json()["error"].as_str().unwrap().contains("Max Tokens habis"));

    http.assert_sent(|req| req.has_header("accept-language", "id-ID,en-US,en") && req.data()["max_tokens"] == 4096);
    Ok(())
}

fn with_ai_public_dns_sessions() -> Application {
    use std::net::{IpAddr, Ipv4Addr};
    support::sessions_builder(&[("AI_ENCRYPTION_KEY", "test-master-secret-32-chars-minimum")])
        .with_services(|services| {
            services.instance(app::actions::web_fetch::PublicDnsResolver::from_fn(|host| {
                if host == "private-redir.example.test" {
                    Ok(vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 42))])
                } else {
                    Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
                }
            }));
        })
        .create()
}

#[laravel::test(app = with_ai_public_dns_sessions)]
async fn ai_portfolio_autofill_fetches_public_webpage_context_and_blocks_private_redirects(
    app: Application,
) -> laravel::Result<()> {
    let (tok_admin, _tok_viewer, tok_portfolio, _tok_staff) = seed_ai_actors().await?;

    app.get(format!("{AI_BASE}/config")).token(&tok_admin).await.assert_ok();
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "portfolio_autofill",
            "is_enabled": true,
            "provider": "openai",
            "use_shared_key": false,
            "model": "gpt-4o-mini",
            "api_key": "sk-openai-web-context-1111",
            "system_prompt": "Penulis katalog",
            "temperature": 0.4,
            "max_tokens": 2048
        }))
        .await
        .assert_ok();

    let http = client::fake()
        .with("saver.ekalliptus.com/", |req: &client::Request| {
            assert!(req.has_header("user-agent", "EkalliptusPortfolioBot/1.0"));
            client::response()
                .status(200)
                .header("content-type", "text/html; charset=utf-8")
                .body(concat!(
                    "<html><head><title>EL-Saver App</title>",
                    "<meta name=\"description\" content=\"Unduh video cepat\" /></head>",
                    "<body><script src=\"/_next/static/app.js\"></script>",
                    "<h1>Simpan Status WA</h1><p>Bayar QRIS sekali untuk Android.</p></body></html>"
                ))
        })
        .with("redirect.example.test/", |_req: &client::Request| {
            client::response()
                .status(302)
                .header("location", "https://private-redir.example.test/secret")
        })
        .with(
            "api.openai.com/v1/chat/completions",
            json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": {
                        "content": "{\"title\":\"EL-Saver\",\"slug\":\"el-saver\",\"category\":\"web_mobile\",\"tech_stack\":[\"Next.js\"]}"
                    }
                }],
                "usage": { "prompt_tokens": 50, "completion_tokens": 20, "total_tokens": 70 }
            }),
        );

    let with_ctx = app
        .post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_portfolio)
        .json(json!({
            "brief": "Analisa project di https://saver.ekalliptus.com/",
            "language": "id"
        }))
        .await;
    with_ctx.assert_ok();
    let body = with_ctx.json();
    assert_eq!(body["meta"]["source_url_fetched"], "https://saver.ekalliptus.com/");
    assert_eq!(body["draft"]["demo_url"], "https://saver.ekalliptus.com/");

    // Redirect pointing to private-IP host is ignored safely -> source_url_fetched: null, AI still succeeds.
    let blocked_redir = app
        .post(format!("{AI_BASE}/portfolio-autofill"))
        .token(&tok_portfolio)
        .json(json!({
            "brief": "Analisa demo di https://redirect.example.test/",
            "language": "id"
        }))
        .await;
    blocked_redir.assert_ok();
    assert_eq!(blocked_redir.json()["meta"]["source_url_fetched"], Value::Null);

    http.assert_sent(|req| {
        let data = req.data();
        let user_msg = data["messages"][1]["content"].as_str().unwrap_or("");
        req.url().contains("api.openai.com")
            && user_msg.contains("Konten aktual yang dibaca langsung")
            && user_msg.contains("Next.js, Android App, QRIS Payment")
            && user_msg.contains("EL-Saver App")
    });
    http.assert_not_sent(|req| req.url().contains("private-redir.example.test"));
    Ok(())
}

#[laravel::test(app = with_ai_public_dns_sessions)]
async fn ai_admin_clears_api_key_on_provider_or_endpoint_change_and_blocks_private_dns_rebind(
    app: Application,
) -> laravel::Result<()> {
    let (tok_admin, _tok_viewer, _tok_portfolio, _tok_staff) = seed_ai_actors().await?;
    app.get(format!("{AI_BASE}/config")).token(&tok_admin).await.assert_ok();

    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "openai",
            "model": "gpt-4o-mini",
            "api_key": "sk-original-secret-9999",
            "system_prompt": "Prompt",
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_ok()
        .assert_json(json!({ "config": { "has_api_key": true } }));

    // Changing provider/custom_endpoint without supplying a new api_key must clear the stored key.
    app.put(format!("{AI_BASE}/config"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "custom",
            "custom_endpoint": "https://private-redir.example.test/v1",
            "model": "custom-model",
            "system_prompt": "Prompt",
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_ok()
        .assert_json(json!({ "config": { "has_api_key": false, "api_key_masked": "" } }));

    // Calling test with a private-DNS custom endpoint and fresh key must fail SSRF DNS check before sending HTTP.
    let http = client::fake();
    app.post(format!("{AI_BASE}/test"))
        .token(&tok_admin)
        .json(json!({
            "feature_key": "consult",
            "provider": "custom",
            "custom_endpoint": "https://private-redir.example.test/v1",
            "model": "custom-model",
            "api_key": "sk-attacker-probe"
        }))
        .await
        .assert_bad_request();
    http.assert_nothing_sent();

    Ok(())
}
