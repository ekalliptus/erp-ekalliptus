use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};

pub const HEARTBEAT_ONLINE_WINDOW_MS: i64 = 7 * 60 * 60 * 1000;
pub const QR_FRESHNESS_WINDOW_MS: i64 = 90_000;
pub const DEFAULT_PRINTER_MODEL: &str = "HP Smart Tank 580-590 series";

#[derive(Clone, Debug, db::FromRow)]
pub struct PrintDevice {
    pub id: Uuid,
    pub device_name: String,
    pub host: Option<String>,
    pub mdns_host: Option<String>,
    pub model: String,
    pub agent_token_hash: String,
    pub is_active: bool,
    pub last_heartbeat_at: Option<Timestamp>,
    pub printer_state: String,
    #[db(json)]
    pub printer_state_reasons: Value,
    #[db(json)]
    pub ink_levels: Value,
    #[db(json)]
    pub capabilities: Value,
    pub openwa_status: String,
    pub openwa_qr_code: Option<String>,
    pub openwa_link_code: Option<String>,
    pub openwa_qr_updated_at: Option<Timestamp>,
    pub dry_run_mode: bool,
    pub pending_command: Option<String>,
    #[db(json)]
    pub pending_command_payload: Value,
    pub pending_command_at: Option<Timestamp>,
    pub last_command_result: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PrintDevice {
    /// Serializes a device for ERP clients, hiding secret/internal fields and gating WhatsApp pairing codes.
    pub fn to_client_json(&self, include_pairing: bool) -> Value {
        let now_ms = laravel::now().timestamp().as_millisecond();
        let is_online = self
            .last_heartbeat_at
            .is_some_and(|hb| now_ms - hb.as_millisecond() <= HEARTBEAT_ONLINE_WINDOW_MS);
        let expose_pairing = include_pairing
            && is_online
            && self.openwa_status == "qr_required"
            && self
                .openwa_qr_updated_at
                .is_some_and(|qr| now_ms - qr.as_millisecond() <= QR_FRESHNESS_WINDOW_MS);

        json!({
            "id": self.id,
            "device_name": self.device_name,
            "host": self.host,
            "mdns_host": self.mdns_host,
            "model": self.model,
            "is_active": self.is_active,
            "is_online": is_online,
            "last_heartbeat_at": self.last_heartbeat_at.map(|ts| format!("{ts:.3}")),
            "printer_state": self.printer_state,
            "printer_state_reasons": self.printer_state_reasons,
            "ink_levels": self.ink_levels,
            "capabilities": self.capabilities,
            "openwa_status": self.openwa_status,
            "openwa_qr_code": if expose_pairing { self.openwa_qr_code.as_deref() } else { None },
            "openwa_link_code": if expose_pairing { self.openwa_link_code.as_deref() } else { None },
            "openwa_qr_updated_at": if expose_pairing {
                self.openwa_qr_updated_at.map(|ts| format!("{ts:.3}"))
            } else {
                None
            },
            "dry_run_mode": self.dry_run_mode,
            "pending_command": self.pending_command,
            "pending_command_at": self.pending_command_at.map(|ts| format!("{ts:.3}")),
            "last_command_result": self.last_command_result,
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
            "updated_at": format!("{:.3}", self.updated_at),
        })
    }
}

/// Validates a strict 36-character hyphenated UUID string matching the Node `UUID_RE` contract.
pub fn parse_uuid(raw: &str) -> Option<Uuid> {
    let bytes = raw.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    for (idx, &byte) in bytes.iter().enumerate() {
        if matches!(idx, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
        } else if !byte.is_ascii_hexdigit() {
            return None;
        }
    }
    raw.parse::<Uuid>().ok()
}

pub fn generate_agent_token() -> String {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should generate 32 bytes");
    let mut out = String::with_capacity(68);
    out.push_str("ekp_");
    push_hex(&bytes, &mut out);
    out
}

pub fn hash_agent_token(raw_token: &str) -> String {
    let digest = digest(&SHA256, raw_token.trim().as_bytes());
    let mut out = String::with_capacity(64);
    push_hex(digest.as_ref(), &mut out);
    out
}

pub fn verify_agent_token_hash(raw_token: &str, stored_hex: &str) -> bool {
    if raw_token.is_empty() || stored_hex.is_empty() {
        return false;
    }
    let computed_hex = hash_agent_token(raw_token);
    if computed_hex.len() != stored_hex.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in computed_hex.as_bytes().iter().zip(stored_hex.as_bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

fn push_hex(bytes: &[u8], out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for &byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
}
