use laravel::testing::prelude::*;

#[laravel::test]
async fn health_is_public_without_database_or_credentials(app: Application) {
    app.get("/api/health")
        .await
        .assert_ok()
        .assert_json(json!({
            "status": "ok",
            "service": "ekalliptus-erpapi",
            "runtime": "rust-vps",
            "auth_configured": false,
            "storage_configured": false,
            "notifications_configured": false,
            "realtime_mode": "sse-pg-notify"
        }))
        .assert_json_path_where("timestamp", |timestamp: String| {
            timestamp.parse::<laravel::time::Timestamp>().is_ok()
        });
}

fn configured() -> Application {
    app::testing::configure()
        .with_envs([
            ("SUPABASE_JWT_SECRET", "test-only"),
            ("SUPABASE_SERVICE_ROLE_KEY", "test-only"),
            ("FCM_SERVICE_ACCOUNT_PATH", "test-path"),
        ])
        .create()
}

#[laravel::test(app = configured)]
async fn health_reflects_configuration_without_exposing_credentials(app: Application) {
    app.get("/api/health")
        .await
        .assert_ok()
        .assert_json(json!({
            "auth_configured": true, "storage_configured": true, "notifications_configured": true
        }))
        .assert_json_missing_path("jwt_secret")
        .assert_json_missing_path("service_role_key");
}

fn production_configured() -> Application {
    app::testing::configure()
        .with_envs([("APP_ENV", "production"), ("APP_URL", "https://erp-api.ekalliptus.com")])
        .create()
}

#[laravel::test(app = production_configured)]
async fn production_hosts_allow_public_domain_and_loopback_healthcheck(app: Application) {
    app.get("/api/health")
        .header("host", "erp-api.ekalliptus.com")
        .await
        .assert_ok();

    app.get("/api/health")
        .header("host", "127.0.0.1:4101")
        .await
        .assert_ok();

    app.get("/api/health")
        .header("host", "evil.example.com")
        .await
        .assert_bad_request();
}
