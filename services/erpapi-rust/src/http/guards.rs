use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use base64::Engine;
use laravel::auth::{Authenticatable, RequestGuard};
use laravel::container::singleton;
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::http::Request;
use laravel::str::Uuid;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::config::services::Supabase;
use crate::models::{Employee, Role};

/// The modules an owner can do everything in, whether or not `role_permissions` has rows for it.
const OWNER_MODULES: [&str; 4] = ["portfolio", "blog", "ai", "printer"];
const ACTIONS: [&str; 6] = ["view", "create", "update", "delete", "approve", "export"];
/// Actions that only exist for one module, and so are not covered by the loop over `ACTIONS`.
const MODULE_ACTIONS: [(&str, &str); 1] = [("printer", "maintain")];

/// An employee signed in through Supabase Auth, with what the ERP lets their role do.
#[derive(Clone, Debug)]
pub struct AuthenticatedEmployee {
    pub employee: Employee,
    pub role: Role,
    /// Every `module:action` the role allows, in order.
    pub permissions: BTreeSet<String>,
    pub platform: Platform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Web,
    Flutter,
    System,
}

impl Authenticatable for AuthenticatedEmployee {
    type Id = String;

    fn auth_id(&self) -> String {
        self.employee.id.to_string()
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// Authenticates requests by their Supabase Auth session token, which must belong to a linked, active employee.
#[singleton]
pub struct SupabaseSessions;

impl RequestGuard for SupabaseSessions {
    type User = AuthenticatedEmployee;

    async fn user(&self, request: &Request) -> laravel::Result<Option<AuthenticatedEmployee>> {
        let Some(token) = request.bearer_token() else {
            return Ok(None);
        };
        authenticate_token(token, request).await
    }
}

const SSE_TICKET_TTL_SECONDS: i64 = 60;
const SSE_MAX_TICKETS: usize = 10_000;

struct SseTicketEntry {
    auth_user_id: String,
    channel: String,
    expires_at: i64,
}

/// Short-lived single-use opaque ticket store for EventSource SSE authentication.
#[singleton]
pub struct SseTicketStore {
    entries: Mutex<HashMap<String, SseTicketEntry>>,
}

impl SseTicketStore {
    pub fn issue(&self, auth_user_id: &str, channel: &str) -> String {
        let mut raw = [0u8; 32];
        SystemRandom::new()
            .fill(&mut raw)
            .expect("system RNG provides 32 random bytes");
        let ticket: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let now = laravel::now().timestamp().as_second();

        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        guard.retain(|_, entry| entry.expires_at > now);
        if guard.len() >= SSE_MAX_TICKETS
            && let Some(oldest_key) = guard.iter().min_by_key(|(_, e)| e.expires_at).map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
        guard.insert(
            ticket.clone(),
            SseTicketEntry {
                auth_user_id: auth_user_id.to_owned(),
                channel: channel.to_owned(),
                expires_at: now + SSE_TICKET_TTL_SECONDS,
            },
        );
        ticket
    }

    pub fn consume(&self, ticket: &str, channel: &str) -> Option<String> {
        let trimmed = ticket.trim();
        if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let now = laravel::now().timestamp().as_second();
        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let entry = guard.remove(trimmed)?;
        if entry.expires_at <= now || entry.channel != channel {
            return None;
        }
        Some(entry.auth_user_id)
    }
}

/// Authenticates SSE stream requests by Bearer header OR single-use `?ticket=` bound to the requested channel.
#[singleton]
pub struct SupabaseSseSessions;

impl RequestGuard for SupabaseSseSessions {
    type User = AuthenticatedEmployee;

    async fn user(&self, request: &Request) -> laravel::Result<Option<AuthenticatedEmployee>> {
        if let Some(bearer) = request.bearer_token() {
            return authenticate_token(bearer, request).await;
        }
        let Some(ticket) = query_param(request, "ticket") else {
            return Ok(None);
        };
        let channel = query_param(request, "channel").unwrap_or_else(|| "erp:finance".to_owned());
        let store = laravel::resolve::<SseTicketStore>().await?;
        let Some(auth_user_id) = store.consume(&ticket, &channel) else {
            return Ok(None);
        };
        load_authenticated_employee(&auth_user_id, request).await
    }
}

async fn load_authenticated_employee(
    auth_user_id: &str,
    request: &Request,
) -> laravel::Result<Option<AuthenticatedEmployee>> {
    let Some(employee) = employee_linked_to(auth_user_id).await? else {
        return Err(laravel::abort_with(
            403,
            "Forbidden: belum ada karyawan yang terklaim untuk akun ini. Gunakan kode aktivasi.",
        ));
    };
    if !employee.is_active {
        return Err(laravel::abort_with(403, "Forbidden: employee account is deactivated."));
    }

    let Some(role) = role_of(employee.role_id).await? else {
        return Err(laravel::abort_with(403, "Forbidden: employee role is missing."));
    };

    Ok(Some(AuthenticatedEmployee {
        permissions: permissions_of(employee.role_id, &role.code).await?,
        platform: Platform::of_request(request),
        employee,
        role,
    }))
}

async fn authenticate_token(token: &str, request: &Request) -> laravel::Result<Option<AuthenticatedEmployee>> {
    let config = laravel::config();
    let supabase = config.section::<Supabase>();
    let (Some(secret), Some(issuer)) = (supabase.session_secret(), supabase.session_issuer()) else {
        return Err(laravel::abort_with(500, "Authentication service is not configured."));
    };

    let Some(session) = verify_supabase_token(token, &secret, &issuer) else {
        return Ok(None);
    };

    load_authenticated_employee(&session.auth_user_id, request).await
}

fn query_param(request: &Request, name: &str) -> Option<String> {
    extract_query_param(request.uri().query()?, name)
}

fn extract_query_param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key == name {
            let decoded = percent_decode(value);
            let trimmed = decoded.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Flutter => "flutter",
            Self::System => "system",
        }
    }

