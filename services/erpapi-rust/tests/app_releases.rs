mod support;

use laravel::Application;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::json;

const APP_BASE: &str = "/api/app";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000a901";
const ROLE_MANAGER: &str = "00000000-0000-4000-8000-00000000a902";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000a903";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000a911";
const EMP_MANAGER: &str = "00000000-0000-4000-8000-00000000a912";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000a913";
const EMP_INACTIVE: &str = "00000000-0000-4000-8000-00000000a914";
const EMP_UNLINKED: &str = "00000000-0000-4000-8000-00000000a915";

const REL_AND_5: &str = "00000000-0000-4000-8000-00000000b901";
const REL_AND_7: &str = "00000000-0000-4000-8000-00000000b902";
const REL_AND_9: &str = "00000000-0000-4000-8000-00000000b903";
const REL_AND_DRAFT: &str = "00000000-0000-4000-8000-00000000b904";
const REL_WEB_4: &str = "00000000-0000-4000-8000-00000000b905";

// Throwaway RSA-2048 fixture used strictly to verify RS256 OAuth JWT signing offline.
const TEST_PKCS8_BODY: &str = concat!(
    "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQDERYPnIORvbb0x",
    "7NwqFsM1Nbwmn4n7w7UE/6a724SWoMfMHIC4r4jZF3TBnqjVoN7D2l7IqXZvof8Z",
    "xXQCHlXy7C6lzK6+hZaUTyWlvEeC+QAGwgTD58tXP3wvrnr34rJBjrItZcBrrg5x",
    "TJ7XZHtCoc248jI/uDAinTdwjx76AGbExgWPb6wE4uo14yh3lhd0CJT6kEgclvv/",
    "KMKTnbOvq6HOzAbsFlWb+NmPU63M2mA0OpQdSk0nfKnkyUYoTwgsZR2AQ25ebIVc",
    "+REdGXIoly4jwC12408zuldo/dnqmlh0Jl6tCmPz9SJLshDE9gk0YlRXyeVfG2gt",
    "LGJUp4vvAgMBAAECggEAASZd9rJOk3N0EHHVorEkvbMH4vswElDKDlqKfXFUIlmK",
    "WgMvUsD6b59EvNnzMhWU0zE5ut3F6PxwUbFCguXrXCX5FPoG8y1l6fhZdL+GCxBp",
    "cak5lbjZ1ygTXAqHBxAFrjkHv6FCZiSl3PJYYHKozzH5JbnsuVid74YV/g6NZgiT",
    "GaxkzoqXrkyrCWSVT0LGjMc/LXsY7JL2QruCYmbGGzAf+M243RweQJ0xLQUKvXsc",
    "mUtBNscdglXa8PLmJF5ITmiRPJDe6kAM2ZTSV5jwsjHlGkhXQ4VUmKLDcfQIT0AI",
    "fkaMrYNNkscfudG3JJ2NzOVtTS5EpIpbp4Uor3R0PQKBgQDooCggDiIrdvtCZDDc",
    "LI94QVai8Xboe9XMBQdM2QAQf8mRyjAWtl0RxKYAqo9g+7KIdR38JlPoT8lTOs6U",
    "4pODTg8v0lTmQ3EL3G4VKjevYfx1KErOiE+RV2w/AO3s4kIJV/bVr0QD49Sn2jUg",
    "/+WDDxpBnNQjfsd6SWwycJq3VQKBgQDX/jhz8qZ6+gzCqEKn9rW+HfGT/gsWp+lV",
    "ZOx25S/C3qJ6JlHHG6XthlL5V9Fa5rlCuF5Wqfk/V4/jOr5PGZzuqANoixZKmpyz",
    "+P+r6//bk97yIhHX6PL9oOuW5AaKaPWVaj8kNWPX8rdaGXn70Bp+ERnR+HxJc5OL",
    "fOBDSdTuMwKBgQCp9ID8UncifE48BkkwQxoayNnMOFAgsIDWCwJ3Yb9LTqFs82RI",
    "47mBhsOljvcr6xhX3AEpPLNm8gvr0/YkDpmpf/lWffvrM3C/Mq/2pJ6EczloOyTU",
    "WgCP9mgua7ZosDGA9BRxsBgoI2c1rxXL40nCg+Ex+KuAt1pz/HqhK2XN9QKBgEut",
    "RLZLRE0+Iw5oycHzzMWp1CSYE+aCOlyzGa6mqk9Klf7aQjjS1RYdxCCcxjtlL2/T",
    "DSqsLyokUcO5p0grnzJ3J4qPgOXuugzMpzfjXife7XREv5+4fLqkkSazCh+gmrsZ",
    "GLplAnB9GAS3fGfgCAg3kaZhu5o4pm9u91xcGADFAoGABj1S43rQdzfZ+Wy+UTtF",
    "NL0N+4q+Cos1xrH35XawaODAdbLvI0lk20+Hs42rTwfCVVcNVXbq030sJpnBcD0i",
    "1w79IfCwj0E5ogg3UbUEGdQE+2y4ZDeLo2D9UwnLiuj/QSHy+vFwNbYq1KloZxOX",
    "SxeB82/NSBAsFTv0tX1HttM="
);

