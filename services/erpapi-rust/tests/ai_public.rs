mod support;

use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

const PUBLIC_AI: &str = "/api/public/ai";
const ADMIN_AI: &str = "/api/ai";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000b101";
const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000b111";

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

async fn seed_owner() -> laravel::Result<String> {
    db::query!("INSERT INTO roles (id, code, name) VALUES ({ROLE_OWNER}::uuid, 'owner', 'Owner')")
        .insert()
        .await?;
    for action in ["view", "update"] {
        db::query!("INSERT INTO permissions (module, action) VALUES ('ai', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {ROLE_OWNER}::uuid, id FROM permissions WHERE module = 'ai' AND action = {action}"
        )
        .insert()
        .await?;
    }
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email)
         VALUES ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'ai-pub-owner', 'EK-P01', 'Owner', 'owner-ai@example.test')"
    )
    .insert()
    .await?;
    Ok(support::session_token("ai-pub-owner").await)
}

#[laravel::test(app = with_ai_sessions)]
async fn public_consult_config_is_unauthenticated_cached_and_tracks_configured_state(
    app: Application,
) -> laravel::Result<()> {
    let tok_owner = seed_owner().await?;

    let initial = app.get(format!("{PUBLIC_AI}/consult-config")).await;
    initial.assert_ok();
    initial.assert_header("cache-control", "public, max-age=15, s-maxage=30");
    let init_json = initial.json();
    assert_eq!(init_json["enabled"], true);
    assert_eq!(init_json["configured"], false);
    assert_eq!(init_json["assistant_name"], "eBot");
    assert!(init_json["greeting_message"].as_str().unwrap().contains("eBot"));
    assert!(init_json["handoff_phrases"].as_array().unwrap().len() >= 6);

    // Saving API key flips configured -> true.
    app.put(format!("{ADMIN_AI}/config"))
        .token(&tok_owner)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "zai",
            "model": "glm-4.5-air",
            "api_key": "sk-pub-consult-1234",
            "assistant_name": "eBot Studio",
            "system_prompt": "Prompt",
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_ok();

    let after = app.get(format!("{PUBLIC_AI}/consult-config")).await;
    after.assert_ok();
    assert_eq!(after.json()["enabled"], true);
    assert_eq!(after.json()["configured"], true);
    assert_eq!(after.json()["assistant_name"], "eBot Studio");

    Ok(())
}

