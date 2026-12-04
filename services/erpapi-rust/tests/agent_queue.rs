mod support;

use app::models::print_device::hash_agent_token;
use laravel::{db, testing::prelude::*};

const HEADER: &str = "X-Print-Agent-Token";
const TOKEN: &str = "test-only-bridge-token-A";
const OTHER: &str = "test-only-bridge-token-B";
const A: &str = "00000000-0000-4000-8000-000000001a01";
const B: &str = "00000000-0000-4000-8000-000000001b01";
const PENDING: &str = "/api/print-agent/wa-outbox/pending";
const ACK: &str = "/api/print-agent/wa-outbox/00000000-0000-4000-8000-000000001c01/ack";
const CLAIM: &str = "/api/print-agent/jobs/claim-next";

async fn devices() -> laravel::Result<()> {
    for (id, token) in [(A, TOKEN), (B, OTHER)] {
        let hash = hash_agent_token(token);
        db::query!("INSERT INTO print_devices(id,device_name,agent_token_hash) VALUES ({id}::uuid,{id},{hash})")
            .insert()
            .await?;
    }
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn every_agent_route_requires_a_machine_credential(app: Application) -> laravel::Result<()> {
    for suffix in [
        "heartbeat",
        "sync",
        "command/ack",
        "jobs/presign-upload",
        "jobs/ingest",
        "jobs/claim-next",
        "jobs/bad/result",
        "wa-outbox/bad/ack",
    ] {
        app.post(format!("/api/print-agent/{suffix}"))
            .token("not-a-device")
            .json(json!({}))
            .await
            .assert_unauthorized()
            .assert_json(json!({"error":"Unauthorized: X-Print-Agent-Token tidak valid."}));
    }
    app.get(PENDING).header(HEADER, "short").await.assert_unauthorized();
    devices().await?;
    app.get(PENDING)
        .header(HEADER, "unknown-machine-token")
        .await
        .assert_unauthorized();
    app.get(PENDING).header(HEADER, TOKEN).await.assert_ok();
    db::query!("UPDATE print_devices SET is_active=false WHERE id={A}::uuid")
        .update()
        .await?;
    app.get(PENDING)
        .header(HEADER, TOKEN)
        .await
        .assert_unauthorized()
        .assert_json(json!({"error":"Unauthorized: token print bridge ditolak atau nonaktif."}));
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn outbox_retries_stop_at_five_and_only_the_target_device_can_ack(app: Application) -> laravel::Result<()> {
    devices().await?;
    db::query!("INSERT INTO print_wa_outbox(id,device_id,wa_chat_id,kind,message_text) VALUES ('00000000-0000-4000-8000-000000001c01',{A}::uuid,'chat','received','msg')").insert().await?;
    app.get(PENDING)
        .header(HEADER, OTHER)
        .await
        .assert_exact_json(json!({"messages":[]}));
    app.post(ACK)
        .header(HEADER, OTHER)
        .json(json!({"status":"sent"}))
        .await
        .assert_not_found();
    app.get(PENDING)
        .header(HEADER, TOKEN)
        .await
        .assert_json_count_at("messages", 1);
    app.post(ACK)
        .header(HEADER, TOKEN)
        .json(json!({"status":"bogus"}))
        .await
        .assert_bad_request();
    for n in 1..=5 {
        let state = if n == 5 { "failed" } else { "pending" };
        app.post(ACK)
            .header(HEADER, TOKEN)
            .json(json!({"status":"failed","error_message":"offline"}))
            .await
            .assert_ok()
            .assert_json(json!({"message":{"status":state,"attempt_count":n,"last_error":"offline"}}));
    }
    app.get(PENDING)
        .header(HEADER, TOKEN)
        .await
        .assert_exact_json(json!({"messages":[]}));
    Ok(())
}

#[laravel::test(app = support::with_database)]
async fn claim_never_takes_another_devices_queue(app: Application) -> laravel::Result<()> {
    devices().await?;
    db::query!("INSERT INTO print_jobs(job_code,source,device_id,file_name,file_mime,file_size_bytes,file_object_key,status) VALUES ('PRT-foreign','manual_web',{B}::uuid,'file.pdf','application/pdf',250,'print-jobs/file.pdf','queued')").insert().await?;
    app.post(CLAIM)
        .header(HEADER, TOKEN)
        .await
        .assert_ok()
        .assert_exact_json(json!({"job":null,"download_url":null}));
    Ok(())
}