fn test_service_account_json(project_id: &str) -> String {
    let pem_header = format!("-----BEGIN {}-----", "PRIVATE KEY");
    let pem_footer = format!("-----END {}-----", "PRIVATE KEY");
    let pem = format!("{pem_header}\\n{TEST_PKCS8_BODY}\\n{pem_footer}");
    json!({
        "project_id": project_id,
        "client_email": "fcm-releases@ekalliptus-test.iam.gserviceaccount.com",
        "private_key": pem,
        "token_uri": "https://oauth2.googleapis.com/token",
    })
    .to_string()
}

fn with_releases_app(project_id: &str) -> Application {
    let fcm_json = test_service_account_json(project_id);
    support::sessions_builder(&[
        ("SUPABASE_PUBLIC_URL", "https://supabase.example.test"),
        ("SUPABASE_INTERNAL_URL", "http://supabase.internal.test"),
        ("SUPABASE_JWT_ISSUER", "https://supabase.ekalliptus.com/auth/v1"),
        ("SUPABASE_SERVICE_ROLE_KEY", "service-role-secret"),
        ("PUBLIC_API_BASE_URL", "https://erp-api.ekalliptus.com"),
        ("FCM_SERVICE_ACCOUNT_JSON", &fcm_json),
    ])
    .create()
}

fn with_releases_sessions() -> Application {
    with_releases_app("ekalliptus-rel-default")
}

fn with_releases_publish_fcm() -> Application {
    with_releases_app("ekalliptus-rel-publish")
}

fn with_releases_notify_fcm() -> Application {
    with_releases_app("ekalliptus-rel-notify")
}

struct Tokens {
    owner: String,
    manager: String,
    staff: String,
}

async fn seed_employees() -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_MANAGER}::uuid, 'manager', 'Manager'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff')"
    )
    .insert()
    .await?;

    for (role, actions) in [
        (ROLE_OWNER, &["view", "create", "update", "delete"][..]),
        (ROLE_MANAGER, &["view", "update", "delete"][..]),
        (ROLE_STAFF, &["view"][..]),
    ] {
        for &action in actions {
            db::query!("INSERT INTO permissions (module, action) VALUES ('rbac', {action}) ON CONFLICT DO NOTHING")
                .insert()
                .await?;
            db::query!(
                "INSERT INTO role_permissions (role_id, permission_id)
                 SELECT {role}::uuid, id FROM permissions WHERE module = 'rbac' AND action = {action}"
            )
            .insert()
            .await?;
        }
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, is_active) VALUES
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'rel-owner', 'EK-R01', 'Owner Releases', 'ro@example.test', true),
         ({EMP_MANAGER}::uuid, {ROLE_MANAGER}::uuid, 'rel-manager', 'EK-R02', 'Manager Releases', 'rm@example.test', true),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'rel-staff', 'EK-R03', 'Staff Releases', 'rs@example.test', true),
         ({EMP_INACTIVE}::uuid, {ROLE_STAFF}::uuid, 'rel-inactive', 'EK-R04', 'Inactive Staff', 'ri@example.test', false),
         ({EMP_UNLINKED}::uuid, {ROLE_STAFF}::uuid, null, 'EK-R05', 'Unlinked Staff', 'ru@example.test', true)"
    )
    .insert()
    .await?;

    Ok(Tokens {
        owner: support::session_token("rel-owner").await,
        manager: support::session_token("rel-manager").await,
        staff: support::session_token("rel-staff").await,
    })
}

