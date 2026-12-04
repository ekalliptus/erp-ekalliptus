use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use base64::Engine;
use laravel::db::{self, AnyTransaction};
use laravel::http::client;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::ToSpan;
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde_json::{Value, json};

use crate::config::services::Integrations;

const FCM_SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
const DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
const SWEEP_WINDOW_MINUTES: i64 = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DispatchSummary {
    pub claimed: usize,
    pub sent: usize,
    pub failed: usize,
    pub dead_tokens_removed: usize,
}

impl DispatchSummary {
    pub fn to_json(&self) -> Value {
        json!({
            "claimed": self.claimed,
            "sent": self.sent,
            "failed": self.failed,
            "deadTokensRemoved": self.dead_tokens_removed,
        })
    }
}

pub struct AppReleaseNotice<'a> {
    pub id: Uuid,
    pub platform: &'a str,
    pub version: &'a str,
    pub build_number: i32,
    pub title: &'a str,
    pub is_mandatory: bool,
}

/// Inserts in-app `app_update` notifications for every active linked employee within an open transaction.
pub async fn notify_app_release_in_tx(
    tx: &mut AnyTransaction<'_>,
    release: &AppReleaseNotice<'_>,
    actor_employee_id: Option<Uuid>,
) -> laravel::Result<usize> {
    let rows = db::query!(
        tx,
        "SELECT auth_user_id
         FROM employees
         WHERE is_active = true AND auth_user_id IS NOT NULL"
    )
    .select_as::<String>()
    .await?;

    let recipients: BTreeSet<String> = rows.into_iter().filter(|id| !id.is_empty()).collect();
    if recipients.is_empty() {
        return Ok(0);
    }

    let is_android = release.platform == "android";
    let target_platform = if is_android { "flutter" } else { "web" };
    let title = if is_android {
        format!("Update MyEkalliptus v{} Tersedia", release.version)
    } else {
        format!("Pembaruan Web MyEkalliptus v{}", release.version)
    };
    let body = if is_android {
        format!(
            "{}. Ketuk untuk melihat changelog dan mengunduh pembaruan.",
            release.title
        )
    } else {
        format!("{}. Muat ulang halaman untuk memakai versi terbaru.", release.title)
    };
    let entity_id = release.id.to_string();
    let payload = json!({
        "target_platform": target_platform,
        "release_platform": release.platform,
        "version": release.version,
        "build_number": release.build_number,
        "is_mandatory": release.is_mandatory,
    });

    let count = recipients.len();
    for recipient_auth_user_id in recipients {
        db::query!(
            tx,
            "INSERT INTO notifications (
                recipient_auth_user_id, actor_employee_id, module, event_type,
                title, body, entity_id, payload
             ) VALUES (
                {recipient_auth_user_id}, {actor_employee_id}, 'app_update', 'app_release_published',
                {title}, {body}, {entity_id}, {payload}
             )"
        )
        .insert()
        .await?;
    }

    Ok(count)
}

pub struct FcmPayload {
    pub title: String,
    pub body: String,
    pub data: BTreeMap<String, String>,
    pub link: Option<String>,
}

#[derive(Default)]
pub struct FcmSendResult {
    pub sent: usize,
    pub failed: usize,
    pub dead_tokens: Vec<String>,
}

#[derive(Clone)]
struct ServiceAccount {
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
}

#[derive(Clone)]
struct CachedToken {
    cache_key: (String, String, String),
    token: String,
    expires_at_secs: i64,
}

static ACCESS_TOKEN_CACHE: OnceLock<Mutex<Option<CachedToken>>> = OnceLock::new();

pub fn is_fcm_configured() -> bool {
    resolve_service_account().is_some()
}

/// Sends FCM HTTP v1 push notifications for a batch of device tokens, reporting invalid tokens for removal.
pub async fn send_fcm_to_tokens(tokens: &[String], payload: &FcmPayload) -> laravel::Result<FcmSendResult> {
    let mut result = FcmSendResult::default();
    let usable: Vec<&str> = tokens.iter().map(String::as_str).filter(|t| !t.is_empty()).collect();
    if usable.is_empty() {
        return Ok(result);
    }
    let Some(account) = resolve_service_account() else {
        return Ok(result);
    };

    let access_token = get_access_token(&account).await?;
    let endpoint = format!(
        "https://fcm.googleapis.com/v1/projects/{}/messages:send",
        account.project_id
    );

    for token in usable {
        let webpush = match payload.link.as_deref() {
            Some(link) => json!({
                "headers": { "Urgency": "high" },
                "fcm_options": { "link": link },
            }),
            None => json!({
                "headers": { "Urgency": "high" },
            }),
        };

        let response = client::post(&endpoint)
            .timeout(8.seconds())
            .header("authorization", format!("Bearer {access_token}"))
            .json(json!({
                "message": {
                    "token": token,
                    "notification": { "title": payload.title, "body": payload.body },
                    "data": payload.data,
                    "android": {
                        "priority": "HIGH",
                        "notification": { "sound": "default" },
                    },
                    "webpush": webpush,
                }
            }))
            .await;

        match response {
            Ok(resp) if resp.successful() => {
                result.sent += 1;
            }
            Ok(resp) => {
                let status = resp.status().as_u16();
                let text = resp.text();
                if is_dead_token_response(status, &text) {
                    result.dead_tokens.push(token.to_owned());
                } else {
                    result.failed += 1;
                    let snippet: String = text.chars().take(160).collect();
                    tracing::warn!(status, body = %snippet, "[fcm] kirim gagal");
                }
            }
            Err(error) => {
                result.failed += 1;
                tracing::warn!(%error, "[fcm] kirim gagal");
            }
        }
    }

    Ok(result)
}

