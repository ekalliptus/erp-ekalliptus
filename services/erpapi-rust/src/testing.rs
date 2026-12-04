use laravel::Application;
use laravel::foundation::ApplicationBuilder;

pub fn configure() -> ApplicationBuilder {
    crate::configure().for_testing(env!("CARGO_MANIFEST_DIR")).with_envs([
        ("APP_ENV", "testing"),
        ("CACHE_STORE", "memory"),
        ("QUEUE_CONNECTION", "sync"),
        ("SESSION_DRIVER", "memory"),
        ("DATABASE_URL", "postgres://unused@127.0.0.1:1/erp_test"),
        ("SUPABASE_JWT_SECRET", ""),
        ("SUPABASE_SERVICE_ROLE_KEY", ""),
        ("FCM_SERVICE_ACCOUNT_JSON", ""),
        ("FCM_SERVICE_ACCOUNT_PATH", ""),
    ])
}

pub fn create() -> Application {
    configure().create()
}