async fn seed_sample_releases() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO app_releases (
            id, platform, version, build_number, title, changelog,
            download_url, file_object_key, file_size_bytes, is_mandatory, is_published, published_at, created_at
         ) VALUES
         ({REL_AND_5}::uuid, 'android', '1.2.0', 5, 'Rilis Lama', '[\"Perbaikan bug\"]'::jsonb, 'https://cdn.example.test/ek-1.2.0.apk', null, null, false, true, '2026-12-01T10:00:00Z'::timestamptz, '2026-12-01T10:00:00Z'::timestamptz),
         ({REL_AND_7}::uuid, 'android', '1.3.0', 7, 'Rilis Menengah', '[\"Fitur POS baru\"]'::jsonb, 'https://my.ekalliptus.com', 'releases/android/app-130.apk', 38000000, false, true, '2026-12-02T10:00:00Z'::timestamptz, '2026-12-02T10:00:00Z'::timestamptz),
         ({REL_AND_9}::uuid, 'android', '1.4.0', 9, 'Rilis Terbaru APK', '[\"Stabilitas absensi\", \"Cepat\"]'::jsonb, 'https://my.ekalliptus.com', 'releases/android/app-140.apk', 42123456, true, true, '2026-12-03T10:00:00Z'::timestamptz, '2026-12-03T10:00:00Z'::timestamptz),
         ({REL_AND_DRAFT}::uuid, 'android', '1.5.0', 10, 'Draft Android', '[\"Belum rilis\"]'::jsonb, 'https://my.ekalliptus.com', null, null, false, false, '2026-12-04T10:00:00Z'::timestamptz, '2026-12-04T10:00:00Z'::timestamptz),
         ({REL_WEB_4}::uuid, 'web', '1.4.0', 4, 'Web Release v1.4.0', '[\"Tampilan portofolio baru\"]'::jsonb, 'https://my.ekalliptus.com', null, null, false, true, '2026-12-03T11:00:00Z'::timestamptz, '2026-12-03T11:00:00Z'::timestamptz)"
    )
    .insert()
    .await?;

    Ok(())
}

