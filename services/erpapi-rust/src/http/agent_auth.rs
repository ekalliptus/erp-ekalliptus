use laravel::auth::{Authenticatable, RequestGuard};
use laravel::container::singleton;
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::http::Request;
use laravel::str::Uuid;

use crate::models::PrintDevice;
use crate::models::print_device::{hash_agent_token, verify_agent_token_hash};

impl Authenticatable for PrintDevice {
    type Id = Uuid;
    fn auth_id(&self) -> Uuid {
        self.id
    }
    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }
    fn remember_token(&self) -> Option<&str> {
        None
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AgentDenied {
    #[error("Unauthorized: X-Print-Agent-Token tidak valid.")]
    Missing,
    #[error("Unauthorized: token print bridge ditolak atau nonaktif.")]
    Invalid,
}

#[singleton]
pub struct AgentTokens;

impl RequestGuard for AgentTokens {
    type User = PrintDevice;
    async fn user(&self, request: &Request) -> laravel::Result<Option<PrintDevice>> {
        let token = request.header("x-print-agent-token").unwrap_or_default().trim();
        if token.len() < 16 {
            return Err(laravel::Error::new(401, AgentDenied::Missing));
        }
        let hash = hash_agent_token(token);
        let device = db::query!("SELECT * FROM print_devices WHERE is_active AND agent_token_hash={hash} LIMIT 1")
            .select_one_as::<PrintDevice>()
            .await?;
        match device {
            Some(device) if verify_agent_token_hash(token, &device.agent_token_hash) => Ok(Some(device)),
            _ => Err(laravel::Error::new(401, AgentDenied::Invalid)),
        }
    }
}
