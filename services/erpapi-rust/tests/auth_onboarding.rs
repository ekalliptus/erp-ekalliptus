mod support;

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use app::models::print_device::hash_agent_token;
use laravel::Application;
use laravel::db;
use laravel::http::{Method, client};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const USERNAME_LOOKUP: &str = "/api/auth/username-lookup";
const CLAIM_PREVIEW: &str = "/api/auth/claim-preview";
const ACTIVATE_ACCOUNT: &str = "/api/auth/activate-account";
const AUTH_CLAIM: &str = "/api/auth/claim";
const ME_USERNAME: &str = "/api/me/username";

const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000d101";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000d102";

const EMP_ACTIVE: &str = "00000000-0000-4000-8000-00000000d201";
const EMP_INACTIVE: &str = "00000000-0000-4000-8000-00000000d202";
const EMP_LINKED: &str = "00000000-0000-4000-8000-00000000d203";
const EMP_ACT_1: &str = "00000000-0000-4000-8000-00000000d204";
const EMP_ACT_2: &str = "00000000-0000-4000-8000-00000000d205";
const EMP_CLAIM_1: &str = "00000000-0000-4000-8000-00000000d206";
const EMP_ME: &str = "00000000-0000-4000-8000-00000000d207";

async fn seed_roles() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_STAFF}::uuid, 'staff', 'Staff'),
         ({ROLE_HR}::uuid, 'hr', 'Human Resources')"
    )
    .insert()
    .await?;
    Ok(())
}

fn email_session_token(sub: &str, email: &str) -> String {
    support::signed(
        support::JWT_SECRET,
        json!({
            "sub": sub,
            "email": email,
            "iss": "https://supabase.ekalliptus.com/auth/v1",
            "aud": "authenticated",
            "exp": laravel::now().timestamp().as_second() + 600,
        }),
    )
}