#[laravel::test(app = with_releases_sessions)]
async fn public_version_and_changelog_compute_updates_pending_releases_and_download_urls(
    app: Application,
) -> laravel::Result<()> {
    seed_sample_releases().await?;

    let v_res = app
        .get(format!(
            "{APP_BASE}/version?platform=android&current_version=1.2.0&current_build=5"
        ))
        .await;
    v_res.assert_ok();
    let v_json = v_res.json();
    assert_eq!(v_json["platform"], "android");
    assert_eq!(v_json["current_version"], "1.2.0");
    assert_eq!(v_json["current_build"], 5);
    assert_eq!(v_json["has_update"], true);
    assert_eq!(v_json["latest"]["id"], REL_AND_9);
    assert_eq!(v_json["latest"]["build_number"], 9);
    assert_eq!(v_json["latest"]["has_apk"], true);
    assert_eq!(v_json["latest"]["file_size_bytes"], "42123456");
    assert_eq!(
        v_json["latest"]["download_url"],
        "https://erp-api.ekalliptus.com/api/app/download/android?build=9"
    );

    let pending = v_json["pending_releases"].as_array().expect("pending_releases");
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0]["id"], REL_AND_9);
    assert_eq!(pending[1]["id"], REL_AND_7);

    let all_releases = v_json["releases"].as_array().expect("releases");
    assert_eq!(all_releases.len(), 3);
    assert_eq!(all_releases[2]["id"], REL_AND_5);
    assert_eq!(all_releases[2]["has_apk"], false);
    assert_eq!(all_releases[2]["download_url"], "https://cdn.example.test/ek-1.2.0.apk");

    // Same build -> no update
    let current = app
        .get(format!(
            "{APP_BASE}/version?platform=android&current_version=1.4.0&current_build=9"
        ))
        .await;
    current.assert_ok();
    assert_eq!(current.json()["has_update"], false);
    assert_eq!(current.json()["pending_releases"], json!([]));

    // Build 0 falls back to semver comparison
    let semver_only = app
        .get(format!(
            "{APP_BASE}/version?platform=android&current_version=1.3.0&current_build=0"
        ))
        .await;
    semver_only.assert_ok();
    assert_eq!(semver_only.json()["has_update"], true);
    assert_eq!(semver_only.json()["pending_releases"].as_array().unwrap().len(), 1);
    assert_eq!(semver_only.json()["pending_releases"][0]["id"], REL_AND_9);

    // Invalid platform falls back to android
    let fallback_plat = app.get(format!("{APP_BASE}/version?platform=ios")).await;
    fallback_plat.assert_ok();
    assert_eq!(fallback_plat.json()["platform"], "android");

    // Web platform query
    let web_res = app
        .get(format!(
            "{APP_BASE}/version?platform=web&current_version=1.3.0&current_build=3"
        ))
        .await;
    web_res.assert_ok();
    assert_eq!(web_res.json()["platform"], "web");
    assert_eq!(web_res.json()["has_update"], true);
    assert_eq!(web_res.json()["latest"]["id"], REL_WEB_4);
    assert_eq!(web_res.json()["latest"]["has_apk"], false);
    assert_eq!(web_res.json()["latest"]["download_url"], "https://my.ekalliptus.com");

    // Public changelog
    let changelog = app.get(format!("{APP_BASE}/changelog?platform=android")).await;
    changelog.assert_ok();
    let cl_json = changelog.json();
    assert_eq!(cl_json["platform"], "android");
    let cl_rows = cl_json["releases"].as_array().expect("changelog releases");
    assert_eq!(cl_rows.len(), 3);
    assert_eq!(cl_rows[0]["build_number"], 9);
    assert_eq!(cl_rows[1]["build_number"], 7);
    assert_eq!(cl_rows[2]["build_number"], 5);

    Ok(())
}

