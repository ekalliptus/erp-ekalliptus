use laravel::http::client;
use laravel::time::ToSpan;
use serde_json::Value;

use crate::actions::web_fetch::encode_uri_component;
use crate::config::services::WebSite;

const POSTGREST_TIMEOUT_SECS: i64 = 10;
const NOTIFY_TIMEOUT_SECS: i64 = 5;
const ADMIN_USER_AGENT: &str = "EkalliptusApi/1.0";

/// Credentials for the public website's separate Supabase Cloud project.
#[derive(Debug, Clone)]
pub struct WebSupabaseCredentials {
    pub base_url: String,
    pub service_role_key: String,
    pub anon_key: Option<String>,
}

impl WebSupabaseCredentials {
    /// Reads credentials from `WebSite` config, returning `None` when the URL or service-role key is missing.
    pub fn from_config() -> Option<Self> {
        let config = laravel::config();
        let web = config.section::<WebSite>();
        let base_url = web
            .supabase_url
            .as_deref()
            .map(str::trim)
            .map(|s| s.trim_end_matches('/'))
            .filter(|s| !s.is_empty())?
            .to_owned();
        let service_role_key = web
            .supabase_service_role_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_owned();
        let anon_key = web
            .supabase_anon_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        Some(Self {
            base_url,
            service_role_key,
            anon_key,
        })
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.service_role_key)
    }
}

fn postgrest_get(creds: &WebSupabaseCredentials, path_and_query: &str) -> client::PendingRequest {
    let url = format!("{}/rest/v1/{path_and_query}", creds.base_url);
    client::get(&url)
        .timeout(POSTGREST_TIMEOUT_SECS.seconds())
        .header("apikey", &creds.service_role_key)
        .header("authorization", creds.bearer())
        .header("accept", "application/json")
        .header("user-agent", ADMIN_USER_AGENT)
}

fn postgrest_post(creds: &WebSupabaseCredentials, path_and_query: &str, prefer: &str) -> client::PendingRequest {
    let url = format!("{}/rest/v1/{path_and_query}", creds.base_url);
    client::post(&url)
        .timeout(POSTGREST_TIMEOUT_SECS.seconds())
        .header("apikey", &creds.service_role_key)
        .header("authorization", creds.bearer())
        .header("accept", "application/json")
        .header("prefer", prefer)
        .header("user-agent", ADMIN_USER_AGENT)
}

fn postgrest_patch(creds: &WebSupabaseCredentials, path_and_query: &str, prefer: &str) -> client::PendingRequest {
    let url = format!("{}/rest/v1/{path_and_query}", creds.base_url);
    client::patch(&url)
        .timeout(POSTGREST_TIMEOUT_SECS.seconds())
        .header("apikey", &creds.service_role_key)
        .header("authorization", creds.bearer())
        .header("accept", "application/json")
        .header("prefer", prefer)
        .header("user-agent", ADMIN_USER_AGENT)
}

fn first_row(value: Value) -> Option<Value> {
    match value {
        Value::Array(mut items) => {
            if items.is_empty() {
                None
            } else {
                Some(items.swap_remove(0))
            }
        }
        Value::Object(_) => Some(value),
        _ => None,
    }
}

