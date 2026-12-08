mod support;

use std::time::Duration;

use app::actions::realtime::{RealtimeErpEvent, RealtimeHub};
use laravel::Application;
use laravel::db;
use laravel::db::sqlx::postgres::PgPoolOptions;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const REALTIME_SEAL: &str = "/api/realtime/seal";
const REALTIME_EVENTS: &str = "/api/realtime/events";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000c101";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000c102";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000c103";
const ROLE_NOP: &str = "00000000-0000-4000-8000-00000000c104";

const EMP_OWNER: &str = "00000000-0000-4000-8000-00000000c111";
const EMP_HR: &str = "00000000-0000-4000-8000-00000000c112";
const EMP_STAFF: &str = "00000000-0000-4000-8000-00000000c113";
const EMP_STAFF2: &str = "00000000-0000-4000-8000-00000000c114";
const EMP_NOP: &str = "00000000-0000-4000-8000-00000000c115";

struct Tokens {
    owner: String,
    hr: String,
    staff: String,
    nop: String,
}

async fn seed_realtime_users() -> laravel::Result<Tokens> {
    db::query!(
        "INSERT INTO roles (id, code, name) VALUES
         ({ROLE_OWNER}::uuid, 'owner', 'Owner'),
         ({ROLE_HR}::uuid, 'hr', 'HR'),
         ({ROLE_STAFF}::uuid, 'staff', 'Staff'),
         ({ROLE_NOP}::uuid, 'guest', 'Guest')"
    )
    .insert()
    .await?;

    for (role, perms) in [
        (
            ROLE_OWNER,
            &[
                ("finance", "view"),
                ("finance", "create"),
                ("inventory", "view"),
                ("printer", "view"),
                ("attendance", "view"),
                ("blog", "view"),
                ("portfolio", "view"),
            ][..],
        ),
        (ROLE_HR, &[("attendance", "view")][..]),
        (ROLE_STAFF, &[("attendance", "view")][..]),
    ] {
        for &(module, action) in perms {
            db::query!("INSERT INTO permissions (module, action) VALUES ({module}, {action}) ON CONFLICT DO NOTHING")
                .insert()
                .await?;
            db::query!(
                "INSERT INTO role_permissions (role_id, permission_id)
                 SELECT {role}::uuid, id FROM permissions WHERE module = {module} AND action = {action}"
            )
            .insert()
            .await?;
        }
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({EMP_OWNER}::uuid, {ROLE_OWNER}::uuid, 'rt-owner', 'EK-RT1', 'Owner Realtime', 'rto@example.test'),
         ({EMP_HR}::uuid, {ROLE_HR}::uuid, 'rt-hr', 'EK-RT2', 'HR Realtime', 'rth@example.test'),
         ({EMP_STAFF}::uuid, {ROLE_STAFF}::uuid, 'rt-staff', 'EK-RT3', 'Staff One', 'rts1@example.test'),
         ({EMP_STAFF2}::uuid, {ROLE_STAFF}::uuid, 'rt-staff2', 'EK-RT4', 'Staff Two', 'rts2@example.test'),
         ({EMP_NOP}::uuid, {ROLE_NOP}::uuid, 'rt-nop', 'EK-RT9', 'Nop Realtime', 'rtn@example.test')"
    )
    .insert()
    .await?;

    Ok(Tokens {
        owner: support::session_token("rt-owner").await,
        hr: support::session_token("rt-hr").await,
        staff: support::session_token("rt-staff").await,
        nop: support::session_token("rt-nop").await,
    })
}

#[derive(Debug, PartialEq, Eq)]
struct SseFrame {
    event: Option<String>,
    id: Option<String>,
    data: Value,
}

fn parse_sse_frames(raw: &str) -> Vec<SseFrame> {
    let normalized = raw.replace("\r\n", "\n");
    let mut frames = Vec::new();
    for block in normalized.split("\n\n") {
        let trimmed = block.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut event = None;
        let mut id = None;
        let mut data_lines = Vec::new();
        for line in trimmed.lines() {
            if line.starts_with(':') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("event:") {
                event = Some(rest.trim_start().to_owned());
            } else if let Some(rest) = line.strip_prefix("id:") {
                id = Some(rest.trim_start().to_owned());
            } else if let Some(rest) = line.strip_prefix("data:") {
                data_lines.push(rest.trim_start());
            }
        }
        if !data_lines.is_empty() {
            let joined = data_lines.join("\n");
            let data: Value = serde_json::from_str(&joined).unwrap_or_else(|_| Value::String(joined));
            frames.push(SseFrame { event, id, data });
        }
    }
    frames
}