#[laravel::test(app = with_releases_sessions)]
async fn public_download_android_redirects_returns_json_and_handles_fallbacks_and_errors(
    app: Application,
) -> laravel::Result<()> {
    app.get(format!("{APP_BASE}/download/android"))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Rilis Android tidak ditemukan." }));

    db::query!(
        "INSERT INTO app_releases (
            id, platform, version, build_number, title, changelog,
            download_url, file_object_key, file_size_bytes, file_sha256, is_published
         ) VALUES
         ('00000000-0000-4000-8000-00000000b911'::uuid, 'android', '1.4.2', 12, 'APK v1.4.2', '[\"Build 12\"]'::jsonb, 'https://my.ekalliptus.com', 'releases/android/app-142.apk', 51234567, '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef', true),
         ('00000000-0000-4000-8000-00000000b912'::uuid, 'android', '1.4.0', 10, 'External CDN', '[\"Build 10\"]'::jsonb, 'https://cdn.example.test/ekalliptus-1.4.0.apk', null, 40000000, null, true),
         ('00000000-0000-4000-8000-00000000b913'::uuid, 'android', '1.3.8', 8, 'Self Loop URL', '[\"Build 8\"]'::jsonb, 'https://erp-api.ekalliptus.com/api/app/download/android?build=8', null, null, null, true),
         ('00000000-0000-4000-8000-00000000b914'::uuid, 'android', '1.5.0', 15, 'Draft Unpublished', '[\"Draft\"]'::jsonb, 'https://my.ekalliptus.com', 'releases/android/app-150.apk', 52000000, null, false)"
    )
    .insert()
    .await?;

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/assets/releases/android/app-142.apk",
        |req: &client::Request| {
            assert_eq!(req.data()["expiresIn"], 900);
            client::response()
                .json(json!({ "signedURL": "/object/sign/assets/releases/android/app-142.apk?token=apk-tok" }))
        },
    );

    let expected_signed = "https://supabase.example.test/storage/v1/object/sign/assets/releases/android/app-142.apk?token=apk-tok&download=MyEkalliptus-v1.4.2.apk";

    let redirect_res = app.get(format!("{APP_BASE}/download/android")).await;
    redirect_res.assert_status(302);
    redirect_res.assert_header("location", expected_signed);

    app.get(format!("{APP_BASE}/download/android?format=json"))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "download_url": expected_signed,
            "filename": "MyEkalliptus-v1.4.2.apk",
            "version": "1.4.2",
            "build_number": 12,
            "file_size_bytes": "51234567",
            "file_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        }));

    // Specific external fallback build
    let ext_redirect = app.get(format!("{APP_BASE}/download/android?build=10")).await;
    ext_redirect.assert_status(302);
    ext_redirect.assert_header("location", "https://cdn.example.test/ekalliptus-1.4.0.apk");

    app.get(format!("{APP_BASE}/download/android?build=10&format=json"))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "download_url": "https://cdn.example.test/ekalliptus-1.4.0.apk",
            "filename": "MyEkalliptus-v1.4.0.apk",
            "version": "1.4.0",
            "build_number": 10,
            "file_size_bytes": "40000000",
            "file_sha256": null
        }));

    // Self-loop download_url without file_object_key must return 404
    app.get(format!("{APP_BASE}/download/android?build=8"))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "File APK belum tersedia untuk rilis ini." }));

    // Unpublished / non-existent build -> 404
    app.get(format!("{APP_BASE}/download/android?build=15"))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Rilis Android tidak ditemukan." }));
    app.get(format!("{APP_BASE}/download/android?build=999"))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Rilis Android tidak ditemukan." }));

    Ok(())
}

#[laravel::test(app = with_releases_sessions)]
async fn admin_routes_enforce_auth_permissions_owner_role_and_validation(app: Application) -> laravel::Result<()> {
    let tokens = seed_employees().await?;
    let sample_id = REL_AND_9;

    app.post(format!("{APP_BASE}/releases"))
        .json(json!({}))
        .await
        .assert_unauthorized();
    app.post(format!("{APP_BASE}/releases/{sample_id}/notify"))
        .await
        .assert_unauthorized();
    app.delete(format!("{APP_BASE}/releases/{sample_id}"))
        .await
        .assert_unauthorized();

    // Staff without rbac:update / rbac:delete -> permission middleware 403
    let staff_post = app
        .post(format!("{APP_BASE}/releases"))
        .token(&tokens.staff)
        .json(json!({}))
        .await;
    staff_post.assert_forbidden();
    assert_eq!(staff_post.json()["required"], "rbac:update");

    let staff_del = app
        .delete(format!("{APP_BASE}/releases/{sample_id}"))
        .token(&tokens.staff)
        .await;
    staff_del.assert_forbidden();
    assert_eq!(staff_del.json()["required"], "rbac:delete");

    // Non-owner manager who DOES have rbac:update and rbac:delete -> Owner-only 403
    app.post(format!("{APP_BASE}/releases"))
        .token(&tokens.manager)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: hanya Owner yang dapat mempublikasikan rilis aplikasi."
        }));
    app.post(format!("{APP_BASE}/releases/{sample_id}/notify"))
        .token(&tokens.manager)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: hanya Owner yang dapat mengirim notifikasi pembaruan."
        }));
    app.delete(format!("{APP_BASE}/releases/{sample_id}"))
        .token(&tokens.manager)
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: hanya Owner yang dapat menghapus rilis aplikasi."
        }));

    // Owner validation errors
    let non_obj = app
        .post(format!("{APP_BASE}/releases"))
        .token(&tokens.owner)
        .json(json!(["bad"]))
        .await;
    non_obj.assert_bad_request();
    assert!(non_obj.json()["error"]["formErrors"][0].is_string());

    let bad_fields = app
        .post(format!("{APP_BASE}/releases"))
        .token(&tokens.owner)
        .json(json!({
            "platform": "ios",
            "version": "1.2",
            "build_number": 0,
            "title": "ab",
            "changelog": [],
            "download_url": "ftp://bad.example.com/file",
            "file_object_key": "ab",
            "file_size_bytes": -5,
            "file_sha256": "not-a-sha256",
            "is_mandatory": "yes"
        }))
        .await;
    bad_fields.assert_bad_request();
    let errs = &bad_fields.json()["error"]["fieldErrors"];
    for field in [
        "platform",
        "version",
        "build_number",
        "title",
        "changelog",
        "download_url",
        "file_object_key",
        "file_size_bytes",
        "file_sha256",
        "is_mandatory",
    ] {
        assert!(errs[field][0].is_string(), "expected error for field {field}");
    }

    Ok(())
}