#[laravel::test(app = with_ai_sessions)]
async fn public_consult_handles_validation_disabled_handoff_fallback_live_and_rate_limit(
    app: Application,
) -> laravel::Result<()> {
    let tok_owner = seed_owner().await?;

    // Invalid body -> exact Indonesian message
    app.post(format!("{PUBLIC_AI}/consult"))
        .json(json!({ "messages": [] }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Format pesan konsultasi tidak valid." }));

    // Unconfigured API key -> fallback unless handoff phrase matches!
    let unconf = app
        .post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.10")
        .json(json!({
            "messages": [{ "role": "user", "content": "Berapa harga bikin web?" }]
        }))
        .await;
    unconf.assert_ok();
    assert_eq!(unconf.json()["enabled"], true);
    assert_eq!(unconf.json()["configured"], false);
    assert_eq!(unconf.json()["fallback_used"], true);
    assert_eq!(unconf.json()["handoff"], false);

    // Handoff phrase succeeds BEFORE API key check and logs status='handoff'.
    let handoff = app
        .post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.10")
        .json(json!({
            "messages": [{ "role": "user", "content": "Saya mau Chat Admin sekarang" }]
        }))
        .await;
    handoff.assert_ok();
    assert_eq!(handoff.json()["handoff"], true);
    assert_eq!(handoff.json()["fallback_used"], false);
    assert_eq!(handoff.json()["configured"], true);
    app.assert_database_has(
        "ai_usage_logs",
        json!({ "feature_key": "consult", "status": "handoff", "source": "ekalliptus-web" }),
    )
    .await;

    // Disable consult -> disabled fallback response.
    app.put(format!("{ADMIN_AI}/config"))
        .token(&tok_owner)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": false,
            "provider": "openai",
            "model": "gpt-4o-mini",
            "api_key": "sk-live-consult-5678",
            "system_prompt": "Prompt utama",
            "extra_instructions": "Tambahan internal",
            "fallback_messages": ["Fallback khusus"],
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_ok();

    app.post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.10")
        .json(json!({
            "messages": [{ "role": "user", "content": "Halo eBot" }]
        }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "enabled": false,
            "configured": false,
            "reply": "Fallback khusus",
            "handoff": false,
            "fallback_used": true
        }));

    // Enable consult -> test live AI reply (with locale != 'id', em-dash strip, and provider error fallback).
    app.put(format!("{ADMIN_AI}/config"))
        .token(&tok_owner)
        .json(json!({
            "feature_key": "consult",
            "is_enabled": true,
            "provider": "openai",
            "model": "gpt-4o-mini",
            "system_prompt": "Prompt utama",
            "extra_instructions": "Tambahan internal",
            "fallback_messages": ["Fallback khusus"],
            "temperature": 0.7,
            "max_tokens": 512
        }))
        .await
        .assert_ok();

    let http = client::fake().with(
        "api.openai.com/v1/chat/completions",
        client::sequence()
            .push(json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "content": "Hello \u{2014} ready to build your app!" }
                }],
                "usage": { "prompt_tokens": 30, "completion_tokens": 12, "total_tokens": 42 }
            }))
            .push(client::response().status(503).body("overload"))
            .when_empty(json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "content": "OK" }
                }],
                "usage": { "prompt_tokens": 5, "completion_tokens": 1, "total_tokens": 6 }
            })),
    );

    let live = app
        .post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.10")
        .json(json!({
            "messages": [{ "role": "user", "content": "How long for a web app?" }],
            "locale": "en"
        }))
        .await;
    live.assert_ok();
    assert_eq!(
        live.json(),
        json!({
            "enabled": true,
            "configured": true,
            "reply": "Hello ,  ready to build your app!",
            "handoff": false,
            "fallback_used": false
        })
    );

    // Second request hits 503 -> returns 200 fallback and logs status='fallback'.
    let fb = app
        .post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.10")
        .json(json!({
            "messages": [{ "role": "user", "content": "Halo lagi" }]
        }))
        .await;
    fb.assert_ok();
    assert_eq!(fb.json()["fallback_used"], true);
    assert_eq!(fb.json()["reply"], "Fallback khusus");
    app.assert_database_has(
        "ai_usage_logs",
        json!({ "feature_key": "consult", "status": "fallback", "source": "ekalliptus-web" }),
    )
    .await;

    // Rate limit is 20 per IP / 60s. IP 203.0.113.10 used 5 already; 15 more succeed, 21st gets 429.
    for _ in 0..15 {
        app.post(format!("{PUBLIC_AI}/consult"))
            .header("cf-ray", "test-ray")
            .header("cf-connecting-ip", "203.0.113.10")
            .json(json!({
                "messages": [{ "role": "user", "content": "Ping" }]
            }))
            .await
            .assert_ok();
    }
    app.post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.10")
        .json(json!({
            "messages": [{ "role": "user", "content": "Limit exceeded" }]
        }))
        .await
        .assert_status(429);

    // Different IP is unaffected.
    app.post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.99")
        .json(json!({
            "messages": [{ "role": "user", "content": "IP lain" }]
        }))
        .await
        .assert_ok();

    // Travel 61s resets IP 203.0.113.10 window.
    app.travel(61.seconds());
    app.post(format!("{PUBLIC_AI}/consult"))
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "203.0.113.10")
        .json(json!({
            "messages": [{ "role": "user", "content": "Sudah reset" }]
        }))
        .await
        .assert_ok();

    http.assert_sent(|req| {
        let data = req.data();
        let sys = data["messages"][0]["content"].as_str().unwrap_or("");
        sys.contains("Prompt utama") && sys.contains("Tambahan internal") && sys.contains("\"en\"")
    });
    Ok(())
}