/// Claims recent unpushed notifications, groups identical pushes per target platform, sends via FCM, and prunes dead tokens.
pub async fn dispatch_pending() -> DispatchSummary {
    let mut summary = DispatchSummary::default();
    if !is_fcm_configured() {
        return summary;
    }

    if let Err(error) = dispatch_pending_inner(&mut summary).await {
        tracing::warn!(%error, "[notify] dispatch gagal");
    }
    summary
}

async fn dispatch_pending_inner(summary: &mut DispatchSummary) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let since = laravel::now().minus(SWEEP_WINDOW_MINUTES.minutes()).timestamp();

    let claimed = db::query!(
        "UPDATE notifications
         SET pushed_at = {now}
         WHERE pushed_at IS NULL
           AND created_at >= {since}
         RETURNING id, recipient_auth_user_id, module, event_type, title, body, entity_id, payload"
    )
    .update_returning_all_as::<ClaimedNotificationRow>()
    .await?;

    summary.claimed = claimed.len();
    if claimed.is_empty() {
        return Ok(());
    }

    let mut groups: BTreeMap<(String, String, String, Option<String>), NotificationGroup> = BTreeMap::new();
    for row in claimed {
        let payload_obj = row.payload.as_ref().and_then(Value::as_object);
        let target_platform = payload_obj
            .and_then(|obj| obj.get("target_platform"))
            .and_then(Value::as_str)
            .filter(|p| matches!(*p, "flutter" | "web"))
            .map(str::to_owned);

        let key = (
            row.module.clone(),
            row.title.clone(),
            row.body.clone(),
            target_platform.clone(),
        );
        if let Some(group) = groups.get_mut(&key) {
            group.recipients.insert(row.recipient_auth_user_id);
            group.ids.push(row.id);
            continue;
        }

        let mut extra_data = BTreeMap::new();
        for field in ["version", "build_number", "release_platform"] {
            if let Some(text) = payload_obj
                .and_then(|obj| obj.get(field))
                .and_then(json_scalar_to_string)
            {
                extra_data.insert(field.to_owned(), text);
            }
        }

        let mut recipients = BTreeSet::new();
        recipients.insert(row.recipient_auth_user_id);
        groups.insert(
            key,
            NotificationGroup {
                recipients,
                ids: vec![row.id],
                title: row.title,
                body: row.body,
                module: row.module,
                event_type: row.event_type,
                entity_id: row.entity_id,
                target_platform,
                extra_data,
            },
        );
    }

    for group in groups.into_values() {
        let recipients_json = json!(group.recipients.iter().collect::<Vec<_>>());
        let platform_ref = group.target_platform.as_deref();
        let tokens: Vec<String> = db::query!(
            "SELECT DISTINCT token
             FROM device_tokens
             WHERE auth_user_id IN (SELECT jsonb_array_elements_text({recipients_json}))
               AND ({platform_ref}::text IS NULL OR platform = {platform_ref}::text)"
        )
        .select_as::<String>()
        .await?;

        if tokens.is_empty() {
            continue;
        }

        let notification_ids = group
            .ids
            .iter()
            .take(10)
            .map(Uuid::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let mut data = BTreeMap::new();
        data.insert("module".to_owned(), group.module);
        data.insert("event_type".to_owned(), group.event_type);
        data.insert("entity_id".to_owned(), group.entity_id.unwrap_or_default());
        data.insert("notification_ids".to_owned(), notification_ids);
        for (k, v) in group.extra_data {
            data.insert(k, v);
        }

        let send_result = send_fcm_to_tokens(
            &tokens,
            &FcmPayload {
                title: group.title,
                body: group.body,
                data,
                link: Some("https://my.ekalliptus.com".to_owned()),
            },
        )
        .await?;

        summary.sent += send_result.sent;
        summary.failed += send_result.failed;
        if !send_result.dead_tokens.is_empty() {
            let dead_json = json!(send_result.dead_tokens);
            let removed = db::query!(
                "DELETE FROM device_tokens
                 WHERE token IN (SELECT jsonb_array_elements_text({dead_json}))"
            )
            .delete()
            .await?;
            summary.dead_tokens_removed += removed as usize;
        }
    }

    Ok(())
}