#[laravel::test(app = with_releases_publish_fcm)]
async fn owner_publishes_release_writes_audit_notifications_dispatches_fcm_and_rejects_duplicate_build(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_employees().await?;

    let tok_owner_flutter = "rel-flutter-owner-token-00000000000000000001";
    let tok_staff_flutter = "rel-flutter-staff-token-00000000000000000002";
    let tok_staff_web = "rel-web-staff-token-000000000000000000000003";

    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform) VALUES
         ('rel-owner', {tok_owner_flutter}, 'flutter'),
         ('rel-staff', {tok_staff_flutter}, 'flutter'),
         ('rel-staff', {tok_staff_web}, 'web')"
    )
    .insert()
    .await?;

    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "ya29.rel-pub", "expires_in": 3600 }),
        )
        .with(
            "fcm.googleapis.com/v1/projects/ekalliptus-rel-publish/messages:send",
            json!({ "name": "projects/ekalliptus-rel-publish/messages/ok" }),
        );

    let upper_sha256 = "A".repeat(64);
    let lower_sha256 = "a".repeat(64);
    let res = app
        .post(format!("{APP_BASE}/releases"))
        .token(&tokens.owner)
        .json(json!({
            "platform": "android",
            "version": "1.5.0",
            "build_number": 20,
            "title": "Rilis Fitur Notifikasi",
            "changelog": ["Push update otomatis", "Perbaikan absensi"],
            "file_object_key": "releases/android/v150.apk",
            "file_size_bytes": "55000000",
            "file_sha256": upper_sha256,
            "is_mandatory": true
        }))
        .await;
    res.assert_created();

    let body = res.json();
    let release_id = body["release"]["id"].as_str().expect("release id").to_owned();
    assert_eq!(body["release"]["platform"], "android");
    assert_eq!(body["release"]["version"], "1.5.0");
    assert_eq!(body["release"]["build_number"], 20);
    assert_eq!(body["release"]["file_size_bytes"], "55000000");
    assert_eq!(body["release"]["file_sha256"], lower_sha256);
    assert_eq!(body["release"]["has_apk"], true);
    assert_eq!(body["release"]["is_mandatory"], true);
    assert_eq!(body["release"]["is_published"], true);
    assert_eq!(
        body["release"]["download_url"],
        "https://erp-api.ekalliptus.com/api/app/download/android?build=20"
    );
    assert_eq!(body["notification"]["recipients"], 3);
    assert_eq!(
        body["notification"]["push"],
        json!({
            "claimed": 3,
            "sent": 2,
            "failed": 0,
            "deadTokensRemoved": 0
        })
    );

    // Stored download_url falls back to DEFAULT_UPDATE_URL in DB even though response computes public APK route
    let stored_download_url = db::query!("SELECT download_url FROM app_releases WHERE id = {release_id}::uuid")
        .scalar::<String>()
        .await?;
    assert_eq!(stored_download_url.as_deref(), Some("https://my.ekalliptus.com"));

    // Audit log recorded under rbac / publish_app_release
    let audit_action = db::query!(
        "SELECT module || ':' || action FROM audit_logs WHERE entity_id = {release_id} ORDER BY created_at DESC LIMIT 1"
    )
    .scalar::<String>()
    .await?;
    assert_eq!(audit_action.as_deref(), Some("rbac:publish_app_release"));

    // Only active employees with auth_user_id (owner, manager, staff = 3) receive notifications, and all are pushed
    let notif_count = db::query!(
        "SELECT count(*)::int FROM notifications WHERE entity_id = {release_id} AND module = 'app_update' AND event_type = 'app_release_published' AND pushed_at IS NOT NULL"
    )
    .scalar::<i32>()
    .await?;
    assert_eq!(notif_count, Some(3));

    http.assert_sent(|req| {
        req.url().ends_with("/messages:send")
            && req.data()["message"]["token"] == tok_owner_flutter
            && req.data()["message"]["data"]["release_platform"] == "android"
            && req.data()["message"]["data"]["version"] == "1.5.0"
            && req.data()["message"]["data"]["build_number"] == "20"
    });
    http.assert_sent(|req| req.data()["message"]["token"] == tok_staff_flutter);
    http.assert_not_sent(|req| req.data()["message"]["token"] == tok_staff_web);

    // Duplicate (platform, build_number) -> 409
    app.post(format!("{APP_BASE}/releases"))
        .token(&tokens.owner)
        .json(json!({
            "platform": "android",
            "version": "1.5.1",
            "build_number": 20,
            "title": "Build Duplikat",
            "changelog": ["Duplikat build"]
        }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({
            "error": "Nomor build untuk platform tersebut sudah terdaftar."
        }));

    Ok(())
}

