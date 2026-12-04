mod support;

use laravel::db;
use laravel::testing::prelude::*;
use serde_json::json;

const OFFICES: &str = "/api/attendance/offices";

const ROLE_OWNER: &str = "00000000-0000-4000-8000-00000000a701";
const ROLE_HR: &str = "00000000-0000-4000-8000-00000000a702";
const ROLE_STAFF: &str = "00000000-0000-4000-8000-00000000a703";
const ROLE_NONE: &str = "00000000-0000-4000-8000-00000000a704";

const OWNER: &str = "00000000-0000-4000-8000-00000000a711";
const HR: &str = "00000000-0000-4000-8000-00000000a712";
const STAFF: &str = "00000000-0000-4000-8000-00000000a713";

const OFFICE_A: &str = "00000000-0000-4000-8000-00000000a721";
const OFFICE_B: &str = "00000000-0000-4000-8000-00000000a722";
const MISSING: &str = "00000000-0000-4000-8000-00000000a7ff";

struct Tokens {
    owner: String,
    hr: String,
    staff: String,
    none: String,
}

async fn ensure_role(id: &str, code: &str, name: &str) -> laravel::Result<()> {
    db::query!("INSERT INTO roles (id, code, name) VALUES ({id}::uuid, {code}, {name})")
        .insert()
        .await?;
    Ok(())
}

async fn grant(role_id: &str, action: &str) -> laravel::Result<()> {
    db::query!("INSERT INTO permissions (module, action) VALUES ('attendance', {action}) ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO role_permissions (role_id, permission_id)
         SELECT {role_id}::uuid, id FROM permissions WHERE module = 'attendance' AND action = {action}"
    )
    .insert()
    .await?;
    Ok(())
}

async fn seed() -> laravel::Result<Tokens> {
    ensure_role(ROLE_OWNER, "owner", "Owner").await?;
    ensure_role(ROLE_HR, "hr", "HR").await?;
    ensure_role(ROLE_STAFF, "staff", "Staff").await?;
    ensure_role(ROLE_NONE, "guest", "Guest").await?;

    for action in ["view", "create", "update"] {
        grant(ROLE_OWNER, action).await?;
        grant(ROLE_HR, action).await?;
        grant(ROLE_STAFF, action).await?;
    }

    db::query!(
        "INSERT INTO employees (id, role_id, auth_user_id, employee_code, full_name, email) VALUES
         ({OWNER}::uuid, {ROLE_OWNER}::uuid, 'off-owner', 'EK-O01', 'Owner Kantor', 'owner@example.test'),
         ({HR}::uuid, {ROLE_HR}::uuid, 'off-hr', 'EK-O02', 'Hr Kantor', 'hr@example.test'),
         ({STAFF}::uuid, {ROLE_STAFF}::uuid, 'off-staff', 'EK-O03', 'Staf Kantor', 'staff@example.test'),
         ('00000000-0000-4000-8000-00000000a714'::uuid, {ROLE_NONE}::uuid, 'off-none', 'EK-O04', 'Tanpa Izin', 'none@example.test')"
    )
    .insert()
    .await?;

    Ok(Tokens {
        owner: support::session_token("off-owner").await,
        hr: support::session_token("off-hr").await,
        staff: support::session_token("off-staff").await,
        none: support::session_token("off-none").await,
    })
}

#[laravel::test(app = support::with_sessions)]
async fn offices_list_requires_view_permission_and_orders_by_name(app: Application) -> laravel::Result<()> {
    let tokens = seed().await?;

    app.get(OFFICES).await.assert_unauthorized();
    app.get(OFFICES).token(&tokens.none).await.assert_forbidden();

    db::query!(
        "INSERT INTO office_locations (id, name, latitude, longitude, radius_meters, work_start_time, work_end_time) VALUES
         ({OFFICE_B}::uuid, 'Kantor Cabang', -6.3, 106.9, 120, '08:00', '16:00'),
         ({OFFICE_A}::uuid, 'Kantor Pusat', -6.2, 106.8, 150, '09:00', '17:00')"
    )
    .insert()
    .await?;

    let res = app.get(OFFICES).token(&tokens.staff).await;
    res.assert_ok();
    assert_eq!(
        res.json(),
        json!({
            "offices": [
                {
                    "id": OFFICE_B,
                    "name": "Kantor Cabang",
                    "latitude": -6.3,
                    "longitude": 106.9,
                    "radius_meters": 120,
                    "work_start_time": "08:00",
                    "work_end_time": "16:00"
                },
                {
                    "id": OFFICE_A,
                    "name": "Kantor Pusat",
                    "latitude": -6.2,
                    "longitude": 106.8,
                    "radius_meters": 150,
                    "work_start_time": "09:00",
                    "work_end_time": "17:00"
                }
            ]
        })
    );
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn offices_store_is_limited_to_owner_and_hr_and_audits(app: Application) -> laravel::Result<()> {
    let tokens = seed().await?;

    app.post(OFFICES)
        .token(&tokens.staff)
        .json(json!({ "name": "Kantor Staf", "latitude": 0.0, "longitude": 0.0 }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: only owner or hr can configure office locations."
        }));

    for (body, field) in [
        (json!({ "name": "A", "latitude": 0.0, "longitude": 0.0 }), "name"),
        (
            json!({ "name": "Kantor", "latitude": 91.0, "longitude": 0.0 }),
            "latitude",
        ),
        (
            json!({ "name": "Kantor", "latitude": 0.0, "longitude": -181.0 }),
            "longitude",
        ),
        (
            json!({ "name": "Kantor", "latitude": 0.0, "longitude": 0.0, "radius_meters": 19 }),
            "radius_meters",
        ),
        (
            json!({ "name": "Kantor", "latitude": 0.0, "longitude": 0.0, "radius_meters": 20.5 }),
            "radius_meters",
        ),
        (
            json!({ "name": "Kantor", "latitude": 0.0, "longitude": 0.0, "work_start_time": "9:00" }),
            "work_start_time",
        ),
        (json!({ "latitude": 0.0, "longitude": 0.0 }), "name"),
        (
            json!({ "name": "Kantor", "latitude": "utara", "longitude": 0.0 }),
            "latitude",
        ),
    ] {
        let res = app.post(OFFICES).token(&tokens.hr).json(body).await;
        res.assert_bad_request();
        assert!(
            res.json()["error"]["fieldErrors"][field][0].is_string(),
            "expected a fieldErrors entry for {field}"
        );
    }

    app.assert_database_count("office_locations", 0).await;

    let created = app
        .post(OFFICES)
        .token(&tokens.hr)
        .json(json!({ "name": "  Kantor Baru  ", "latitude": -6.25, "longitude": 106.75 }))
        .await;
    created.assert_created();
    let created_json = created.json();
    let office_id = created_json["office"]["id"].as_str().expect("office id").to_owned();
    assert_eq!(
        created_json,
        json!({
            "office": {
                "id": office_id,
                "name": "Kantor Baru",
                "latitude": -6.25,
                "longitude": 106.75,
                "radius_meters": 150,
                "work_start_time": "09:00",
                "work_end_time": "17:00"
            }
        })
    );

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": HR,
            "platform": "web",
            "module": "attendance",
            "action": "create_office_location",
            "entity_id": office_id,
            "after_data": {
                "id": office_id,
                "name": "Kantor Baru",
                "latitude": -6.25,
                "longitude": 106.75,
                "radius_meters": 150,
                "work_start_time": "09:00",
                "work_end_time": "17:00"
            }
        }),
    )
    .await;
    // Node emits no realtime event for office creation, only for updates.
    app.assert_database_count("erp_events", 0).await;
    Ok(())
}

