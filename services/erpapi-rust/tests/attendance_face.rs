mod support;

use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};

const FACE_STATUS: &str = "/api/attendance/face-status";
const FACE_IMAGE: &str = "/api/attendance/face-reference-image";
const FACE_ENROLL: &str = "/api/attendance/face-enroll";
const FACE_VERIFY: &str = "/api/attendance/face-verify";

const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000e701";
const ROLE_GUEST: &str = "00000000-0000-4000-8000-00000000e702";

const STAFF: &str = "00000000-0000-4000-8000-00000000e711";
const GUEST: &str = "00000000-0000-4000-8000-00000000e712";

const NOW: &str = "2026-12-04T10:00:00.000Z";

fn selfie(filename: &str) -> String {
    format!("selfie/{STAFF}/{filename}")
}

/// The distance between two orthogonal unit faces, the way the service reports it: four decimal places.
fn orthogonal_distance() -> f64 {
    (2.0_f64.sqrt() * 10_000.0).round() / 10_000.0
}

fn basis(len: usize, index: usize) -> Vec<f64> {
    (0..len).map(|i| if i == index { 1.0 } else { 0.0 }).collect()
}

/// Two models enrolled from three web samples, with a blank pose that parsing must drop.
fn enrolled_descriptors() -> Value {
    json!({
        "web_faceapi_128d": basis(128, 0),
        "web_faceapi_128d_samples": [basis(128, 0), basis(128, 1), basis(128, 2)],
        "mobile_facenet_192d": basis(192, 0),
        "meta": { "poses": ["front", "   ", "left"], "sample_count": 2, "platform": "web" }
    })
}

struct Tokens {
    staff: String,
    guest: String,
}

async fn seed(face_descriptors: Option<Value>, reference_key: Option<&str>) -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_STAFF}::uuid, 'staff', 'Staff'),
         ({ROLE_GUEST}::uuid, 'guest', 'Guest')"
    )
    .insert()
    .await?;

    for action in ["view", "create"] {
        db::query!("INSERT INTO permissions (module, action) VALUES ('attendance', {action}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO role_permissions (role_id, permission_id)
             SELECT {ROLE_STAFF}::uuid, id FROM permissions WHERE module = 'attendance' AND action = {action}"
        )
        .insert()
        .await?;
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email, face_descriptors, face_reference_selfie_key)
         VALUES
            ({STAFF}::uuid, {ROLE_STAFF}::uuid, 'face-staff', 'EK-F01', 'Wajah Staf', 'face@example.test', {face_descriptors}, {reference_key}),
            ({GUEST}::uuid, {ROLE_GUEST}::uuid, 'face-guest', 'EK-F02', 'Tanpa Izin', 'guest@example.test', null, null)"
    )
    .insert()
    .await?;

    Ok(Tokens {
        staff: support::session_token("face-staff").await,
        guest: support::session_token("face-guest").await,
    })
}