#[laravel::test(app = support::with_sessions)]
async fn seal_validates_feeds_enforces_module_permissions_and_returns_sse_channel(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;

    app.post(REALTIME_SEAL)
        .json(json!({ "feed": "erp:finance" }))
        .await
        .assert_unauthorized();

    let non_obj = app.post(REALTIME_SEAL).token(&tokens.owner).json(json!(["bad"])).await;
    non_obj.assert_bad_request();
    assert!(non_obj.json()["error"]["formErrors"][0].is_string());

    for payload in [json!({}), json!({ "feed": "unknown_feed" })] {
        let bad = app.post(REALTIME_SEAL).token(&tokens.owner).json(payload).await;
        bad.assert_bad_request();
        assert!(bad.json()["error"]["fieldErrors"]["feed"][0].is_string());
    }

    for (feed, required) in [
        ("erp:finance", "finance:view"),
        ("finance_accounts", "finance:view"),
        ("finance_transactions", "finance:view"),
        ("erp:inventory", "inventory:view"),
        ("inventory_stocks", "inventory:view"),
        ("erp:printer", "printer:view"),
        ("erp:blog", "blog:view"),
        ("erp:portfolio", "portfolio:view"),
        ("erp:attendance", "attendance:view"),
        ("attendances", "attendance:view"),
    ] {
        app.post(REALTIME_SEAL)
            .token(&tokens.nop)
            .json(json!({ "feed": feed }))
            .await
            .assert_forbidden()
            .assert_exact_json(json!({ "error": format!("Forbidden: {required} required.") }));
    }

    for (feed, expected_channel) in [
        ("erp:finance", "erp:finance"),
        ("finance_accounts", "erp:finance"),
        ("finance_transactions", "erp:finance"),
        ("erp:inventory", "erp:inventory"),
        ("inventory_stocks", "erp:inventory"),
        ("erp:printer", "erp:printer"),
        ("erp:blog", "erp:blog"),
        ("erp:portfolio", "erp:portfolio"),
        ("erp:attendance", "erp:attendance"),
        ("attendances", "erp:attendance"),
    ] {
        let sealed = app
            .post(REALTIME_SEAL)
            .token(&tokens.owner)
            .json(json!({ "feed": feed }))
            .await;
        sealed.assert_ok();
        let body = sealed.json();
        assert_eq!(body["mode"], "sse");
        assert_eq!(body["channel"], expected_channel);
        assert_eq!(body["stream_path"], REALTIME_EVENTS);
        assert_eq!(body["expires_in"], 60);
        let ticket = body["ticket"].as_str().expect("sse ticket");
        assert_eq!(ticket.len(), 64);
        assert!(ticket.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn events_enforces_auth_bearer_or_query_ticket_channel_validation_and_permissions(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;

    app.get(REALTIME_EVENTS).await.assert_unauthorized();
    app.get(format!("{REALTIME_EVENTS}?ticket=not-a-valid-ticket"))
        .await
        .assert_unauthorized();
    // Raw JWT in query string must be rejected even on SSE routes.
    app.get(format!("{REALTIME_EVENTS}?token={}", tokens.owner))
        .await
        .assert_unauthorized();

    // Non-SSE routes must keep rejecting `?token=` without a Bearer header.
    app.get(format!("/api/me?token={}", tokens.owner))
        .await
        .assert_unauthorized();

    app.get(format!("{REALTIME_EVENTS}?channel=erp:unknown"))
        .token(&tokens.owner)
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Invalid channel." }));

    for (query, required) in [
        ("", "finance:view"),
        ("?channel=erp:finance", "finance:view"),
        ("?channel=erp:inventory", "inventory:view"),
        ("?channel=erp:printer", "printer:view"),
        ("?channel=erp:blog", "blog:view"),
        ("?channel=erp:portfolio", "portfolio:view"),
        ("?channel=erp:attendance", "attendance:view"),
    ] {
        app.get(format!("{REALTIME_EVENTS}{query}"))
            .token(&tokens.nop)
            .await
            .assert_forbidden()
            .assert_exact_json(json!({ "error": format!("Forbidden: {required} required.") }));
    }

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn events_streams_connected_replays_after_id_and_sets_sse_and_cors_headers(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;

    db::query!(
        "INSERT INTO erp_events (id, channel, event_type, payload, created_at) VALUES
         (10, 'erp:finance', 'account_created', '{{\"name\":\"Kas Lama\"}}'::jsonb, '2026-12-04T01:00:00Z'::timestamptz),
         (11, 'erp:finance', 'transaction_recorded', '{{\"amount\":\"50000\"}}'::jsonb, '2026-12-04T02:00:00Z'::timestamptz),
         (12, 'erp:finance', 'obligation_paid', '{{\"paid\":\"25000\"}}'::jsonb, '2026-12-04T03:00:00Z'::timestamptz),
         (13, 'erp:inventory', 'stock_movement_recorded', '{{\"qty\":4}}'::jsonb, '2026-12-04T04:00:00Z'::timestamptz)"
    )
    .insert()
    .await?;

    let seal_res = app
        .post(REALTIME_SEAL)
        .token(&tokens.owner)
        .json(json!({ "feed": "erp:finance" }))
        .await;
    seal_res.assert_ok();
    let ticket = seal_res.json()["ticket"].as_str().expect("sse ticket").to_owned();

    let hub = laravel::resolve::<RealtimeHub>().await?;
    let hub_driver = hub.clone();
    let driver = async move {
        hub_driver.wait_for_subscribers(1).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        hub_driver.close();
    };
    let streamed = tokio::time::timeout(
        Duration::from_secs(5),
        app.get(format!(
            "{REALTIME_EVENTS}?channel=erp:finance&after_id=10&ticket={ticket}"
        ))
        .header("origin", "https://my.ekalliptus.com"),
    );
    let (res, ()) = tokio::join!(streamed, driver);
    let res = res.expect("SSE replay response completes once hub closes");

    // Reusing a single-use ticket must be rejected.
    app.get(format!("{REALTIME_EVENTS}?channel=erp:finance&ticket={ticket}"))
        .await
        .assert_unauthorized();

    res.assert_ok();
    assert!(
        res.header("content-type")
            .is_some_and(|v| v.contains("text/event-stream")),
        "missing text/event-stream content-type"
    );
    res.assert_header("cache-control", "no-cache, no-transform");
    res.assert_header("x-accel-buffering", "no");
    res.assert_header("access-control-allow-origin", "https://my.ekalliptus.com");
    assert!(
        res.header("vary")
            .is_some_and(|v| v.to_ascii_lowercase().contains("origin")),
        "missing Vary: Origin header"
    );

    let frames = parse_sse_frames(&res.text());
    assert_eq!(
        frames.len(),
        3,
        "expected connected + 2 replayed frames, got: {frames:?}"
    );
    assert_eq!(frames[0].event.as_deref(), Some("connected"));
    assert_eq!(frames[0].data, json!({ "channel": "erp:finance", "after_id": "10" }));

    assert_eq!(frames[1].event, None, "replayed frame must use default message event");
    assert_eq!(frames[1].id.as_deref(), Some("11"));
    assert_eq!(
        frames[1].data,
        json!({
            "id": "11",
            "channel": "erp:finance",
            "event_type": "transaction_recorded",
            "payload": { "amount": "50000" },
            "created_at": "2026-12-04T02:00:00.000Z"
        })
    );

    assert_eq!(frames[2].event, None);
    assert_eq!(frames[2].id.as_deref(), Some("12"));
    assert_eq!(frames[2].data["event_type"], "obligation_paid");

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn events_without_after_id_uses_bearer_auth_starts_from_max_id_and_uses_default_cors_origin(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;

    db::query!(
        "INSERT INTO erp_events (id, channel, event_type, payload) VALUES
         (21, 'erp:finance', 'account_created', '{{}}'::jsonb),
         (22, 'erp:finance', 'account_created', '{{}}'::jsonb)"
    )
    .insert()
    .await?;

    let hub = laravel::resolve::<RealtimeHub>().await?;
    let hub_driver = hub.clone();
    let driver = async move {
        hub_driver.wait_for_subscribers(1).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        hub_driver.close();
    };
    let streamed = tokio::time::timeout(
        Duration::from_secs(5),
        app.get(format!("{REALTIME_EVENTS}?channel=erp:finance"))
            .token(&tokens.owner)
            .header("origin", "https://evil.example.test"),
    );
    let (res, ()) = tokio::join!(streamed, driver);
    let res = res.expect("SSE response completes");

    res.assert_ok();
    res.assert_header("access-control-allow-origin", "https://my.ekalliptus.com");

    let frames = parse_sse_frames(&res.text());
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].event.as_deref(), Some("connected"));
    assert_eq!(frames[0].data, json!({ "channel": "erp:finance", "after_id": "22" }));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn events_scopes_attendance_channel_for_staff_during_replay_and_live_delivery(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;

    db::query!(
        "INSERT INTO erp_events (id, channel, event_type, payload, created_at) VALUES
         (101, 'erp:attendance', 'clock_in', jsonb_build_object('employee_id', {EMP_STAFF}), '2026-12-04T05:00:00Z'::timestamptz),
         (102, 'erp:attendance', 'clock_in', jsonb_build_object('employee_id', {EMP_STAFF2}), '2026-12-04T05:01:00Z'::timestamptz)"
    )
    .insert()
    .await?;

    let hub = laravel::resolve::<RealtimeHub>().await?;
    let hub_driver = hub.clone();
    let driver = async move {
        hub_driver.wait_for_subscribers(1).await;
        tokio::time::sleep(Duration::from_millis(30)).await;

        // 1. Stale/duplicate id <= 101 must be ignored
        hub_driver.publish_local(RealtimeErpEvent {
            id: "101".into(),
            channel: "erp:attendance".into(),
            event_type: "clock_in".into(),
            payload: json!({ "employee_id": EMP_STAFF }),
            created_at: "2026-12-04T05:00:00.000Z".into(),
        });
        // 2. Other employee's live event must be filtered out for staff role
        hub_driver.publish_local(RealtimeErpEvent {
            id: "103".into(),
            channel: "erp:attendance".into(),
            event_type: "clock_out".into(),
            payload: json!({ "employee_id": EMP_STAFF2 }),
            created_at: "2026-12-04T05:02:00.000Z".into(),
        });
        // 3. Own live event must be delivered
        hub_driver.publish_local(RealtimeErpEvent {
            id: "104".into(),
            channel: "erp:attendance".into(),
            event_type: "clock_out".into(),
            payload: json!({ "employee_id": EMP_STAFF }),
            created_at: "2026-12-04T05:03:00.000Z".into(),
        });

        tokio::time::sleep(Duration::from_millis(40)).await;
        hub_driver.close();
    };

    let streamed = tokio::time::timeout(
        Duration::from_secs(5),
        app.get(format!("{REALTIME_EVENTS}?channel=erp:attendance&after_id=0"))
            .token(&tokens.staff),
    );
    let (staff_res, ()) = tokio::join!(streamed, driver);
    let staff_res = staff_res.expect("staff SSE ends cleanly");
    staff_res.assert_ok();

    let frames = parse_sse_frames(&staff_res.text());
    assert_eq!(
        frames.len(),
        3,
        "expected connected + 1 replay + 1 live, got {frames:?}"
    );
    assert_eq!(frames[1].id.as_deref(), Some("101"));
    assert_eq!(frames[1].data["payload"]["employee_id"], EMP_STAFF);
    assert_eq!(frames[2].id.as_deref(), Some("104"));
    assert_eq!(frames[2].data["payload"]["employee_id"], EMP_STAFF);

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn events_allows_hr_role_to_receive_all_employees_attendance_events(app: Application) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;
    db::query!(
        "INSERT INTO erp_events (id, channel, event_type, payload) VALUES
         (201, 'erp:attendance', 'clock_in', jsonb_build_object('employee_id', {EMP_STAFF})),
         (202, 'erp:attendance', 'clock_in', jsonb_build_object('employee_id', {EMP_STAFF2}))"
    )
    .insert()
    .await?;

    let hr_hub = laravel::resolve::<RealtimeHub>().await?;
    let hr_driver_hub = hr_hub.clone();
    let hr_driver = async move {
        hr_driver_hub.wait_for_subscribers(1).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        hr_driver_hub.close();
    };
    let hr_stream = tokio::time::timeout(
        Duration::from_secs(5),
        app.get(format!("{REALTIME_EVENTS}?channel=erp:attendance&after_id=0"))
            .token(&tokens.hr),
    );
    let (hr_res, ()) = tokio::join!(hr_stream, hr_driver);
    let hr_frames = parse_sse_frames(&hr_res.expect("hr SSE ends").text());
    assert_eq!(hr_frames.len(), 3, "HR should receive connected + both employees");
    assert_eq!(hr_frames[1].id.as_deref(), Some("201"));
    assert_eq!(hr_frames[2].id.as_deref(), Some("202"));

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn pg_notify_delivers_live_event_through_postgres_listener_to_sse_stream(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;

    let main_pool = db::default_connection_for::<laravel::db::sqlx::Postgres>()?
        .native_pool()
        .await?;
    let connect_options = (*main_pool.connect_options()).clone();

    let hub = laravel::resolve::<RealtimeHub>().await?;
    let hub_driver = hub.clone();
    let driver = async move {
        hub_driver.wait_for_subscribers(1).await;
        hub_driver.wait_until_listening().await;

        let notify_pool = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(connect_options)
            .await
            .expect("connect temp notify pool");

        let payload = serde_json::to_string(&RealtimeErpEvent {
            id: "999999".into(),
            channel: "erp:printer".into(),
            event_type: "job_created".into(),
            payload: json!({ "job_id": "pg-live" }),
            created_at: "2026-12-04T12:00:00.000Z".into(),
        })
        .expect("serialize RealtimeErpEvent");

        laravel::db::sqlx::query("SELECT pg_notify('erp_events', $1)")
            .bind(&payload)
            .execute(&notify_pool)
            .await
            .expect("pg_notify succeeds");

        notify_pool.close().await;
        tokio::time::sleep(Duration::from_millis(80)).await;
        hub_driver.close();
    };

    let streamed = tokio::time::timeout(
        Duration::from_secs(5),
        app.get(format!("{REALTIME_EVENTS}?channel=erp:printer"))
            .token(&tokens.owner),
    );
    let (res, ()) = tokio::join!(streamed, driver);
    let res = res.expect("pg_notify SSE stream completes once hub closes");
    res.assert_ok();

    let frames = parse_sse_frames(&res.text());
    assert_eq!(frames.len(), 2, "expected connected + pg_notify frame, got {frames:?}");
    assert_eq!(frames[0].event.as_deref(), Some("connected"));
    assert_eq!(frames[1].event, None);
    assert_eq!(frames[1].id.as_deref(), Some("999999"));
    assert_eq!(frames[1].data["channel"], "erp:printer");
    assert_eq!(frames[1].data["event_type"], "job_created");
    assert_eq!(frames[1].data["payload"]["job_id"], "pg-live");

    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn mutations_emit_erp_events_and_notify_inside_transaction_and_rollback_on_rejection(
    app: Application,
) -> laravel::Result<()> {
    let tokens = seed_realtime_users().await?;

    let created = app
        .post("/api/finance/accounts")
        .token(&tokens.owner)
        .json(json!({
            "name": "Kas Realtime Uji",
            "type": "cash",
            "initial_balance": 100000
        }))
        .await;
    created.assert_created();
    app.assert_database_count("erp_events", 1).await;

    let ev_type = db::query!("SELECT channel || ':' || event_type FROM erp_events ORDER BY id DESC LIMIT 1")
        .scalar::<String>()
        .await?;
    assert_eq!(ev_type.as_deref(), Some("erp:finance:account_created"));

    // Duplicate account name -> 409 Conflict, transaction rolls back erp_events insert
    app.post("/api/finance/accounts")
        .token(&tokens.owner)
        .json(json!({
            "name": "Kas Realtime Uji",
            "type": "cash",
            "initial_balance": 50000
        }))
        .await
        .assert_status(409);
    app.assert_database_count("erp_events", 1).await;

    Ok(())
}
