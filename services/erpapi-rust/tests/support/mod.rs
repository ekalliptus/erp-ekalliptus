#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use postgresql_embedded::SettingsBuilder;
use postgresql_embedded::blocking::PostgreSQL;
use ring::hmac;
use serde_json::{Value, json};

pub const JWT_SECRET: &str = "test-supabase-hs256-jwt-secret-min-32-chars";
const HS256: &str = r#"{"alg":"HS256","typ":"JWT"}"#;

static EMBEDDED_DATABASE: OnceLock<PostgreSQL> = OnceLock::new();

/// `DATABASE_URL` from the shell (as on CI), or else a PostgreSQL server that exists only for this test run.
fn database_url() -> String {
    match std::env::var("DATABASE_URL") {
        Ok(url) if !url.is_empty() => url,
        _ => embedded_database().settings().url("postgres"),
    }
}

fn embedded_database() -> &'static PostgreSQL {
    EMBEDDED_DATABASE.get_or_init(|| {
        // The test harness exits without dropping statics, so the server is stopped through an exit hook...
        extern "C" fn stop_embedded_database() {
            if let Some(database) = EMBEDDED_DATABASE.get() {
                let _ = database.stop();
            }
        }

        // The application factory runs on an async worker thread, where the blocking API can't start its own runtime...
        let database = std::thread::spawn(|| {
            // A test database doesn't need to survive a crash, and skipping disk syncs makes its many copies quick...
            let settings = SettingsBuilder::new()
                .timeout(Some(Duration::from_secs(120)))
                .configuration(HashMap::from([
                    ("fsync".into(), "off".into()),
                    ("synchronous_commit".into(), "off".into()),
                    ("full_page_writes".into(), "off".into()),
                    ("max_connections".into(), "100".into()),
                ]))
                .build();
            let mut database = PostgreSQL::new(settings);
            database
                .setup()
                .expect("PostgreSQL binaries to be downloaded for tests");
            database.start().expect("PostgreSQL to start for tests");
            database
        })
        .join()
        .expect("the thread that starts PostgreSQL for tests");

        unsafe {
            libc::atexit(stop_embedded_database);
        }

        database
    })
}

fn database_app() -> ApplicationBuilder {
    app::testing::configure()
        .with_env("DATABASE_URL", database_url())
        .with_migrations(laravel::db::migrations!("tests/support/migrations"))
        .refresh_database()
}

/// An application whose tests use the ERP tables, on a database built from the schema production already has.
pub fn with_database() -> Application {
    database_app().create()
}

/// The same application, with Supabase session verification configured the way production has it.
pub fn with_sessions() -> Application {
    with_sessions_env(&[])
}

/// The same application with Supabase session verification plus extra environment overrides.
pub fn with_sessions_env(extra: &[(&str, &str)]) -> Application {
    sessions_builder(extra).create()
}

/// Builder for Supabase session-verified applications when tests need custom service overrides.
pub fn sessions_builder(extra: &[(&str, &str)]) -> ApplicationBuilder {
    let mut builder = database_app()
        .with_env("SUPABASE_JWT_SECRET", JWT_SECRET)
        .with_env("SUPABASE_PUBLIC_URL", "https://supabase.ekalliptus.com");
    for &(key, value) in extra {
        builder = builder.with_env(key, value);
    }
    builder
}

/// The same application, with Supabase Storage configured the way production has it, pointed at fake hosts.
pub fn with_storage() -> Application {
    storage_app().create()
}

/// The same, signed in: session tokens carry the real issuer while storage answers on fake hosts.
pub fn with_storage_sessions() -> Application {
    storage_app()
        .with_env("SUPABASE_JWT_SECRET", JWT_SECRET)
        .with_env("SUPABASE_JWT_ISSUER", "https://supabase.ekalliptus.com/auth/v1")
        .create()
}

fn storage_app() -> ApplicationBuilder {
    database_app()
        .with_env("SUPABASE_PUBLIC_URL", "https://supabase.example.test")
        .with_env("SUPABASE_INTERNAL_URL", "http://supabase.internal.test")
        .with_env("SUPABASE_SERVICE_ROLE_KEY", "service-role-secret")
}

pub fn base64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Signs `payload` as an `HS256` JWT, the way Supabase Auth signs its session tokens.
pub fn signed(secret: &str, payload: Value) -> String {
    let signing_input = format!(
        "{}.{}",
        base64url(HS256.as_bytes()),
        base64url(&serde_json::to_vec(&payload).unwrap())
    );
    let signature = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()),
        signing_input.as_bytes(),
    );

    format!("{signing_input}.{}", base64url(signature.as_ref()))
}

/// The claims of a session token for the account `auth_user_id`, valid for ten minutes from the application's clock.
pub async fn session_claims(auth_user_id: &str) -> Value {
    json!({
        "sub": auth_user_id,
        "iss": "https://supabase.ekalliptus.com/auth/v1",
        "aud": "authenticated",
        "exp": laravel::now().timestamp().as_second() + 600,
    })
}

pub async fn session_token(auth_user_id: &str) -> String {
    signed(JWT_SECRET, session_claims(auth_user_id).await)
}
