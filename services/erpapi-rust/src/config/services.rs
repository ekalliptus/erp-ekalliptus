use laravel::config::Section;

#[derive(Clone, Section)]
pub struct Integrations {
    #[env("SUPABASE_JWT_SECRET")]
    pub jwt: Option<String>,
    #[env("SUPABASE_SERVICE_ROLE_KEY")]
    pub storage: Option<String>,
    #[env("FCM_SERVICE_ACCOUNT_JSON")]
    pub fcm_json: Option<String>,
    #[env("FCM_SERVICE_ACCOUNT_PATH")]
    pub fcm_path: Option<String>,
}

#[derive(Clone, Section)]
pub struct Supabase {
    #[env("SUPABASE_JWT_SECRET")]
    pub jwt_secret: Option<String>,
    #[env("SUPABASE_JWT_ISSUER")]
    pub jwt_issuer: Option<String>,
    #[env("SUPABASE_PUBLIC_URL")]
    pub public_url: Option<String>,
}

#[derive(Clone, Section)]
pub struct Storage {
    #[env("SUPABASE_INTERNAL_URL")]
    pub internal_url: Option<String>,
    #[env("SUPABASE_PUBLIC_URL")]
    pub public_url: Option<String>,
    #[env("SUPABASE_SERVICE_ROLE_KEY")]
    pub service_role_key: Option<String>,
    #[env("STORAGE_BUCKET", default = "assets")]
    pub bucket: String,
}

#[derive(Clone, Section)]
pub struct Ai {
    #[env("AI_ENCRYPTION_KEY")]
    pub encryption_key: Option<String>,
    #[env("ERP_REALTIME_SECRET")]
    pub realtime_secret: Option<String>,
    #[env("DATABASE_URL")]
    pub database_url: Option<String>,
}

#[derive(Clone, Section)]
pub struct Portfolio {
    #[env("PUBLIC_API_BASE_URL")]
    pub public_api_base_url: Option<String>,
    #[env("CLOUDFLARE_ACCOUNT_ID")]
    pub cloudflare_account_id: Option<String>,
    #[env("CLOUDFLARE_BROWSER_TOKEN")]
    pub cloudflare_browser_token: Option<String>,
}

/// The shop's static merchant QRIS (the text inside the QR printed at the counter). The cashier's
/// QR for each sale is made from it with the exact total.
#[derive(Clone, Section)]
pub struct Payments {
    #[env("POS_STATIC_QRIS")]
    pub static_qris: Option<String>,
    /// Shared with the pay-relay app on the merchant's phone, which signs each money-in it sees.
    #[env("QRIS_WEBHOOK_SECRET")]
    pub relay_secret: Option<String>,
}

#[derive(Clone, Section)]
pub struct WebSite {
    #[env("WEB_SUPABASE_URL")]
    pub supabase_url: Option<String>,
    #[env("WEB_SUPABASE_SERVICE_ROLE_KEY")]
    pub supabase_service_role_key: Option<String>,
    #[env("WEB_SUPABASE_ANON_KEY")]
    pub supabase_anon_key: Option<String>,
    #[env("WEB_ALLOWED_ORIGINS")]
    pub allowed_origins: Option<String>,
}

impl Supabase {
    pub fn session_secret(&self) -> Option<String> {
        self.jwt_secret.clone()
    }

    /// Where Supabase Auth says its session tokens come from: `SUPABASE_JWT_ISSUER`, or `<public URL>/auth/v1`.
    pub fn session_issuer(&self) -> Option<String> {
        self.jwt_issuer.clone().or_else(|| {
            self.public_url
                .as_deref()
                .map(|url| format!("{}/auth/v1", url.trim_end_matches('/')))
        })
    }
}
