mod support;

use app::models::print_device::hash_agent_token;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::{Application, db};

const PRESIGN: &str = "/api/print-agent/jobs/presign-upload";
const CLAIM: &str = "/api/print-agent/jobs/claim-next";
const SYNC: &str = "/api/print-agent/sync";
const TOKEN: &str = "test-only-storage-agent-token";
const DEVICE: &str = "00000000-0000-4000-8000-000000002a01";

fn storage_app() -> Application {
    support::with_storage()
}

async fn device() -> laravel::Result<()> {
    let hash = hash_agent_token(TOKEN);
    db::query!(
        "INSERT INTO print_devices (id, device_name, agent_token_hash) VALUES ({DEVICE}::uuid, 'Bridge', {hash})"
    )
    .insert()
    .await?;
    Ok(())
}

#[laravel::test(app = storage_app)]
async fn presign_returns_a_public_upload_url_and_never_the_service_key(app: Application) -> laravel::Result<()> {
    device().await?;
    let http = client::fake().with(
        "supabase.internal.test/storage/v1/object/upload/sign/assets/*",
        |request: &client::Request| {
            let path = request
                .url()
                .split("/storage/v1")
                .nth(1)
                .expect("storage path")
                .to_owned();
            client::response().json(json!({ "url": format!("http://supabase-envoy:8000{path}") }))
        },
    );

    let response = app
        .post(PRESIGN)
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({ "filename": "Kuitansi (1).PDF", "content_type": "application/pdf" }))
        .await;
    response.assert_ok();
    let body = response.json();
    let key = body["object_key"].as_str().expect("object key");
    assert!(
        key.starts_with("print-jobs/") && key.ends_with("-Kuitansi_1_.PDF"),
        "{key}"
    );
    let url = body["upload_url"].as_str().expect("upload url");
    assert_eq!(
        url,
        format!("https://supabase.example.test/storage/v1/object/upload/sign/assets/{key}")
    );
    assert_eq!(body["expires_in"], 900);
    assert!(!response.text().contains("service-role-secret"));

    http.assert_sent(|request| {
        request.url().contains("/storage/v1/object/upload/sign/assets/")
            && request.has_header("apikey", "service-role-secret")
            && request.has_header("x-upsert", "true")
    });
    Ok(())
}

#[laravel::test(app = storage_app)]
async fn presign_rejects_unprintable_files_and_bad_input(app: Application) -> laravel::Result<()> {
    device().await?;
    let http = client::fake();
    app.post(PRESIGN)
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({ "filename": "virus.exe", "content_type": "application/octet-stream" }))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Ekstensi atau tipe file \"virus.exe\" tidak didukung untuk cetak." }));
    for (key, value) in [
        ("filename", json!(" ")),
        ("filename", json!("x".repeat(181))),
        ("content_type", json!("ab")),
        ("file_size_bytes", json!(26_214_401)),
    ] {
        let mut body = json!({ "filename": "a.png", "content_type": "image/png" });
        body[key] = value;
        let response = app.post(PRESIGN).header("X-Print-Agent-Token", TOKEN).json(body).await;
        response.assert_bad_request();
        assert!(response.json()["error"]["fieldErrors"][key][0].is_string());
    }
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = storage_app)]
async fn claim_returns_a_download_url_and_records_the_claim(app: Application) -> laravel::Result<()> {
    device().await?;
    let http = client::fake().with(
        "supabase.internal.test/storage/v1/object/sign/assets/*",
        json!({ "signedURL": "http://supabase-envoy:8000/object/sign/assets/print-jobs/2026/12/abc.pdf?token=dl1" }),
    );
    let job = "00000000-0000-4000-8000-000000002b01";
    db::query!("INSERT INTO print_jobs (id, job_code, file_name, file_mime, file_size_bytes, file_object_key, total_price, status)
        VALUES ({job}::uuid, 'PRT-CLAIM', 'abc.pdf', 'application/pdf', 10, 'print-jobs/2026/12/abc.pdf', 1500, 'queued')")
        .insert()
        .await?;

    app.post(CLAIM).header("X-Print-Agent-Token", TOKEN).await.assert_ok().assert_json(json!({
        "download_url": "https://supabase.example.test/storage/v1/object/sign/assets/print-jobs/2026/12/abc.pdf?token=dl1",
        "job": { "id": job, "status": "printing", "device_id": DEVICE }
    }));
    app.assert_database_has(
        "audit_logs",
        json!({ "actor_id": null, "platform": "system", "module": "printer", "action": "claim_job", "entity_id": job }),
    )
    .await;
    app.assert_database_has("erp_events", json!({ "channel": "erp:printer", "event_type": "job_claimed", "payload": { "job_id": job, "job_code": "PRT-CLAIM", "device_id": DEVICE } })).await;
    http.assert_sent(|request| {
        request
            .url()
            .contains("/storage/v1/object/sign/assets/print-jobs/2026/12/abc.pdf")
    });
    Ok(())
}

#[laravel::test(app = storage_app)]
async fn failed_download_signing_leaves_the_job_queued_for_retry(app: Application) -> laravel::Result<()> {
    device().await?;
    let _http = client::fake().with("supabase.internal.test/*", client::failed_connection());
    db::query!(
        "INSERT INTO print_jobs (job_code, file_name, file_mime, file_size_bytes, file_object_key, status)
        VALUES ('PRT-RETRY', 'abc.pdf', 'application/pdf', 10, 'print-jobs/2026/12/abc.pdf', 'queued')"
    )
    .insert()
    .await?;
    app.post(CLAIM)
        .header("X-Print-Agent-Token", TOKEN)
        .await
        .assert_internal_server_error();
    app.assert_database_has(
        "print_jobs",
        json!({ "job_code": "PRT-RETRY", "status": "queued", "device_id": null }),
    )
    .await;
    app.assert_database_count("audit_logs", 0).await;
    Ok(())
}

#[laravel::test(app = storage_app)]
async fn sync_hands_out_a_fresh_signal_url(app: Application) -> laravel::Result<()> {
    device().await?;
    app.freeze_time();
    let _http = client::fake()
        .with(
            "supabase.internal.test/storage/v1/object/authenticated/assets/print-signals/wakeup.json",
            404,
        )
        .with(
            "supabase.internal.test/storage/v1/object/assets/*",
            json!({ "Key": "assets/print-signals/wakeup.json" }),
        )
        .with(
            "supabase.internal.test/storage/v1/object/sign/assets/print-signals/*",
            json!({ "signedURL": "/object/sign/assets/print-signals/wakeup.json?token=s1" }),
        );
    let response = app
        .post(SYNC)
        .header("X-Print-Agent-Token", TOKEN)
        .json(json!({ "include_job": false }))
        .await;
    response.assert_ok().assert_json(json!({
        "signal": { "url": "https://supabase.example.test/storage/v1/object/sign/assets/print-signals/wakeup.json?token=s1" }
    }));
    assert!(response.json()["signal"]["expires_at"].is_string());
    Ok(())
}
