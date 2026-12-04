use std::collections::HashMap;
use std::sync::Mutex;

use laravel::container::singleton;
use laravel::http::Request;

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
        match guard.get_mut(key) {
            Some(bucket) if bucket.reset_at_ms >= now_ms => {
                if bucket.count >= limit {
                    return false;
                }
                bucket.count += 1;
                true
            }
            _ => {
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

/// Resolves the caller's IP from proxy headers (`cf-connecting-ip`, `x-forwarded-for`, `x-real-ip`), else `"unknown"`.
pub fn client_ip(request: &Request) -> String {
    request
        .header("cf-connecting-ip")
        .or_else(|| {
            request
                .header("x-forwarded-for")
                .and_then(|raw| raw.split(',').next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| request.header("x-real-ip").map(str::trim).filter(|s| !s.is_empty()))
        .map_or_else(|| "unknown".to_owned(), str::to_owned)
}