fn resolve_service_account() -> Option<ServiceAccount> {
    let config = laravel::config();
    let integrations = config.section::<Integrations>();

    let inline = integrations
        .fcm_json
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let raw = inline.or_else(|| {
        integrations
            .fcm_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|path| std::fs::read_to_string(path).ok())
            .filter(|s| !s.trim().is_empty())
    })?;

    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        tracing::warn!("[fcm] FCM_SERVICE_ACCOUNT_JSON bukan JSON valid");
        return None;
    };
    let project_id = parsed["project_id"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let client_email = parsed["client_email"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let private_key = parsed["private_key"].as_str().map(str::trim).filter(|s| !s.is_empty());

    match (project_id, client_email, private_key) {
        (Some(project_id), Some(client_email), Some(private_key)) => Some(ServiceAccount {
            project_id: project_id.to_owned(),
            client_email: client_email.to_owned(),
            private_key: private_key.replace("\\n", "\n"),
            token_uri: parsed["token_uri"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_TOKEN_URI)
                .to_owned(),
        }),
        _ => {
            tracing::warn!(
                "[fcm] FCM_SERVICE_ACCOUNT_JSON tidak lengkap (butuh project_id, client_email, private_key)."
            );
            None
        }
    }
}

async fn get_access_token(account: &ServiceAccount) -> laravel::Result<String> {
    let now_secs = laravel::now().timestamp().as_second();
    let cache_key = (
        account.project_id.clone(),
        account.client_email.clone(),
        account.token_uri.clone(),
    );

    let cache = ACCESS_TOKEN_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.as_ref()
        && cached.cache_key == cache_key
        && cached.expires_at_secs - now_secs > 60
    {
        return Ok(cached.token.clone());
    }

    let assertion = sign_service_account_jwt(account, now_secs)?;
    let response = client::post(&account.token_uri)
        .timeout(8.seconds())
        .form([
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", assertion.as_str()),
        ])
        .await?;

    if !response.successful() {
        let status = response.status().as_u16();
        let snippet: String = response.text().chars().take(200).collect();
        return Err(laravel::Error::msg(format!(
            "Google token exchange gagal (HTTP {status}): {snippet}"
        )));
    }

    let body: Value = response.json()?;
    let Some(token) = body["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
    else {
        return Err(laravel::Error::msg(
            "Token exchange Google tidak mengembalikan access_token.",
        ));
    };
    let expires_in = body["expires_in"].as_i64().unwrap_or(3600);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CachedToken {
            cache_key,
            token: token.clone(),
            expires_at_secs: now_secs + expires_in,
        });
    }

    Ok(token)
}

fn sign_service_account_jwt(account: &ServiceAccount, iat: i64) -> laravel::Result<String> {
    let der = decode_pkcs8_pem(&account.private_key)?;
    let key_pair =
        RsaKeyPair::from_pkcs8(&der).map_err(|_| laravel::Error::msg("Private key PKCS#8 FCM tidak valid."))?;

    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = b64.encode(serde_json::to_vec(&json!({ "alg": "RS256", "typ": "JWT" }))?);
    let claims = b64.encode(serde_json::to_vec(&json!({
        "iss": account.client_email,
        "scope": FCM_SCOPE,
        "aud": account.token_uri,
        "iat": iat,
        "exp": iat + 3600,
    }))?);
    let signing_input = format!("{header}.{claims}");

    let mut sig = vec![0u8; key_pair.public().modulus_len()];
    key_pair
        .sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            signing_input.as_bytes(),
            &mut sig,
        )
        .map_err(|_| laravel::Error::msg("Gagal menandatangani JWT OAuth FCM."))?;

    Ok(format!("{signing_input}.{}", b64.encode(&sig)))
}

fn decode_pkcs8_pem(pem: &str) -> laravel::Result<Vec<u8>> {
    let base64_body: String = pem
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(&base64_body)
        .map_err(|_| laravel::Error::msg("Format PEM private_key FCM tidak valid."))
}

fn is_dead_token_response(status: u16, body: &str) -> bool {
    status == 404
        || status == 410
        || (status == 400 && (body.contains("UNREGISTERED") || body.contains("not a valid FCM registration token")))
}

fn json_scalar_to_string(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

#[derive(db::FromRow)]
struct ClaimedNotificationRow {
    id: Uuid,
    recipient_auth_user_id: String,
    module: String,
    event_type: String,
    title: String,
    body: String,
    entity_id: Option<String>,
    #[db(json)]
    payload: Option<Value>,
}

struct NotificationGroup {
    recipients: BTreeSet<String>,
    ids: Vec<Uuid>,
    title: String,
    body: String,
    module: String,
    event_type: String,
    entity_id: Option<String>,
    target_platform: Option<String>,
    extra_data: BTreeMap<String, String>,
}