#[laravel::test(app = support::with_storage_sessions)]
async fn face_status_reports_enrollment_and_signs_the_reference_photo(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-04T10:00:00Z".parse::<Timestamp>()?);

    let tokens = seed(Some(enrolled_descriptors()), Some(&selfie("ref.jpg"))).await?;
    let enrolled_at = "2026-12-01T10:00:00Z".parse::<Timestamp>()?;
    db::query!("UPDATE employees SET face_enrolled_at = {enrolled_at} WHERE id = {STAFF}::uuid")
        .update()
        .await?;

    let _http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/assets/*",
        |request: &client::Request| {
            let path = request
                .url()
                .split("/storage/v1")
                .nth(1)
                .expect("storage path")
                .to_owned();
            client::response().json(json!({ "signedURL": format!("http://supabase-envoy:8000{path}?token=sig") }))
        },
    );

    app.get(FACE_STATUS).await.assert_unauthorized();

    let res = app.get(FACE_STATUS).token(&tokens.staff).await;
    res.assert_ok().assert_exact_json(json!({
        "enrolled": true,
        "enrolled_at": "2026-12-01T10:00:00.000Z",
        "models": ["web_faceapi_128d", "mobile_facenet_192d"],
        "has_reference_photo": true,
        "reference_photo_url": format!("https://supabase.example.test/storage/v1/object/sign/assets/selfie/{STAFF}/ref.jpg?token=sig"),
        "sample_count": 3,
        "poses": ["front", "left"],
        "is_multi_pose": true
    }));

    // The raw mobile descriptor is only released to the mobile app that asks for it.
    let web_mobile = app
        .get(format!("{FACE_STATUS}?include_mobile_descriptor=1"))
        .token(&tokens.staff)
        .await;
    web_mobile.assert_ok();
    assert!(web_mobile.json().get("mobile_descriptor").is_none());

    let flutter_mobile = app
        .get(format!("{FACE_STATUS}?include_mobile_descriptor=1"))
        .token(&tokens.staff)
        .header("x-platform", "flutter")
        .await;
    flutter_mobile.assert_ok();
    let flutter_json = flutter_mobile.json();
    assert_eq!(flutter_json["mobile_descriptor"], json!(basis(192, 0)));
    assert_eq!(flutter_json["mobile_descriptors"], json!([basis(192, 0)]));
    assert_eq!(
        flutter_json["models"],
        json!(["web_faceapi_128d", "mobile_facenet_192d"])
    );
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn face_reference_requires_an_owned_selfie_before_storage_access(app: Application) -> laravel::Result<()> {
    let tokens = seed(None, None).await?;
    let http = client::fake().with("*", client::response().json(json!({ "signedURL": "/signed" })));
    for key in [
        format!("selfie/{GUEST}/ref.jpg"),
        format!("avatar/{STAFF}/ref.jpg"),
        format!("selfie/{STAFF}/../ref.jpg"),
        format!("selfie/{STAFF}/%2e%2e/ref.jpg"),
        format!("selfie/{STAFF}/ref%252fname.jpg"),
    ] {
        // Legacy rows predate the enrollment check. Never pass such a reference to storage.
        db::query!("UPDATE employees SET face_reference_selfie_key = {key} WHERE id = {STAFF}::uuid")
            .update()
            .await?;
        app.get("/api/me/profile-summary")
            .token(&tokens.staff)
            .await
            .assert_ok()
            .assert_json(json!({
                "face_enrollment": { "has_reference_photo": false, "reference_photo_url": null }
            }));
        app.get(FACE_STATUS)
            .token(&tokens.staff)
            .await
            .assert_ok()
            .assert_json(json!({
                "has_reference_photo": false, "reference_photo_url": null
            }));
        app.get(FACE_IMAGE).token(&tokens.staff).await.assert_not_found();
        app.post(FACE_ENROLL)
            .token(&tokens.staff)
            .json(json!({
                "face_model": "web_faceapi_128d", "face_descriptor": basis(128, 0), "selfie_object_key": key
            }))
            .await
            .assert_forbidden();
    }
    http.assert_nothing_sent();
    app.assert_database_count("audit_logs", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn face_status_without_enrollment_reports_empty_state(app: Application) -> laravel::Result<()> {
    let tokens = seed(None, None).await?;

    let res = app.get(FACE_STATUS).token(&tokens.staff).await;
    res.assert_ok().assert_exact_json(json!({
        "enrolled": false,
        "enrolled_at": null,
        "models": [],
        "has_reference_photo": false,
        "reference_photo_url": null,
        "sample_count": 0,
        "poses": [],
        "is_multi_pose": false
    }));
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn face_reference_image_streams_the_object_or_answers_404(app: Application) -> laravel::Result<()> {
    let tokens = seed(None, None).await?;

    app.get(FACE_IMAGE)
        .token(&tokens.staff)
        .await
        .assert_not_found()
        .assert_exact_json(json!({
            "error": "Foto referensi wajah belum tersedia."
        }));

    let http = client::fake().with(
        "supabase.internal.test/storage/v1/object/authenticated/assets/*",
        client::response()
            .header("content-type", "application/octet-stream")
            .body("pretend-image-bytes"),
    );

    let jpg_key = selfie("ref.jpg");
    db::query!("UPDATE employees SET face_reference_selfie_key = {jpg_key} WHERE id = {STAFF}::uuid")
        .update()
        .await?;
    let jpeg = app.get(FACE_IMAGE).token(&tokens.staff).await;
    jpeg.assert_ok();
    assert_eq!(jpeg.text(), "pretend-image-bytes");
    assert_eq!(jpeg.header("content-type"), Some("image/jpeg"));
    assert_eq!(jpeg.header("cache-control"), Some("private, max-age=300"));

    let png_key = selfie("ref.PNG");
    db::query!("UPDATE employees SET face_reference_selfie_key = {png_key} WHERE id = {STAFF}::uuid")
        .update()
        .await?;
    let png = app.get(FACE_IMAGE).token(&tokens.staff).await;
    png.assert_ok();
    assert_eq!(png.header("content-type"), Some("image/png"));

    http.assert_sent(|request| {
        request
            .url()
            .contains(&format!("/storage/v1/object/authenticated/assets/{png_key}"))
            && request.has_header("apikey", "service-role-secret")
    });
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn face_enroll_bridges_replaces_and_verifies_descriptors(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-04T10:00:00Z".parse::<Timestamp>()?);
    let tokens = seed(None, None).await?;

    app.post(FACE_ENROLL)
        .token(&tokens.guest)
        .json(json!({
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(128, 0),
            "selfie_object_key": selfie("x.jpg")
        }))
        .await
        .assert_forbidden();

    for (body, field) in [
        (
            json!({ "face_model": "web_faceapi_128d", "face_descriptor": basis(128, 0) }),
            "selfie_object_key",
        ),
        (
            json!({ "face_model": "iris", "face_descriptor": basis(128, 0), "selfie_object_key": selfie("x.jpg") }),
            "face_model",
        ),
        (
            json!({ "face_model": "web_faceapi_128d", "face_descriptor": basis(10, 0), "selfie_object_key": selfie("x.jpg") }),
            "face_descriptor",
        ),
        (
            json!({
                "face_model": "web_faceapi_128d",
                "face_descriptor": basis(128, 0),
                "selfie_object_key": "ab"
            }),
            "selfie_object_key",
        ),
    ] {
        let res = app.post(FACE_ENROLL).token(&tokens.staff).json(body).await;
        res.assert_bad_request();
        assert!(
            res.json()["error"]["fieldErrors"][field][0].is_string(),
            "expected a fieldErrors entry for {field}"
        );
    }

    // A 192-long vector passes the shared length range but not the web model's exact length.
    app.post(FACE_ENROLL)
        .token(&tokens.staff)
        .json(json!({
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(192, 0),
            "selfie_object_key": selfie("x.jpg")
        }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Panjang atau format descriptor wajah tidak valid." }));

    app.assert_database_count("audit_logs", 0).await;

    let first = app
        .post(FACE_ENROLL)
        .token(&tokens.staff)
        .header("x-platform", "flutter")
        .json(json!({
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(128, 0),
            "face_samples": [basis(128, 0), basis(128, 1), basis(128, 2)],
            "enrollment_poses": ["front", "left", "right"],
            "selfie_object_key": selfie("first.jpg")
        }))
        .await;
    first.assert_created().assert_exact_json(json!({
        "enrolled": true,
        "enrolled_at": NOW,
        "models": ["web_faceapi_128d"],
        "sample_count": 3,
        "poses": ["front", "left", "right"],
        "is_multi_pose": true
    }));
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "platform": "flutter",
            "module": "attendance",
            "action": "enroll_face",
            "entity_id": STAFF,
            "after_data": {
                "face_model": "web_faceapi_128d",
                "reference_selfie_key": selfie("first.jpg"),
                "models": ["web_faceapi_128d"],
                "sample_count": 3,
                "poses": ["front", "left", "right"]
            }
        }),
    )
    .await;
    app.assert_database_has(
        "employees",
        json!({ "id": STAFF, "face_reference_selfie_key": selfie("first.jpg") }),
    )
    .await;

    // Re-enrolling the same model needs an explicit replace.
    app.post(FACE_ENROLL)
        .token(&tokens.staff)
        .json(json!({
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(128, 0),
            "selfie_object_key": selfie("again.jpg")
        }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({
            "error": "Wajah Anda sudah terdaftar. Perbarui data wajah melalui halaman Profil atau hubungi Owner/HR."
        }));

    // A second model may only be added by deriving it from the stored reference photo.
    app.post(FACE_ENROLL)
        .token(&tokens.staff)
        .json(json!({
            "face_model": "mobile_facenet_192d",
            "face_descriptor": basis(192, 0),
            "selfie_object_key": selfie("mobile.jpg")
        }))
        .await
        .assert_status(409)
        .assert_exact_json(json!({
            "error": "Wajah Anda sudah terdaftar pada perangkat lain. Sinkronkan dari foto referensi atau perbarui melalui halaman Profil."
        }));

    let bridged = app
        .post(FACE_ENROLL)
        .token(&tokens.staff)
        .json(json!({
            "face_model": "mobile_facenet_192d",
            "face_descriptor": basis(192, 0),
            "face_samples": [basis(192, 0), basis(192, 1)],
            "enrollment_poses": ["front"],
            "selfie_object_key": selfie("mobile.jpg"),
            "derived_from_reference": true
        }))
        .await;
    bridged.assert_created().assert_exact_json(json!({
        "enrolled": true,
        "enrolled_at": NOW,
        "models": ["web_faceapi_128d", "mobile_facenet_192d"],
        "sample_count": 3,
        "poses": ["front"],
        "is_multi_pose": true
    }));
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "module": "attendance",
            "action": "bridge_face_descriptor",
            "entity_id": STAFF,
            "after_data": {
                "face_model": "mobile_facenet_192d",
                "reference_selfie_key": selfie("first.jpg"),
                "models": ["web_faceapi_128d", "mobile_facenet_192d"],
                "sample_count": 3,
                "poses": ["front"]
            }
        }),
    )
    .await;
    // Bridging keeps the reference photo it was derived from.
    app.assert_database_has(
        "employees",
        json!({ "id": STAFF, "face_reference_selfie_key": selfie("first.jpg") }),
    )
    .await;

    let replaced = app
        .post(FACE_ENROLL)
        .token(&tokens.staff)
        .json(json!({
            "face_model": "web_faceapi_128d",
            "face_descriptor": basis(128, 3),
            "selfie_object_key": selfie("replace.jpg"),
            "replace": true
        }))
        .await;
    replaced.assert_ok().assert_exact_json(json!({
        "enrolled": true,
        "enrolled_at": NOW,
        "models": ["web_faceapi_128d"],
        "sample_count": 1,
        "poses": [],
        "is_multi_pose": false
    }));
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "module": "attendance",
            "action": "update_own_face",
            "entity_id": STAFF,
            "after_data": {
                "face_model": "web_faceapi_128d",
                "reference_selfie_key": selfie("replace.jpg"),
                "models": ["web_faceapi_128d"],
                "sample_count": 1,
                "poses": []
            }
        }),
    )
    .await;

    // A replaced enrollment drops the other model, which verify reports without an error.
    app.post(FACE_VERIFY)
        .token(&tokens.staff)
        .json(json!({ "face_model": "mobile_facenet_192d", "face_descriptor": basis(192, 0) }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "enrolled": true,
            "model_enrolled": false,
            "matched": false,
            "similarity_percent": 0,
            "distance": 99,
            "threshold": 0.56
        }));

    app.post(FACE_VERIFY)
        .token(&tokens.staff)
        .json(json!({ "face_model": "web_faceapi_128d", "face_descriptor": basis(128, 3) }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "enrolled": true,
            "model_enrolled": true,
            "matched": true,
            "similarity_percent": 100,
            "distance": 0,
            "threshold": 0.52
        }));

    app.post(FACE_VERIFY)
        .token(&tokens.staff)
        .json(json!({ "face_model": "web_faceapi_128d", "face_descriptor": basis(128, 4) }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "enrolled": true,
            "model_enrolled": true,
            "matched": false,
            "similarity_percent": 15,
            "distance": orthogonal_distance(),
            "threshold": 0.52
        }));

    app.post(FACE_VERIFY)
        .token(&tokens.staff)
        .json(json!({ "face_model": "web_faceapi_128d", "face_descriptor": basis(129, 0) }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Data descriptor wajah tidak valid." }));

    // Clearing the enrollment needs no attendance permission, matching the Node router.
    let guest_face = json!({ "web_faceapi_128d": basis(128, 0) });
    let guest_enrolled_at = "2026-12-02T08:00:00Z".parse::<Timestamp>()?;
    db::query!(
        "UPDATE employees
         SET face_descriptors = {guest_face}, face_reference_selfie_key = 'selfie/guest.jpg',
             face_enrolled_at = {guest_enrolled_at}
         WHERE id = {GUEST}::uuid"
    )
    .update()
    .await?;
    let cleared = app.delete(FACE_ENROLL).token(&tokens.guest).await;
    cleared
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "enrolled": false }));
    app.assert_database_has(
        "employees",
        json!({
            "id": GUEST,
            "face_descriptors": null,
            "face_reference_selfie_key": null,
            "face_enrolled_at": null
        }),
    )
    .await;

    app.delete(FACE_ENROLL).token(&tokens.staff).await.assert_ok();
    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": STAFF,
            "module": "attendance",
            "action": "delete_own_face",
            "entity_id": STAFF,
            "after_data": { "enrolled": false }
        }),
    )
    .await;
    app.assert_database_has(
        "employees",
        json!({ "id": STAFF, "face_descriptors": null, "face_enrolled_at": null }),
    )
    .await;

    app.post(FACE_VERIFY)
        .token(&tokens.staff)
        .json(json!({ "face_model": "web_faceapi_128d", "face_descriptor": basis(128, 0) }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "enrolled": false,
            "model_enrolled": false,
            "matched": false,
            "similarity_percent": 0,
            "distance": 99,
            "threshold": 0.52
        }));
    Ok(())
}

#[laravel::test(app = support::with_storage_sessions)]
async fn enrolling_refuses_foreign_selfie_keys_and_accepts_the_own_folder(app: Application) -> laravel::Result<()> {
    let tokens = seed(None, None).await?;
    let enrollment = |key: String| json!({ "face_model": "web_faceapi_128d", "face_descriptor": basis(128, 0), "selfie_object_key": key });

    // Anything outside the caller's own folder could name another object in the bucket.
    for key in ["invoices/secret.pdf", "selfie/x.jpg", "selfie/../invoices/a.pdf"] {
        app.post(FACE_ENROLL)
            .token(&tokens.staff)
            .json(enrollment(key.to_owned()))
            .await
            .assert_forbidden()
            .assert_exact_json(json!({ "error": "Forbidden: object_key selfie bukan milik akun Anda." }));
    }
    app.assert_database_has(
        "employees",
        json!({ "id": STAFF, "face_descriptors": null, "face_enrolled_at": null }),
    )
    .await;
    app.assert_database_count("audit_logs", 0).await;

    let own = format!("selfie/{STAFF}/1700000000000-ab12cd34-photo.jpg");
    app.post(FACE_ENROLL)
        .token(&tokens.staff)
        .json(enrollment(own.clone()))
        .await
        .assert_created();
    app.assert_database_has("employees", json!({ "id": STAFF, "face_reference_selfie_key": own }))
        .await;

    // Bridging a second model keeps the photo it was derived from, unless that photo can no longer be served.
    db::query!("UPDATE employees SET face_reference_selfie_key = 'invoices/secret.pdf' WHERE id = {STAFF}::uuid")
        .update()
        .await?;
    let fresh = format!("selfie/{STAFF}/1700000000001-ef56gh78-photo.jpg");
    app.post(FACE_ENROLL)
        .token(&tokens.staff)
        .json(json!({
            "face_model": "mobile_facenet_192d",
            "face_descriptor": basis(192, 0),
            "selfie_object_key": fresh,
            "derived_from_reference": true
        }))
        .await
        .assert_created();
    app.assert_database_has("employees", json!({ "id": STAFF, "face_reference_selfie_key": fresh }))
        .await;
    Ok(())
}