    fn of_request(request: &Request) -> Self {
        match request.header("x-platform") {
            Some("flutter") => Self::Flutter,
            Some("system") => Self::System,
            _ => Self::Web,
        }
    }
}

async fn employee_linked_to(auth_user_id: &str) -> laravel::Result<Option<Employee>> {
    db::query!("SELECT * FROM employees WHERE auth_user_id = {auth_user_id} LIMIT 1")
        .select_one_as()
        .await
}

async fn role_of(id: Uuid) -> laravel::Result<Option<Role>> {
    db::query!("SELECT * FROM roles WHERE id = {id} LIMIT 1")
        .select_one_as()
        .await
}

async fn permissions_of(role_id: Uuid, role_code: &str) -> laravel::Result<BTreeSet<String>> {
    let granted = db::query!(
        "SELECT p.module, p.action FROM role_permissions rp JOIN permissions p ON p.id = rp.permission_id WHERE rp.role_id = {role_id}"
    )
    .select_as::<Granted>()
    .await?;

    let mut permissions: BTreeSet<String> = granted
        .into_iter()
        .map(|granted| format!("{}:{}", granted.module, granted.action))
        .collect();
    if role_code == "owner" {
        permissions.extend(
            OWNER_MODULES
                .into_iter()
                .flat_map(|module| ACTIONS.iter().map(move |action| format!("{module}:{action}"))),
        );
        permissions.extend(
            MODULE_ACTIONS
                .into_iter()
                .map(|(module, action)| format!("{module}:{action}")),
        );
    }

    Ok(permissions)
}

#[derive(db::FromRow)]
struct Granted {
    module: String,
    action: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SupabaseSession {
    pub auth_user_id: String,
    pub email: Option<String>,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    email: Option<String>,
    iss: String,
    aud: Audience,
    exp: i64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn includes(&self, audience: &str) -> bool {
        match self {
            Self::One(one) => one == audience,
            Self::Many(many) => many.iter().any(|one| one == audience),
        }
    }
}

/// Verifies a Supabase Auth session token: an `HS256` JWT signed with `secret` for `issuer` and the `authenticated` audience.
pub fn verify_supabase_token(token: &str, secret: &str, issuer: &str) -> Option<SupabaseSession> {
    let (signing_input, signature) = token.rsplit_once('.')?;
    let (header, payload) = signing_input.split_once('.')?;
    let decode = |part: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part).ok();

    // The algorithm is fixed before any signature work, so a token can't choose a weaker one...
    if serde_json::from_slice::<Header>(&decode(header)?).ok()?.alg != "HS256" {
        return None;
    }

    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    hmac::verify(&key, signing_input.as_bytes(), &decode(signature)?).ok()?;

    let claims = serde_json::from_slice::<Claims>(&decode(payload)?).ok()?;
    let is_current = claims.exp > laravel::now().timestamp().as_second();
    let is_session_token = claims.iss == issuer && claims.aud.includes("authenticated") && !claims.sub.is_empty();
    if !is_current || !is_session_token {
        return None;
    }

    Some(SupabaseSession {
        auth_user_id: claims.sub,
        email: claims.email.map(|email| email.trim().to_lowercase()),
    })
}

#[cfg(test)]
mod tests {
    use super::extract_query_param;

    #[test]
    fn extracts_and_decodes_sse_query_params() {
        assert_eq!(
            extract_query_param("channel=erp%3Afinance&ticket=abc123", "ticket"),
            Some("abc123".to_owned())
        );
        assert_eq!(
            extract_query_param("flag&channel=%20erp%3Aprinter%20&after_id=5", "channel"),
            Some("erp:printer".to_owned())
        );
        assert_eq!(extract_query_param("ticket=&channel=erp:finance", "ticket"), None);
        assert_eq!(extract_query_param("channel=erp:finance", "ticket"), None);
    }
}