#[laravel::test(app = with_releases_notify_fcm)]
async fn owner_renotifies_published_release_and_rejects_invalid_or_unpublished(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_employees().await?;
    seed_sample_releases().await?;

    let web_rel_id = "00000000-0000-4000-8000-00000000b921";
    db::query!(
        "INSERT INTO app_releases (
            id, platform, version, build_number, title, changelog, download_url, is_published
         ) VALUES (
            {web_rel_id}::uuid, 'web', '1.6.0', 8, 'Pembaruan Dashboard', '[\"Dashboard baru\"]'::jsonb, 'https://my.ekalliptus.com', true
         )"
    )
    .insert()
    .await?;

    let tok_staff_web = "rel-renotify-web-token-0000000000000000001";
    let tok_staff_flutter = "rel-renotify-flutter-token-000000000000000002";
    db::query!(
        "INSERT INTO device_tokens (auth_user_id, token, platform) VALUES
         ('rel-staff', {tok_staff_web}, 'web'),
         ('rel-staff', {tok_staff_flutter}, 'flutter')"
    )
    .insert()
    .await?;

    app.post(format!("{APP_BASE}/releases/bukan-uuid/notify"))
        .token(&tokens.owner)
        .await
        .assert_bad_request();

    app.post(format!(
        "{APP_BASE}/releases/00000000-0000-4000-8000-00000000ffff/notify"
    ))
    .token(&tokens.owner)
    .await
    .assert_not_found()
    .assert_exact_json(json!({ "error": "Rilis aplikasi tidak ditemukan." }));

    app.post(format!("{APP_BASE}/releases/{REL_AND_DRAFT}/notify"))
        .token(&tokens.owner)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Rilis belum dipublikasikan." }));

    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "ya29.rel-ntf", "expires_in": 3600 }),
        )
        .with(
            "fcm.googleapis.com/v1/projects/ekalliptus-rel-notify/messages:send",
            json!({ "name": "projects/ekalliptus-rel-notify/messages/w1" }),
        );

    let res = app
        .post(format!("{APP_BASE}/releases/{web_rel_id}/notify"))
        .token(&tokens.owner)
        .await;
    res.assert_ok();
    res.assert_exact_json(json!({
        "ok": true,
        "release_id": web_rel_id,
        "recipients": 3,
        "push": {
            "claimed": 3,
            "sent": 1,
            "failed": 0,
            "deadTokensRemoved": 0
        }
    }));

    let audit_recipients = db::query!(
        "SELECT after_data->>'recipients' FROM audit_logs WHERE action = 'notify_app_release' AND entity_id = {web_rel_id}"
    )
    .scalar::<String>()
    .await?;
    assert_eq!(audit_recipients.as_deref(), Some("3"));

    let notif_title = db::query!("SELECT title FROM notifications WHERE entity_id = {web_rel_id} LIMIT 1")
        .scalar::<String>()
        .await?;
    assert_eq!(notif_title.as_deref(), Some("Pembaruan Web MyEkalliptus v1.6.0"));

    http.assert_sent(|req| req.data()["message"]["token"] == tok_staff_web);
    http.assert_not_sent(|req| req.data()["message"]["token"] == tok_staff_flutter);

    Ok(())
}

