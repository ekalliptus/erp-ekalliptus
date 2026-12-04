use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};

use crate::config::services::Ai;

const CIPHER_PREFIX: &str = "v1:";
const IV_BYTES: usize = 12;
const TAG_BYTES: usize = 16;

fn resolve_secret_key(secret_override: Option<&str>) -> laravel::Result<[u8; 32]> {
    let from_env = || {
        let config = laravel::config();
        let cfg = config.section::<Ai>();
        [&cfg.encryption_key, &cfg.realtime_secret, &cfg.database_url]
            .into_iter()
            .filter_map(|opt| opt.as_deref())
            .find(|s| !s.trim().is_empty())
            .map(str::to_owned)
    };

    let raw = secret_override
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(from_env)
        .ok_or_else(|| laravel::Error::msg("AI encryption secret is not configured in environment."))?;

    let material = format!("ekalliptus-ai-key-v1:{raw}");
    let hashed = digest(&SHA256, material.as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(hashed.as_ref());
    Ok(key)
}

fn aead_key(raw_key: &[u8; 32]) -> laravel::Result<LessSafeKey> {
    let unbound = UnboundKey::new(&AES_256_GCM, raw_key)
        .map_err(|_| laravel::Error::msg("Failed to initialize AES-256-GCM key."))?;
    Ok(LessSafeKey::new(unbound))
}

/// Encrypts a plaintext API key using AES-256-GCM in the `v1:<ivHex>:<tagHex>:<cipherHex>` format compatible with Node.
pub fn encrypt_api_key(plain: &str, secret_override: Option<&str>) -> laravel::Result<String> {
    let trimmed = plain.trim();
    if trimmed.is_empty() {
        return Err(laravel::Error::msg("Cannot encrypt empty API key."));
    }

    let raw_key = resolve_secret_key(secret_override)?;
    let key = aead_key(&raw_key)?;

    let mut iv = [0u8; IV_BYTES];
    SystemRandom::new()
        .fill(&mut iv)
        .map_err(|_| laravel::Error::msg("Failed to generate random IV for API key."))?;

    let mut in_out = trimmed.as_bytes().to_vec();
    let nonce = Nonce::assume_unique_for_key(iv);
    let tag = key
        .seal_in_place_separate_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| laravel::Error::msg("Failed to encrypt AI API key."))?;

    Ok(format!(
        "{CIPHER_PREFIX}{}:{}:{}",
        hex_encode(&iv),
        hex_encode(tag.as_ref()),
        hex_encode(&in_out)
    ))
}

/// Decrypts a `v1:<ivHex>:<tagHex>:<cipherHex>` API key, returning `None` on wrong key, tampering, or empty text.
pub fn decrypt_api_key(ciphertext: Option<&str>, secret_override: Option<&str>) -> Option<String> {
    let ciphertext = ciphertext?;
    let rest = ciphertext.strip_prefix(CIPHER_PREFIX)?;
    let mut parts = rest.split(':');
    let iv_hex = parts.next()?;
    let tag_hex = parts.next()?;
    let data_hex = parts.next()?;
    if parts.next().is_some() || iv_hex.is_empty() || tag_hex.is_empty() || data_hex.is_empty() {
        return None;
    }

    let iv = hex_decode(iv_hex)?;
    let tag = hex_decode(tag_hex)?;
    let data = hex_decode(data_hex)?;
    if iv.len() != IV_BYTES || tag.len() != TAG_BYTES || data.is_empty() {
        return None;
    }

    let raw_key = resolve_secret_key(secret_override).ok()?;
    let key = aead_key(&raw_key).ok()?;
    let iv_arr: [u8; IV_BYTES] = iv.try_into().ok()?;
    let nonce = Nonce::assume_unique_for_key(iv_arr);

    let mut in_out = Vec::with_capacity(data.len() + tag.len());
    in_out.extend_from_slice(&data);
    in_out.extend_from_slice(&tag);

    let opened = key.open_in_place(nonce, Aad::empty(), &mut in_out).ok()?;
    let text = std::str::from_utf8(opened).ok()?.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Masks an API key for display without exposing middle secret bytes.
pub fn mask_api_key(plain: Option<&str>) -> String {
    let Some(raw) = plain else {
        return String::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() >= 10 {
        let head: String = chars.iter().take(4).collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        return format!("{head}\u{2022}\u{2022}\u{2022}\u{2022}{tail}");
    }
    if chars.len() > 4 {
        let tail: String = chars[chars.len() - 4..].iter().collect();
        return format!("\u{2022}\u{2022}\u{2022}\u{2022}{tail}");
    }
    "\u{2022}\u{2022}\u{2022}\u{2022}".to_owned()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(input: &str) -> Option<Vec<u8>> {
    if !input.len().is_multiple_of(2) {
        return None;
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for &[hi_b, lo_b] in bytes.as_chunks::<2>().0 {
        let hi = from_hex(hi_b)?;
        let lo = from_hex(lo_b)?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrypts_node_aes_256_gcm_golden_vector_and_rejects_tampering() {
        let secret = "test-master-secret-32-chars-minimum";
        let golden = "v1:00112233445566778899aabb:0446bf00ca2a06d02cd413f0efde1edd:6be52c0b49be56b7760bc14f20d2d6510760ac3bf3ac25";
        assert_eq!(
            decrypt_api_key(Some(golden), Some(secret)).as_deref(),
            Some("sk-proj-abc123456789xyz")
        );
        assert_eq!(decrypt_api_key(Some(golden), Some("wrong-secret")), None);

        let mut tampered = golden.to_owned();
        tampered.pop();
        tampered.pop();
        tampered.push_str("00");
        assert_eq!(decrypt_api_key(Some(&tampered), Some(secret)), None);

        let encrypted = encrypt_api_key("sk-roundtrip-secret-999", Some(secret)).expect("encrypt");
        assert!(encrypted.starts_with("v1:"));
        assert!(!encrypted.contains("sk-roundtrip-secret-999"));
        assert_eq!(
            decrypt_api_key(Some(&encrypted), Some(secret)).as_deref(),
            Some("sk-roundtrip-secret-999")
        );
    }

    #[test]
    fn masks_api_keys_safely() {
        assert_eq!(
            mask_api_key(Some("sk-proj-1234567890abcd")),
            "sk-p\u{2022}\u{2022}\u{2022}\u{2022}abcd"
        );
        assert_eq!(mask_api_key(Some("12345678")), "\u{2022}\u{2022}\u{2022}\u{2022}5678");
        assert_eq!(mask_api_key(Some("abcd")), "\u{2022}\u{2022}\u{2022}\u{2022}");
        assert_eq!(mask_api_key(Some("")), "");
        assert_eq!(mask_api_key(None), "");
    }
}