fn extract_id(value: Value) -> Option<String> {
    let row = first_row(value)?;
    row.get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Inserts a new website order row and returns its created UUID when successful.
pub async fn insert_order(creds: &WebSupabaseCredentials, payload: &Value) -> laravel::Result<Option<String>> {
    let res = postgrest_post(creds, "orders?select=id", "return=representation")
        .json(payload)
        .await?;
    if !res.successful() {
        return Ok(None);
    }
    Ok(res.json::<Value>().ok().and_then(extract_id))
}

/// Creates a CRM lead without blocking order creation or consultation handoff on failure.
pub async fn insert_lead_best_effort(creds: &WebSupabaseCredentials, payload: &Value) {
    let _ = postgrest_post(creds, "leads", "return=minimal").json(payload).await;
}

/// Returns `true` when an open (`stage` not `won`/`lost`) lead already exists for this WhatsApp number.
pub async fn has_open_lead_by_whatsapp(creds: &WebSupabaseCredentials, whatsapp: &str) -> bool {
    let encoded = encode_uri_component(whatsapp);
    let query = format!("leads?select=id,stage&whatsapp=eq.{encoded}&stage=not.in.(%22won%22,%22lost%22)&limit=1");
    let Ok(res) = postgrest_get(creds, &query).await else {
        return false;
    };
    if !res.successful() {
        return false;
    }
    let Ok(Value::Array(rows)) = res.json::<Value>() else {
        return false;
    };
    !rows.is_empty()
}

/// Looks up an existing consultation row `(id, unread_count)` by visitor session UUID.
pub async fn find_consultation_by_session(
    creds: &WebSupabaseCredentials,
    session_id: &str,
) -> laravel::Result<Option<(String, i64)>> {
    let encoded = encode_uri_component(session_id);
    let query = format!("consultations?select=id,unread_count&session_id=eq.{encoded}&limit=1");
    let res = postgrest_get(creds, &query).await?;
    if !res.successful() {
        return Err(laravel::Error::msg(format!(
            "Web Supabase consultations lookup HTTP {}",
            res.status()
        )));
    }
    let Ok(payload) = res.json::<Value>() else {
        return Ok(None);
    };
    let Some(row) = first_row(payload) else {
        return Ok(None);
    };
    let Some(id) = row
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    let unread_count = row.get("unread_count").and_then(Value::as_i64).unwrap_or(0);
    Ok(Some((id, unread_count)))
}

/// Updates an existing consultation row by ID and returns its ID on success.
pub async fn update_consultation(
    creds: &WebSupabaseCredentials,
    consultation_id: &str,
    payload: &Value,
) -> laravel::Result<Option<String>> {
    let encoded = encode_uri_component(consultation_id);
    let query = format!("consultations?id=eq.{encoded}&select=id");
    let res = postgrest_patch(creds, &query, "return=representation")
        .json(payload)
        .await?;
    if !res.successful() {
        return Ok(None);
    }
    Ok(res.json::<Value>().ok().and_then(extract_id))
}

/// Inserts or upserts a consultation row on `session_id` conflict and returns its ID.
pub async fn upsert_consultation(creds: &WebSupabaseCredentials, payload: &Value) -> laravel::Result<Option<String>> {
    let res = postgrest_post(
        creds,
        "consultations?on_conflict=session_id&select=id",
        "resolution=merge-duplicates,return=representation",
    )
    .json(payload)
    .await?;
    if !res.successful() {
        return Ok(None);
    }
    Ok(res.json::<Value>().ok().and_then(extract_id))
}

/// Inserts a new consultation row (non-upsert path for `/consult/send`) and returns its ID.
pub async fn insert_consultation(creds: &WebSupabaseCredentials, payload: &Value) -> laravel::Result<Option<String>> {
    let res = postgrest_post(creds, "consultations?select=id", "return=representation")
        .json(payload)
        .await?;
    if !res.successful() {
        return Ok(None);
    }
    Ok(res.json::<Value>().ok().and_then(extract_id))
}

/// Inserts one or more consultation message rows.
pub async fn insert_consultation_messages(creds: &WebSupabaseCredentials, rows: &[Value]) -> laravel::Result<bool> {
    if rows.is_empty() {
        return Ok(true);
    }
    let res = postgrest_post(creds, "consultation_messages", "return=minimal")
        .json(rows)
        .await?;
    Ok(res.successful())
}

/// Fetches up to 50 admin replies starting at `offset` in ascending creation order.
pub async fn fetch_admin_replies(
    creds: &WebSupabaseCredentials,
    session_id: &str,
    offset: usize,
) -> laravel::Result<Option<Vec<Value>>> {
    let encoded = encode_uri_component(session_id);
    let end = offset.saturating_add(49);
    let query = format!(
        "consultation_messages?select=id,content,created_at&session_id=eq.{encoded}&sender_type=eq.admin&order=created_at.asc,id.asc"
    );
    let res = postgrest_get(creds, &query)
        .header("range-unit", "items")
        .header("range", format!("{offset}-{end}"))
        .await?;
    if !res.successful() {
        return Ok(None);
    }
    Ok(res.json::<Vec<Value>>().ok())
}

/// Writes an audit log entry without failing the caller if logging errors out.
pub async fn insert_audit_log_best_effort(creds: &WebSupabaseCredentials, payload: &Value) {
    let _ = postgrest_post(creds, "audit_logs", "return=minimal")
        .json(payload)
        .await;
}

/// Fires an optional edge function notification strictly to HTTPS `.supabase.co` origins.
pub async fn notify_admin_best_effort(creds: &WebSupabaseCredentials, payload: &Value) {
    let Some(anon_key) = creds.anon_key.as_deref() else {
        return;
    };
    let Some(host) = creds
        .base_url
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', ':']).next())
    else {
        return;
    };
    if !host.ends_with(".supabase.co") {
        return;
    }

    let endpoint = format!("https://{host}/functions/v1/notify-admin");
    let _ = client::post(&endpoint)
        .timeout(NOTIFY_TIMEOUT_SECS.seconds())
        .header("authorization", format!("Bearer {anon_key}"))
        .header("user-agent", ADMIN_USER_AGENT)
        .json(payload)
        .await;
}
