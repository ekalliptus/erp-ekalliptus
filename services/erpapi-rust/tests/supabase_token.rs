use app::http::guards::{SupabaseSession, verify_supabase_token};
use base64::Engine;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use ring::hmac;
use serde_json::{Value, json};

const SECRET: &str = "test-supabase-hs256-jwt-secret-min-32-chars";
const ISSUER: &str = "https://supabase.ekalliptus.com/auth/v1";
const HS256: &str = r#"{"alg":"HS256","typ":"JWT"}"#;

fn base64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn signed(secret: &str, header: &str, payload: Value) -> String {
    let signing_input = format!(
        "{}.{}",
        base64url(header.as_bytes()),
        base64url(&serde_json::to_vec(&payload).unwrap())
    );
    let signature = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()),
        signing_input.as_bytes(),
    );

    format!("{signing_input}.{}", base64url(signature.as_ref()))
}

/// A session token that stays valid for ten minutes from the application's current time.
async fn session_token(overrides: &[(&str, Value)]) -> Value {
    let mut payload = json!({
        "sub": "user-uuid-001",
        "iss": ISSUER,
        "aud": "authenticated",
        "exp": laravel::now().timestamp().as_second() + 600,
    });
    for (key, value) in overrides {
        payload[*key] = value.clone();
    }
    payload
}

#[laravel::test]
async fn verifies_a_session_token_signed_with_the_supabase_secret(_app: Application) {
    let token = signed(
        SECRET,
        HS256,
        session_token(&[("email", json!("ALUL@EKALLIPTUS.COM "))]).await,
    );

    assert_eq!(
        verify_supabase_token(&token, SECRET, ISSUER),
        Some(SupabaseSession {
            auth_user_id: "user-uuid-001".into(),
            email: Some("alul@ekalliptus.com".into()),
        })
    );
}

#[laravel::test]
async fn keeps_a_session_token_that_carries_no_email(_app: Application) {
    let token = signed(SECRET, HS256, session_token(&[]).await);

    assert_eq!(
        verify_supabase_token(&token, SECRET, ISSUER),
        Some(SupabaseSession {
            auth_user_id: "user-uuid-001".into(),
            email: None,
        })
    );
}

#[laravel::test]
async fn accepts_the_audience_written_as_a_list(_app: Application) {
    let token = signed(SECRET, HS256, session_token(&[("aud", json!(["authenticated"]))]).await);

    assert!(verify_supabase_token(&token, SECRET, ISSUER).is_some());
}

#[laravel::test]
async fn rejects_tokens_signed_with_another_secret_or_issued_elsewhere(_app: Application) {
    let other_secret = signed("wrong-secret-000000000000000000000000", HS256, session_token(&[]).await);
    let other_issuer = signed(
        SECRET,
        HS256,
        session_token(&[("iss", json!("https://other.example.test/auth/v1"))]).await,
    );

    assert_eq!(verify_supabase_token(&other_secret, SECRET, ISSUER), None);
    assert_eq!(verify_supabase_token(&other_issuer, SECRET, ISSUER), None);
}

#[laravel::test]
async fn rejects_a_session_token_once_it_has_expired(app: Application) {
    let token = signed(SECRET, HS256, session_token(&[]).await);
    app.travel(25.hours());

    assert_eq!(verify_supabase_token(&token, SECRET, ISSUER), None);
}

#[laravel::test]
async fn rejects_tokens_for_another_audience_or_without_a_subject(_app: Application) {
    let anonymous = signed(SECRET, HS256, session_token(&[("aud", json!("anon"))]).await);
    let unassigned = signed(SECRET, HS256, session_token(&[("sub", json!(""))]).await);

    assert_eq!(verify_supabase_token(&anonymous, SECRET, ISSUER), None);
    assert_eq!(verify_supabase_token(&unassigned, SECRET, ISSUER), None);
}

#[laravel::test]
async fn rejects_a_token_whose_payload_was_replaced_after_signing(_app: Application) {
    let genuine = signed(SECRET, HS256, session_token(&[]).await);
    let owner = signed(SECRET, HS256, session_token(&[("sub", json!("owner-uuid-999"))]).await);
    let (genuine_signing_input, signature) = genuine.rsplit_once('.').unwrap();
    let (header, _) = genuine_signing_input.split_once('.').unwrap();
    let (_, owner_payload) = owner.rsplit_once('.').unwrap();

    assert_eq!(
        verify_supabase_token(&format!("{header}.{owner_payload}.{signature}"), SECRET, ISSUER),
        None
    );
}

#[laravel::test]
async fn rejects_tokens_that_are_not_signed_with_hs256(_app: Application) {
    let unsigned = format!(
        "{}.{}.",
        base64url(br#"{"alg":"none","typ":"JWT"}"#),
        base64url(session_token(&[]).await.to_string().as_bytes())
    );
    let other_algorithm = signed(SECRET, r#"{"alg":"RS256","typ":"JWT"}"#, session_token(&[]).await);

    assert_eq!(verify_supabase_token(&unsigned, SECRET, ISSUER), None);
    assert_eq!(verify_supabase_token(&other_algorithm, SECRET, ISSUER), None);
    assert_eq!(verify_supabase_token("not-a-token", SECRET, ISSUER), None);
}
