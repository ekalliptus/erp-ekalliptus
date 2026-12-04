use laravel::testing::prelude::*;

fn custom_origin() -> Application {
    app::testing::configure()
        .with_env("WEB_ALLOWED_ORIGINS", " https://portal.example.test ")
        .create()
}

#[laravel::test(app = custom_origin)]
async fn browsers_only_receive_cors_permission_for_configured_origins(app: Application) {
    for origin in ["https://portal.example.test.invalid", "https://ekalliptus.com"] {
        app.get("/api/health")
            .header("origin", origin)
            .await
            .assert_header_missing("access-control-allow-origin");
    }
    app.get("/api/health")
        .header("origin", "https://portal.example.test")
        .await
        .assert_header("access-control-allow-origin", "https://portal.example.test");
}