#[laravel::test(app = with_releases_sessions)]
async fn owner_deletes_release_protecting_last_active_published_release_per_platform(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_employees().await?;

    db::query!(
        "INSERT INTO app_releases (
            id, platform, version, build_number, title, changelog, is_published
         ) VALUES
         ({REL_AND_5}::uuid, 'android', '1.2.0', 5, 'Android Aktif 1', '[\"v1.2\"]'::jsonb, true),
         ({REL_AND_DRAFT}::uuid, 'android', '1.3.0', 6, 'Android Draft', '[\"Draft\"]'::jsonb, false),
         ({REL_WEB_4}::uuid, 'web', '1.4.0', 4, 'Web Aktif 1', '[\"Web\"]'::jsonb, true)"
    )
    .insert()
    .await?;

    app.delete(format!("{APP_BASE}/releases/bukan-uuid"))
        .token(&tokens.owner)
        .await
        .assert_bad_request();

    app.delete(format!("{APP_BASE}/releases/00000000-0000-4000-8000-00000000ffff"))
        .token(&tokens.owner)
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Rilis aplikasi tidak ditemukan." }));

    // Last published release on android cannot be deleted
    app.delete(format!("{APP_BASE}/releases/{REL_AND_5}"))
        .token(&tokens.owner)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({
            "error": "Minimal harus ada satu rilis aktif pada platform tersebut."
        }));
    app.assert_database_count("app_releases", 3).await;

    // Deleting an unpublished draft succeeds even when only 1 published release exists
    app.delete(format!("{APP_BASE}/releases/{REL_AND_DRAFT}"))
        .token(&tokens.owner)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "id": REL_AND_DRAFT }));

    let draft_audit = db::query!(
        "SELECT after_data IS NULL AND before_data->>'id' = {REL_AND_DRAFT} FROM audit_logs WHERE action = 'delete_app_release' AND entity_id = {REL_AND_DRAFT}"
    )
    .scalar::<bool>()
    .await?;
    assert_eq!(draft_audit, Some(true));

    // Seed a 2nd published android release, then delete the 1st
    db::query!(
        "INSERT INTO app_releases (
            id, platform, version, build_number, title, changelog, is_published
         ) VALUES ({REL_AND_7}::uuid, 'android', '1.3.0', 7, 'Android Aktif 2', '[\"v1.3\"]'::jsonb, true)"
    )
    .insert()
    .await?;

    app.delete(format!("{APP_BASE}/releases/{REL_AND_5}"))
        .token(&tokens.owner)
        .await
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "id": REL_AND_5 }));
    app.assert_database_count("app_releases", 2).await;

    Ok(())
}
