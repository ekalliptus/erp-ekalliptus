use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

use laravel::container::singleton;
use laravel::http::Request;

const MAX_RATE_LIMIT_BUCKETS: usize = 20_000;
const PRUNE_THRESHOLD_BUCKETS: usize = 1_024;
const MAX_IP_HEADER_LEN: usize = 64;

struct Bucket {
    count: u32,
    reset_at_ms: i64,
}

/// Per-application fixed-window in-memory rate limiter mirroring `services/rate-limit.ts`.
#[singleton]
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl RateLimiter {
    fn check(&self, key: &str, limit: u32, window_ms: i64, now_ms: i64) -> bool {
        let mut guard = self.buckets.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.len() >= PRUNE_THRESHOLD_BUCKETS {
            guard.retain(|_, bucket| bucket.reset_at_ms >= now_ms);
        }
        match guard.get_mut(key) {
            Some(bucket) if bucket.reset_at_ms >= now_ms => {
                if bucket.count >= limit {
                    return false;
                }
                bucket.count += 1;
                true
            }
            _ => {
                if !guard.contains_key(key) && guard.len() >= MAX_RATE_LIMIT_BUCKETS {
                    guard.retain(|_, bucket| bucket.reset_at_ms >= now_ms);
                    if guard.len() >= MAX_RATE_LIMIT_BUCKETS {
                        return false;
                    }
                }
                guard.insert(
                    key.to_owned(),
                    Bucket {
                        count: 1,
                        reset_at_ms: now_ms + window_ms,
                    },
                );
                true
            }
        }
    }
}

/// Checks and consumes one fixed-window rate-limit token for `key`, returning `false` when exceeded.
pub async fn check_rate_limit(key: &str, limit: u32, window_ms: i64) -> laravel::Result<bool> {
    let limiter = laravel::resolve::<RateLimiter>().await?;
    let now_ms = laravel::now().timestamp().as_millisecond();
    Ok(limiter.check(key, limit, window_ms, now_ms))
}

fn parse_client_ip(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_IP_HEADER_LEN {
        return None;
    }
    trimmed.parse::<IpAddr>().ok().map(|ip| ip.to_string())
}

/// Resolves the caller's IP from verified Cloudflare headers or reverse-proxy headers, else `"unknown"`.
pub fn client_ip(request: &Request) -> String {
    let has_cf_ray = request.header("cf-ray").is_some_and(|v| !v.trim().is_empty());
    let cf_ip = if has_cf_ray {
        request.header("cf-connecting-ip").and_then(parse_client_ip)
    } else {
        None
    };

    cf_ip
        .or_else(|| {
            request
                .header("x-forwarded-for")
                .and_then(|raw| raw.split(',').next())
                .and_then(parse_client_ip)
        })
        .or_else(|| request.header("x-real-ip").and_then(parse_client_ip))
        .unwrap_or_else(|| "unknown".to_owned())
}