#[laravel::test(app = support::with_storage_sessions)]
async fn username_lookup_validates_finds_active_only_and_enforces_rate_limit(app: Application) -> laravel::Result<()> {
    seed_roles().await?;

    db::query!(
        "INSERT INTO employees (id, role_id, employee_code, full_name, email, username, is_active) VALUES
         ({EMP_ACTIVE}::uuid, {ROLE_STAFF}::uuid, 'EK-L1', 'Budi Aktif', 'budi@ekalliptus.com', 'budi.dev', true),
         ({EMP_INACTIVE}::uuid, {ROLE_STAFF}::uuid, 'EK-L2', 'Siti Nonaktif', 'siti@ekalliptus.com', 'siti.off', false)"
    )
    .insert()
    .await?;

    let non_obj = app
        .post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.1")
        .json(json!(["bad"]))
        .await;
    non_obj.assert_bad_request();
    assert!(non_obj.json()["error"]["formErrors"][0].is_string());

    let short_user = app
        .post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.1")
        .json(json!({ "username": "ab" }))
        .await;
    short_user.assert_bad_request();
    assert!(short_user.json()["error"]["fieldErrors"]["username"][0].is_string());

    let bad_chars = app
        .post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.1")
        .json(json!({ "username": "budi dev!" }))
        .await;
    bad_chars.assert_bad_request();
    assert!(bad_chars.json()["error"]["fieldErrors"]["username"][0].is_string());

    app.post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.10")
        .json(json!({ "username": "  BUDI.DEV  " }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "email": "budi@ekalliptus.com" }));

    app.post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.10")
        .json(json!({ "username": "siti.off" }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "email": null }));

    app.post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.10")
        .json(json!({ "username": "tidak.ada" }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "email": null }));

    // 3 requests already used on 198.51.100.10; 7 more succeed (limit 10 / 60s), 11th hits 429.
    for _ in 0..7 {
        app.post(USERNAME_LOOKUP)
            .header("cf-ray", "test-ray")
            .header("cf-connecting-ip", "198.51.100.10")
            .json(json!({ "username": "budi.dev" }))
            .await
            .assert_ok();
    }

    app.post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.10")
        .json(json!({ "username": "budi.dev" }))
        .await
        .assert_status(429)
        .assert_exact_json(json!({ "error": "Terlalu banyak percobaan. Coba lagi sebentar." }));

    app.post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.11")
        .json(json!({ "username": "budi.dev" }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "email": "budi@ekalliptus.com" }));

    app.travel(61.seconds());
    app.post(USERNAME_LOOKUP)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.10")
        .json(json!({ "username": "budi.dev" }))
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn claim_preview_validates_code_checks_status_and_returns_employee_preview(
    app: Application,
) -> laravel::Result<()> {
    seed_roles().await?;

    let ok_hash = hash_agent_token("OKCODE12");
    let linked_hash = hash_agent_token("LINKED99");
    let inactive_hash = hash_agent_token("INACTIVE9");

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, username, claim_code_hash, is_active) VALUES
         ({EMP_ACTIVE}::uuid, {ROLE_HR}::uuid, NULL, 'EK-CP1', 'Preview Ready', 'preview@ekalliptus.com', 'preview.user', {ok_hash}, true),
         ({EMP_LINKED}::uuid, {ROLE_STAFF}::uuid, 'already-linked-sub', 'EK-CP2', 'Sudah Aktif', 'linked@ekalliptus.com', NULL, {linked_hash}, true),
         ({EMP_INACTIVE}::uuid, {ROLE_STAFF}::uuid, NULL, 'EK-CP3', 'Sedang Off', 'off@ekalliptus.com', NULL, {inactive_hash}, false)"
    )
    .insert()
    .await?;

    let bad = app
        .post(CLAIM_PREVIEW)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.2")
        .json(json!({ "code": "12345" }))
        .await;
    bad.assert_bad_request();
    assert!(bad.json()["error"]["fieldErrors"]["code"][0].is_string());

    app.post(CLAIM_PREVIEW)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.20")
        .json(json!({ "code": "MISSING99" }))
        .await
        .assert_status(404)
        .assert_exact_json(json!({ "error": "Kode aktivasi tidak ditemukan atau sudah digunakan." }));

    app.post(CLAIM_PREVIEW)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.20")
        .json(json!({ "code": "LINKED99" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Akun karyawan ini sudah aktif dan tertaut." }));

    app.post(CLAIM_PREVIEW)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.20")
        .json(json!({ "code": "INACTIVE9" }))
        .await
        .assert_status(403)
        .assert_exact_json(json!({ "error": "Akun karyawan ini sedang dinonaktifkan. Hubungi owner/HR." }));

    app.post(CLAIM_PREVIEW)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.20")
        .json(json!({ "code": "  okcode12  " }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "valid": true,
            "employee": {
                "employee_code": "EK-CP1",
                "full_name": "Preview Ready",
                "email": "preview@ekalliptus.com",
                "username": "preview.user",
                "role_code": "hr",
                "role_name": "Human Resources"
            }
        }));

    // 4 attempts already made on 198.51.100.20; 8 more pass (limit 12 / 60s), 13th hits 429.
    for _ in 0..8 {
        app.post(CLAIM_PREVIEW)
            .header("cf-ray", "test-ray")
            .header("cf-connecting-ip", "198.51.100.20")
            .json(json!({ "code": "OKCODE12" }))
            .await
            .assert_ok();
    }

    app.post(CLAIM_PREVIEW)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.20")
        .json(json!({ "code": "OKCODE12" }))
        .await
        .assert_status(429)
        .assert_exact_json(json!({ "error": "Terlalu banyak percobaan. Coba lagi sebentar." }));

    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn activate_account_creates_new_supabase_user_links_employee_sets_username_and_audits(
    app: Application,
) -> laravel::Result<()> {
    seed_roles().await?;

    let ready_hash = hash_agent_token("ACTNEW01");
    let linked_hash = hash_agent_token("ACTLNK02");
    let off_hash = hash_agent_token("ACTOFF03");

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, username, claim_code_hash, is_active) VALUES
         ({EMP_ACT_1}::uuid, {ROLE_STAFF}::uuid, NULL, 'EK-ACT1', 'Andi Baru', 'andi@ekalliptus.com', NULL, {ready_hash}, true),
         ({EMP_LINKED}::uuid, {ROLE_STAFF}::uuid, 'already-linked-act', 'EK-ACT2', 'Taken Username', 'taken@ekalliptus.com', 'taken.name', {linked_hash}, true),
         ({EMP_INACTIVE}::uuid, {ROLE_STAFF}::uuid, NULL, 'EK-ACT3', 'Inactive Act', 'offact@ekalliptus.com', NULL, {off_hash}, false)"
    )
    .insert()
    .await?;

    let http = client::fake().with(
        "supabase.internal.test/auth/v1/admin/users*",
        |req: &client::Request| {
            assert_eq!(req.method(), Method::POST);
            assert!(req.has_header("apikey", "service-role-secret"));
            assert!(req.has_header("authorization", "Bearer service-role-secret"));
            let body = req.data();
            assert_eq!(body["email"], "andi@ekalliptus.com");
            assert_eq!(body["password"], "rahasia123");
            assert_eq!(body["email_confirm"], true);
            assert_eq!(body["user_metadata"]["full_name"], "Andi Baru");
            assert_eq!(body["user_metadata"]["employee_code"], "EK-ACT1");
            client::response().json(json!({
                "user": { "id": "supa-new-101", "email": "andi@ekalliptus.com" }
            }))
        },
    );

    let bad = app
        .post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.3")
        .json(json!({ "code": "123", "password": "short" }))
        .await;
    bad.assert_bad_request();
    assert!(bad.json()["error"]["fieldErrors"]["code"][0].is_string());
    assert!(bad.json()["error"]["fieldErrors"]["password"][0].is_string());

    app.post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.31")
        .json(json!({ "code": "NOPE0000", "password": "password123" }))
        .await
        .assert_status(404)
        .assert_exact_json(json!({ "error": "Kode aktivasi tidak ditemukan atau sudah digunakan." }));

    app.post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.31")
        .json(json!({ "code": "ACTLNK02", "password": "password123" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Akun karyawan ini sudah aktif dan tertaut." }));

    app.post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.31")
        .json(json!({ "code": "ACTOFF03", "password": "password123" }))
        .await
        .assert_status(403)
        .assert_exact_json(json!({ "error": "Akun karyawan ini sedang dinonaktifkan. Hubungi owner/HR." }));

    app.post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.31")
        .json(json!({ "code": "ACTNEW01", "password": "password123", "username": "  TAKEN.NAME  " }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Username sudah dipakai karyawan lain." }));

    http.assert_nothing_sent();

    app.post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.32")
        .header("x-platform", "flutter")
        .json(json!({ "code": "  actnew01 ", "password": "rahasia123", "username": "  ANDI.BARU " }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "activated": true,
            "email": "andi@ekalliptus.com",
            "employee_id": EMP_ACT_1,
            "employee_code": "EK-ACT1"
        }));

    let emp_row = db::query!(
        "SELECT json_build_object(
            'auth_user_id', auth_user_id,
            'claim_code_hash', claim_code_hash,
            'username', username
         )
         FROM employees WHERE id = {EMP_ACT_1}::uuid"
    )
    .scalar::<Value>()
    .await?;
    assert_eq!(
        emp_row,
        Some(json!({
            "auth_user_id": "supa-new-101",
            "claim_code_hash": null,
            "username": "andi.baru"
        }))
    );

    let audit = db::query!(
        "SELECT json_build_object(
            'platform', platform,
            'entity_id', entity_id,
            'after_data', after_data
         )
         FROM audit_logs WHERE module = 'auth' AND action = 'activate_account' AND actor_id = {EMP_ACT_1}::uuid"
    )
    .scalar::<Value>()
    .await?;
    assert_eq!(
        audit,
        Some(json!({
            "platform": "flutter",
            "entity_id": EMP_ACT_1,
            "after_data": { "employee_code": "EK-ACT1", "username_set": true }
        }))
    );

    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn activate_account_updates_existing_supabase_user_on_422_and_enforces_rate_limit(
    app: Application,
) -> laravel::Result<()> {
    seed_roles().await?;

    let existing_hash = hash_agent_token("ACT422OK");

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, username, claim_code_hash, is_active) VALUES
         ({EMP_ACT_2}::uuid, {ROLE_HR}::uuid, NULL, 'EK-ACT422', 'Rina Preset', 'rina@ekalliptus.com', 'rina.preset', {existing_hash}, true)"
    )
    .insert()
    .await?;

    let step = Arc::new(AtomicUsize::new(0));
    let step_clone = Arc::clone(&step);

    let _http = client::fake().with(
        "supabase.internal.test/auth/v1/admin/users*",
        move |req: &client::Request| {
            let n = step_clone.fetch_add(1, Ordering::SeqCst);
            if req.method() == Method::POST {
                return client::response()
                    .status(422)
                    .json(json!({ "msg": "User already registered" }));
            }
            if req.method() == Method::GET {
                if req.url().contains("page=1&per_page=200") {
                    let filler: Vec<Value> = (0..200)
                        .map(|i| json!({ "id": format!("dummy-{i}"), "email": format!("dummy{i}@ekalliptus.com") }))
                        .collect();
                    return client::response().json(json!({ "users": filler }));
                }
                assert!(req.url().contains("page=2&per_page=200"));
                return client::response().json(json!({
                    "users": [
                        { "id": "supa-existing-202", "email": "RINA@EKALLIPTUS.COM" }
                    ]
                }));
            }
            assert_eq!(req.method(), Method::PUT);
            assert!(req.url().ends_with("/auth/v1/admin/users/supa-existing-202"));
            assert_eq!(req.data()["email_confirm"], true);
            assert_eq!(req.data()["password"], "rahasia422");
            let _ = n;
            client::response().json(json!({ "id": "supa-existing-202", "email": "rina@ekalliptus.com" }))
        },
    );

    app.post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.40")
        .json(json!({
            "code": "ACT422OK",
            "password": "rahasia422",
            "username": "rina.ignored"
        }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "activated": true,
            "email": "rina@ekalliptus.com",
            "employee_id": EMP_ACT_2,
            "employee_code": "EK-ACT422"
        }));

    assert_eq!(step.load(Ordering::SeqCst), 4);

    let emp_row = db::query!(
        "SELECT json_build_object('auth_user_id', auth_user_id, 'username', username)
         FROM employees WHERE id = {EMP_ACT_2}::uuid"
    )
    .scalar::<Value>()
    .await?;
    assert_eq!(
        emp_row,
        Some(json!({
            "auth_user_id": "supa-existing-202",
            "username": "rina.preset"
        }))
    );

    let audit = db::query!(
        "SELECT json_build_object('platform', platform, 'after_data', after_data)
         FROM audit_logs WHERE module = 'auth' AND action = 'activate_account' AND actor_id = {EMP_ACT_2}::uuid"
    )
    .scalar::<Value>()
    .await?;
    assert_eq!(
        audit,
        Some(json!({
            "platform": "web",
            "after_data": { "employee_code": "EK-ACT422", "username_set": false }
        }))
    );

    // 1 attempt used on 198.51.100.40; 4 more hit the endpoint (404 now that claim_code_hash was cleared), 6th hits 429.
    for _ in 0..4 {
        app.post(ACTIVATE_ACCOUNT)
            .header("cf-ray", "test-ray")
            .header("cf-connecting-ip", "198.51.100.40")
            .json(json!({ "code": "ACT422OK", "password": "rahasia422" }))
            .await
            .assert_status(404);
    }

    app.post(ACTIVATE_ACCOUNT)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.40")
        .json(json!({ "code": "ACT422OK", "password": "rahasia422" }))
        .await
        .assert_status(429)
        .assert_exact_json(json!({ "error": "Terlalu banyak percobaan aktivasi. Coba lagi sebentar." }));

    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn auth_claim_verifies_jwt_email_links_employee_and_handles_conflicts_and_rate_limit(
    app: Application,
) -> laravel::Result<()> {
    seed_roles().await?;

    let claim_hash = hash_agent_token("CLAIMME88");
    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, claim_code_hash) VALUES
         ({EMP_CLAIM_1}::uuid, {ROLE_STAFF}::uuid, NULL, 'EK-CLM1', 'Claim User', 'claim.user@ekalliptus.com', {claim_hash}),
         ({EMP_LINKED}::uuid, {ROLE_STAFF}::uuid, 'existing-claimer', 'EK-CLM2', 'Already Claimed', 'claimed@ekalliptus.com', NULL)"
    )
    .insert()
    .await?;

    app.post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.51")
        .json(json!({ "code": "CLAIMME88" }))
        .await
        .assert_unauthorized()
        .assert_exact_json(json!({ "error": "Unauthorized: missing Bearer token." }));

    app.post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.51")
        .token("not-a-valid-jwt")
        .json(json!({ "code": "CLAIMME88" }))
        .await
        .assert_unauthorized()
        .assert_exact_json(json!({ "error": "Unauthorized: token tanpa identitas email." }));

    // Valid token from support::session_token omits `email` claim -> must reject 401.
    let no_email_token = support::session_token("supa-no-email").await;
    app.post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.51")
        .token(&no_email_token)
        .json(json!({ "code": "CLAIMME88" }))
        .await
        .assert_unauthorized()
        .assert_exact_json(json!({ "error": "Unauthorized: token tanpa identitas email." }));

    let claim_token = email_session_token("supa-claim-sub", "  CLAIM.USER@Ekalliptus.Com  ");

    let invalid_code = app
        .post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.51")
        .token(&claim_token)
        .json(json!({ "code": "123" }))
        .await;
    invalid_code.assert_bad_request();
    assert!(invalid_code.json()["error"]["fieldErrors"]["code"][0].is_string());

    app.post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.51")
        .token(&claim_token)
        .json(json!({ "code": "WRONGCODE" }))
        .await
        .assert_status(403)
        .assert_exact_json(json!({ "error": "Kode aktivasi tidak cocok dengan email ini." }));

    let claimed_token = email_session_token("supa-other-sub", "claimed@ekalliptus.com");
    app.post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.52")
        .token(&claimed_token)
        .json(json!({ "code": "ANYCODE1" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Karyawan ini sudah diklaim akun lain." }));

    app.post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.52")
        .token(&claim_token)
        .json(json!({ "code": "  claimme88  " }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "claimed": true,
            "employee_id": EMP_CLAIM_1,
            "employee_code": "EK-CLM1"
        }));

    let linked = db::query!(
        "SELECT json_build_object('auth_user_id', auth_user_id, 'claim_code_hash', claim_code_hash)
         FROM employees WHERE id = {EMP_CLAIM_1}::uuid"
    )
    .scalar::<Value>()
    .await?;
    assert_eq!(
        linked,
        Some(json!({
            "auth_user_id": "supa-claim-sub",
            "claim_code_hash": null
        }))
    );

    // 2 calls already made on 198.51.100.52; 3 more reach 5, 6th hits 429.
    for _ in 0..3 {
        app.post(AUTH_CLAIM)
            .header("cf-ray", "test-ray")
            .header("cf-connecting-ip", "198.51.100.52")
            .token(&claim_token)
            .json(json!({ "code": "CLAIMME88" }))
            .await
            .assert_status(409);
    }

    app.post(AUTH_CLAIM)
        .header("cf-ray", "test-ray")
        .header("cf-connecting-ip", "198.51.100.52")
        .token(&claim_token)
        .json(json!({ "code": "CLAIMME88" }))
        .await
        .assert_status(429)
        .assert_exact_json(json!({ "error": "Terlalu banyak percobaan. Coba lagi sebentar." }));

    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn me_username_requires_auth_validates_updates_and_rejects_duplicate(app: Application) -> laravel::Result<()> {
    seed_roles().await?;

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, username) VALUES
         ({EMP_ME}::uuid, {ROLE_STAFF}::uuid, 'sub-me-user', 'EK-ME1', 'Self User', 'me@ekalliptus.com', NULL),
         ({EMP_LINKED}::uuid, {ROLE_STAFF}::uuid, 'sub-other-user', 'EK-ME2', 'Other User', 'other@ekalliptus.com', 'other.user')"
    )
    .insert()
    .await?;

    app.post(ME_USERNAME)
        .json(json!({ "username": "new.name" }))
        .await
        .assert_unauthorized();

    let token = support::session_token("sub-me-user").await;

    let bad = app
        .post(ME_USERNAME)
        .token(&token)
        .json(json!({ "username": "x!" }))
        .await;
    bad.assert_bad_request();
    assert!(bad.json()["error"]["fieldErrors"]["username"][0].is_string());

    app.post(ME_USERNAME)
        .token(&token)
        .json(json!({ "username": "other.user" }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({ "error": "Username sudah dipakai karyawan lain." }));

    app.post(ME_USERNAME)
        .token(&token)
        .json(json!({ "username": "  My.New_User1  " }))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "username": "my.new_user1" }));

    let saved = db::query!("SELECT username FROM employees WHERE id = {EMP_ME}::uuid")
        .scalar::<String>()
        .await?;
    assert_eq!(saved.as_deref(), Some("my.new_user1"));

    Ok(())
}
