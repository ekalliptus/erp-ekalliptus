use laravel::prelude::*;
use serde_json::{Value, json};

use crate::config::services::Integrations;

/// `GET /api/health`: whether the service runs and which integrations are configured, without saying how.
pub async fn show(config: laravel::config::Section<Integrations>) -> Json<Value> {
    let present = |value: &Option<String>| value.as_deref().is_some_and(|s| !s.is_empty());

    Json(json!({
        "status": "ok",
        "service": "ekalliptus-erpapi",
        "runtime": "rust-vps",
        "auth_configured": present(&config.jwt),
        "storage_configured": present(&config.storage),
        "notifications_configured": present(&config.fcm_json) || present(&config.fcm_path),
        "realtime_mode": "sse-pg-notify",
        "timestamp": format!("{:.3}", laravel::now().timestamp()),
    }))
}
