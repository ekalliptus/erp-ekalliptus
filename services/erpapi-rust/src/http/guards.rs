use std::collections::BTreeSet;

use base64::Engine;
use laravel::auth::{Authenticatable, RequestGuard};
use laravel::container::singleton;
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::http::Request;
use laravel::str::Uuid;
use ring::hmac;
use serde::{Deserialize, Serialize};

use crate::config::services::Supabase;
use crate::models::{Employee, Role};

/// The modules an owner can do everything in, whether or not `role_permissions` has rows for it.
const OWNER_MODULES: [&str; 4] = ["portfolio", "blog", "ai", "printer"];
const ACTIONS: [&str; 6] = ["view", "create", "update", "delete", "approve", "export"];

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

/// Authenticates SSE stream requests by Bearer header OR `?token=` query parameter (matching Hono `sseAuth`).
#[singleton]
pub struct SupabaseSseSessions;

impl RequestGuard for SupabaseSseSessions {
    type User = AuthenticatedEmployee;

    async fn user(&self, request: &Request) -> laravel::Result<Option<AuthenticatedEmployee>> {
        let owned;
        let token = match request.bearer_token() {
            Some(bearer) => bearer,
            None => {
                let Some(qt) = query_token(request) else {
                    return Ok(None);
                };
                owned = qt;
                &owned
            }
        };
        authenticate_token(token, request).await
    }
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

    let Some(employee) = employee_linked_to(&session.auth_user_id).await? else {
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

fn query_token(request: &Request) -> Option<String> {
    extract_query_token(request.uri().query()?)
}

fn extract_query_token(query: &str) -> Option<String> {
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key == "token" {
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
    use super::extract_query_token;

    #[test]
    fn extracts_and_decodes_sse_query_token() {
        assert_eq!(
            extract_query_token("channel=erp%3Afinance&token=aaa.bbb.ccc"),
            Some("aaa.bbb.ccc".to_owned())
        );
        assert_eq!(
            extract_query_token("flag&token=%20abc%2Edef%20&after_id=5"),
            Some("abc.def".to_owned())
        );
        assert_eq!(extract_query_token("token=&channel=erp:finance"), None);
        assert_eq!(extract_query_token("channel=erp:finance"), None);
    }
}