#[laravel::test(app = support::with_sessions)]
async fn offices_update_is_owner_only_partial_and_emits_an_event(app: Application) -> laravel::Result<()> {
    let tokens = seed().await?;

    db::query!(
        "INSERT INTO office_locations (id, name, latitude, longitude, radius_meters, work_start_time, work_end_time)
         VALUES ({OFFICE_A}::uuid, 'Kantor Pusat', -6.2, 106.8, 150, '09:00', '17:00')"
    )
    .insert()
    .await?;

    app.patch(format!("{OFFICES}/{OFFICE_A}"))
        .token(&tokens.hr)
        .json(json!({ "name": "Kantor HR" }))
        .await
        .assert_forbidden()
        .assert_exact_json(json!({
            "error": "Forbidden: hanya role Owner yang dapat mengubah lokasi kantor."
        }));

    app.patch(format!("{OFFICES}/bukan-uuid"))
        .token(&tokens.owner)
        .json(json!({ "name": "Kantor Baru" }))
        .await
        .assert_bad_request();

    app.patch(format!("{OFFICES}/{MISSING}"))
        .token(&tokens.owner)
        .json(json!({ "name": "Kantor Baru" }))
        .await
        .assert_not_found()
        .assert_exact_json(json!({ "error": "Office location not found." }));

    app.patch(format!("{OFFICES}/{OFFICE_A}"))
        .token(&tokens.owner)
        .json(json!({}))
        .await
        .assert_bad_request()
        .assert_exact_json(json!({ "error": "Tidak ada perubahan data kantor." }));

    app.patch(format!("{OFFICES}/{OFFICE_A}"))
        .token(&tokens.owner)
        .json(json!({ "radius_meters": 5001 }))
        .await
        .assert_bad_request();

    app.assert_database_count("audit_logs", 0).await;

    let updated = app
        .patch(format!("{OFFICES}/{OFFICE_A}"))
        .token(&tokens.owner)
        .header("x-platform", "flutter")
        .json(json!({ "name": "Kantor Pusat Baru", "radius_meters": 200 }))
        .await;
    updated.assert_ok().assert_exact_json(json!({
        "office": {
            "id": OFFICE_A,
            "name": "Kantor Pusat Baru",
            "latitude": -6.2,
            "longitude": 106.8,
            "radius_meters": 200,
            "work_start_time": "09:00",
            "work_end_time": "17:00"
        }
    }));

    app.assert_database_has(
        "audit_logs",
        json!({
            "actor_id": OWNER,
            "platform": "flutter",
            "module": "attendance",
            "action": "update_office_location",
            "entity_id": OFFICE_A,
            "before_data": {
                "id": OFFICE_A,
                "name": "Kantor Pusat",
                "latitude": -6.2,
                "longitude": 106.8,
                "radius_meters": 150,
                "work_start_time": "09:00",
                "work_end_time": "17:00"
            },
            "after_data": {
                "id": OFFICE_A,
                "name": "Kantor Pusat Baru",
                "latitude": -6.2,
                "longitude": 106.8,
                "radius_meters": 200,
                "work_start_time": "09:00",
                "work_end_time": "17:00"
            }
        }),
    )
    .await;
    app.assert_database_has(
        "erp_events",
        json!({
            "channel": "erp:attendance",
            "event_type": "office_updated",
            "payload": {
                "office_id": OFFICE_A,
                "name": "Kantor Pusat Baru",
                "latitude": -6.2,
                "longitude": 106.8,
                "radius_meters": 200
            }
        }),
    )
    .await;
    Ok(())
}
