use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use laravel::container::singleton;
use laravel::http::Request;
use laravel::http::client::{self, reqwest::redirect::Policy};
use laravel::time::ToSpan;
use serde_json::{Value, json};

use crate::config::services::Portfolio;

const SELF_CAPTURE_PROVIDER_HOSTS: [&str; 2] = ["s0.wp.com", "api.microlink.io"];

const EXCLUDED_SUBPAGE_PREFIXES: [&str; 14] = [
    "/_next",
    "/api",
    "/favicon",
    "/icon",
    "/apple",
    "/manifest",
    "/robots",
    "/sitemap",
    "/legal",
    "/privacy",
    "/terms",
    "/login",
    "/register",
    "/auth",
];

const EXCLUDED_SUBPAGE_EXTS: [&str; 19] = [
    ".js",
    ".css",
    ".png",
    ".jpg",
    ".jpeg",
    ".webp",
    ".avif",
    ".svg",
    ".gif",
    ".ico",
    ".pdf",
    ".apk",
    ".zip",
    ".xml",
    ".json",
    ".webmanifest",
    ".txt",
    ".mp4",
    ".mp3",
];

const NON_DOMAIN_FILE_EXTS: [&str; 53] = [
    "js", "ts", "tsx", "jsx", "mjs", "cjs", "css", "scss", "html", "htm", "json", "png", "jpg", "jpeg", "webp", "avif",
    "svg", "gif", "ico", "pdf", "apk", "zip", "gz", "tar", "md", "txt", "sql", "env", "xml", "yml", "yaml", "csv",
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "mp3", "mp4", "mov", "wav", "exe", "vbs", "ps1", "sh", "php", "py",
    "go", "rs", "dart", "kt", "java",
];
// Plus c, cpp, h, lock, map from schemas.ts NON_DOMAIN_FILE_EXTS:
const EXTRA_NON_DOMAIN_EXTS: [&str; 5] = ["c", "cpp", "h", "lock", "map"];

type DnsLookupHook = Arc<dyn Fn(&str) -> Result<Vec<IpAddr>, String> + Send + Sync>;

/// Injectable DNS lookup service so production uses OS DNS and tests can simulate public/private DNS targets.
#[derive(Clone)]
pub struct PublicDnsResolver {
    lookup: DnsLookupHook,
}

impl PublicDnsResolver {
    /// Default OS DNS resolver querying `(host, 443)`.
    pub fn system() -> Self {
        Self {
            lookup: Arc::new(|host| {
                let addrs = (host, 443)
                    .to_socket_addrs()
                    .map_err(|err| err.to_string())?
                    .map(|addr| addr.ip())
                    .collect::<Vec<_>>();
                Ok(addrs)
            }),
        }
    }

    /// Custom resolver hook intended for unit and integration tests.
    pub fn from_fn<F>(func: F) -> Self
    where
        F: Fn(&str) -> Result<Vec<IpAddr>, String> + Send + Sync + 'static,
    {
        Self { lookup: Arc::new(func) }
    }

    pub fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        (self.lookup)(host)
    }
}

#[singleton]
async fn public_dns_resolver() -> laravel::Result<PublicDnsResolver> {
    Ok(PublicDnsResolver::system())
}

type SleepFuture = Pin<Box<dyn Future<Output = ()> + Send>>;
type SleepHook = Arc<dyn Fn(u64) -> SleepFuture + Send + Sync>;

/// Injectable sleeper for mShots polling delays (`tokio::time::sleep` in production, `noop` in tests).
#[derive(Clone)]
pub struct CaptureSleeper {
    sleep: SleepHook,
}

impl CaptureSleeper {
    /// Production sleeper backed by Tokio's async timer.
    pub fn system() -> Self {
        Self {
            sleep: Arc::new(|ms| Box::pin(tokio::time::sleep(Duration::from_millis(ms)))),
        }
    }

    /// Zero-delay sleeper for integration tests exercising mShots retries.
    pub fn noop() -> Self {
        Self {
            sleep: Arc::new(|_| Box::pin(std::future::ready(()))),
        }
    }

    pub async fn sleep_ms(&self, ms: u64) {
        (self.sleep)(ms).await;
    }
}

#[singleton]
async fn capture_sleeper() -> laravel::Result<CaptureSleeper> {
    Ok(CaptureSleeper::system())
}

const MIN_IMAGE_BYTES: usize = 4096;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoCaptureVariant {
    Desktop,
    Mobile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SafeRasterMime {
    Png,
    Jpeg,
    Webp,
}

impl SafeRasterMime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoCaptureProvider {
    Cloudflare,
    Mshots,
    Microlink,
    OgImage,
}

impl DemoCaptureProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cloudflare => "cloudflare",
            Self::Mshots => "mshots",
            Self::Microlink => "microlink",
            Self::OgImage => "og_image",
        }
    }
}

#[derive(Clone, Debug)]
pub enum CaptureVariantResult {
    Ok {
        bytes: Vec<u8>,
        mime: SafeRasterMime,
        provider: DemoCaptureProvider,
    },
    Err {
        reason: String,
    },
}

/// Metadata extracted from a validated public webpage for AI portfolio autofill prompts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebpageContext {
    pub url: String,
    pub hostname: String,
    pub title: String,
    pub description: String,
    pub keywords: String,
    pub headings: Vec<String>,
    pub visible_text: String,
    pub detected_tech_clues: Vec<String>,
    pub og_image_url: Option<String>,
    pub subpage_urls: Vec<String>,
}

/// Parsed HTTP/HTTPS URL normalized without external crates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub has_userinfo: bool,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

impl ParsedUrl {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let (scheme_raw, after_scheme) = trimmed.split_once("://")?;
        if scheme_raw.is_empty()
            || !scheme_raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return None;
        }
        let scheme = scheme_raw.to_ascii_lowercase();

        let (without_frag, fragment) = match after_scheme.split_once('#') {
            Some((left, frag)) => (left, Some(frag.to_owned())),
            None => (after_scheme, None),
        };
        let (before_query, query) = match without_frag.split_once('?') {
            Some((left, q)) => (left, Some(q.to_owned())),
            None => (without_frag, None),
        };
        let (authority, path_raw) = match before_query.split_once('/') {
            Some((auth, tail)) => (auth, format!("/{tail}")),
            None => (before_query, "/".to_owned()),
        };
        if authority.is_empty() {
            return None;
        }

        let (has_userinfo, hostport) = match authority.rsplit_once('@') {
            Some((userinfo, hp)) => (!userinfo.is_empty() || authority.contains('@'), hp),
            None => (false, authority),
        };
        if hostport.is_empty() {
            return None;
        }

        let (host_raw, port) = if hostport.starts_with('[') {
            let end_bracket = hostport.find(']')?;
            let host_inner = &hostport[1..end_bracket];
            let tail = &hostport[end_bracket + 1..];
            let port = if tail.is_empty() {
                None
            } else {
                let port_str = tail.strip_prefix(':')?;
                if port_str.is_empty() {
                    None
                } else {
                    Some(port_str.parse::<u16>().ok()?)
                }
            };
            (format!("[{}]", host_inner.to_ascii_lowercase()), port)
        } else if let Some((h, p)) = hostport.rsplit_once(':') {
            if p.chars().all(|c| c.is_ascii_digit()) {
                let port = if p.is_empty() {
                    None
                } else {
                    Some(p.parse::<u16>().ok()?)
                };
                (h.to_ascii_lowercase(), port)
            } else {
                return None;
            }
        } else {
            (hostport.to_ascii_lowercase(), None)
        };

        if host_raw.is_empty() || host_raw.chars().any(char::is_whitespace) {
            return None;
        }

        Some(Self {
            scheme,
            has_userinfo,
            host: host_raw,
            port,
            path: path_raw,
            query,
            fragment,
        })
    }

    pub fn bare_host(&self) -> &str {
        self.host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(&self.host)
    }

    pub fn is_default_port(&self) -> bool {
        matches!(
            (self.scheme.as_str(), self.port),
            ("https", None | Some(443)) | ("http", None | Some(80))
        )
    }

    pub fn origin(&self) -> String {
        match (self.port, self.is_default_port()) {
            (Some(port), false) => format!("{}://{}:{port}", self.scheme, self.host),
            _ => format!("{}://{}", self.scheme, self.host),
        }
    }

    pub fn to_normalized_string(&self) -> String {
        let mut out = format!("{}{}", self.origin(), self.path);
        if let Some(query) = &self.query
            && !query.is_empty()
        {
            out.push('?');
            out.push_str(query);
        } else if self.query.is_some() {
            // Match WHATWG URL which drops bare '?' if empty? Actually JS keeps '?' if explicitly present, wait: keep if non-empty.
        }
        if let Some(frag) = &self.fragment {
            out.push('#');
            out.push_str(frag);
        }
        out
    }

    /// Resolves a relative href/location against `self` per common web redirect rules.
    pub fn resolve_relative(&self, reference: &str) -> Option<Self> {
        let ref_trimmed = reference.trim();
        if ref_trimmed.is_empty() {
            return Some(self.clone());
        }
        if ref_trimmed.contains("://") {
            return Self::parse(ref_trimmed);
        }
        if let Some(rest) = ref_trimmed.strip_prefix("//") {
            return Self::parse(&format!("{}://{rest}", self.scheme));
        }
        if let Some(frag) = ref_trimmed.strip_prefix('#') {
            let mut next = self.clone();
            next.fragment = Some(frag.to_owned());
            return Some(next);
        }
        if let Some(q) = ref_trimmed.strip_prefix('?') {
            let (query_part, frag) = match q.split_once('#') {
                Some((left, f)) => (left, Some(f.to_owned())),
                None => (q, None),
            };
            let mut next = self.clone();
            next.query = Some(query_part.to_owned());
            next.fragment = frag;
            return Some(next);
        }

        let (path_and_query, fragment) = match ref_trimmed.split_once('#') {
            Some((left, f)) => (left, Some(f.to_owned())),
            None => (ref_trimmed, None),
        };
        let (raw_path, query) = match path_and_query.split_once('?') {
            Some((p, q)) => (p, Some(q.to_owned())),
            None => (path_and_query, None),
        };

        let resolved_path = if raw_path.starts_with('/') {
            normalize_dot_segments(raw_path)
        } else {
            let base_dir = match self.path.rfind('/') {
                Some(idx) => &self.path[..=idx],
                None => "/",
            };
            normalize_dot_segments(&format!("{base_dir}{raw_path}"))
        };

        Some(Self {
            scheme: self.scheme.clone(),
            has_userinfo: false,
            host: self.host.clone(),
            port: self.port,
            path: resolved_path,
            query,
            fragment,
        })
    }
}

fn normalize_dot_segments(path: &str) -> String {
    let trailing_slash = path.ends_with('/') && path.len() > 1;
    let mut stack: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    if stack.is_empty() {
        return "/".to_owned();
    }
    let mut out = format!("/{}", stack.join("/"));
    if trailing_slash {
        out.push('/');
    }
    out
}

/// Checks whether `raw` is a valid non-empty `https://` URL with a non-empty hostname.
pub fn is_safe_https_url(raw: &str) -> bool {
    let Some(parsed) = ParsedUrl::parse(raw) else {
        return false;
    };
    parsed.scheme == "https" && !parsed.bare_host().is_empty()
}

/// Returns true if `host` is an IPv4 or IPv6 address literal.
pub fn is_ip_literal(host: &str) -> bool {
    let bare = host
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or_else(|| host.trim());
    bare.parse::<IpAddr>().is_ok()
}

/// Returns true if a hostname matches internal/metadata/reserved hostnames blocked from SSRF.
pub fn is_blocked_internal_hostname(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let h = h.trim_end_matches('.');
    h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".arpa")
        || h == "metadata.google.internal"
}

fn is_private_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _d] = ip.octets();
    a == 0
        || a == 10
        || (a == 100 && (64..=127).contains(&b))
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 224
}

/// Returns true when an IPv4/IPv6 address belongs to loopback, private, link-local, unspecified, CGNAT, or multicast ranges.
pub fn is_private_or_reserved_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_private_ipv4(mapped);
            }
            if v6 == Ipv6Addr::UNSPECIFIED || v6 == Ipv6Addr::LOCALHOST {
                return true;
            }
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || (first & 0xff00) == 0xff00
        }
    }
}

/// Validates a public HTTPS URL against SSRF and internal DNS targets.
pub async fn validate_public_capture_url(raw_url: &str) -> Result<ValidatedPublicUrl, String> {
    let resolver = laravel::resolve::<PublicDnsResolver>()
        .await
        .unwrap_or_else(|_| Arc::new(PublicDnsResolver::system()).into());
    validate_public_capture_url_with(raw_url, &resolver)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedPublicUrl {
    pub url: String,
    pub hostname: String,
}

/// Synchronous SSRF URL + DNS validator parameterized over `PublicDnsResolver`.
pub fn validate_public_capture_url_with(
    raw_url: &str,
    resolver: &PublicDnsResolver,
) -> Result<ValidatedPublicUrl, String> {
    let parsed = ParsedUrl::parse(raw_url).ok_or_else(|| "URL demo tidak valid.".to_owned())?;
    if parsed.scheme != "https" {
        return Err("URL demo wajib menggunakan protokol HTTPS.".to_owned());
    }
    if parsed.has_userinfo {
        return Err("URL demo tidak boleh mengandung kredensial.".to_owned());
    }
    if !parsed.is_default_port() {
        return Err("URL demo hanya diizinkan pada port HTTPS standar (443).".to_owned());
    }

    let host = parsed.bare_host().to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    if host.is_empty() || !host.contains('.') {
        return Err("Hostname URL demo harus berupa domain publik yang valid.".to_owned());
    }
    if is_ip_literal(host) {
        return Err("URL demo tidak boleh menggunakan alamat IP langsung.".to_owned());
    }
    if is_blocked_internal_hostname(host) || SELF_CAPTURE_PROVIDER_HOSTS.contains(&host) {
        return Err("Hostname URL demo tidak diizinkan untuk pengambilan gambar.".to_owned());
    }

    let Ok(addrs) = resolver.resolve(host) else {
        return Err("Domain URL demo tidak dapat di-resolve melalui DNS.".to_owned());
    };
    if addrs.is_empty() {
        return Err("Domain URL demo tidak memiliki alamat IP DNS yang valid.".to_owned());
    }
    for addr in addrs {
        if is_private_or_reserved_ip(addr) {
            return Err("URL demo mengarah ke alamat jaringan privat atau terlarang.".to_owned());
        }
    }

    Ok(ValidatedPublicUrl {
        url: parsed.to_normalized_string(),
        hostname: host.to_owned(),
    })
}

/// Converts a portfolio title into a URL slug matching `slugifyPortfolioTitle`.
pub fn slugify_portfolio_title(input: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = true;
    for ch in input.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            slug.push(lower);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug.chars().take(96).collect()
}

fn trim_url_trailing_punctuation(raw: &str) -> &str {
    raw.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']'])
}

fn is_allowed_public_host_for_extract(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    let lower = lower.trim_end_matches('.');
    if lower.is_empty() || !lower.contains('.') {
        return false;
    }
    if is_ip_literal(lower) || lower.contains(':') {
        return false;
    }
    !is_blocked_internal_hostname(lower)
}

fn is_non_domain_ext(ext: &str) -> bool {
    NON_DOMAIN_FILE_EXTS.contains(&ext) || EXTRA_NON_DOMAIN_EXTS.contains(&ext)
}

/// Extracts the first public `https://` URL or public domain token from free text (`extractPublicUrlFromText`).
pub fn extract_public_url_from_text(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut scan_pos = 0usize;
    while scan_pos < lower.len() {
        let next_https = lower[scan_pos..].find("https://").map(|i| scan_pos + i);
        let next_http = lower[scan_pos..].find("http://").map(|i| scan_pos + i);
        let start = match (next_https, next_http) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => break,
        };

        let tail = &text[start..];
        let end_rel = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')'))
            .unwrap_or(tail.len());
        let candidate = trim_url_trailing_punctuation(&tail[..end_rel]);
        let normalized = if candidate.len() >= 7 && candidate[..7].eq_ignore_ascii_case("http://") {
            format!("https://{}", &candidate[7..])
        } else {
            candidate.to_owned()
        };

        if let Some(parsed) = ParsedUrl::parse(&normalized)
            && parsed.scheme == "https"
            && !parsed.has_userinfo
            && parsed.is_default_port()
            && is_allowed_public_host_for_extract(parsed.bare_host())
        {
            return Some(parsed.to_normalized_string());
        }

        scan_pos = start + end_rel.max(1);
    }

    // Bare domain scan mirroring `domainRe` in packages/contracts/src/schemas.ts.
    let bytes = text.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        let prev_ok = idx == 0 || {
            let p = bytes[idx - 1];
            !(p.is_ascii_alphanumeric() || matches!(p, b'_' | b'@' | b'.' | b'-'))
        };
        if prev_ok && bytes[idx].is_ascii_alphanumeric() {
            let mut end = idx;
            while end < bytes.len() {
                let c = bytes[end];
                if c.is_ascii_whitespace() || matches!(c, b'<' | b'>' | b'"' | b'\'' | b')') {
                    break;
                }
                end += 1;
            }
            let raw_cand = trim_url_trailing_punctuation(&text[idx..end]);
            let host_part = raw_cand.split('/').next().unwrap_or("");
            if looks_like_domain(host_part) && is_allowed_public_host_for_extract(host_part) {
                let tld = host_part.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                if (2..=24).contains(&tld.len())
                    && tld.chars().all(|c| c.is_ascii_alphabetic())
                    && !is_non_domain_ext(&tld)
                    && let Some(parsed) = ParsedUrl::parse(&format!("https://{raw_cand}"))
                    && is_allowed_public_host_for_extract(parsed.bare_host())
                {
                    return Some(parsed.to_normalized_string());
                }
            }
            idx = end.max(idx + 1);
            continue;
        }
        idx += 1;
    }

    None
}

fn looks_like_domain(host: &str) -> bool {
    if host.is_empty() || !host.contains('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels
            .iter()
            .all(|lbl| !lbl.is_empty() && lbl.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// Fetches public HTML metadata from `raw_url` with up to 3 SSRF-validated hops (`fetchPublicWebpageContext`).
pub async fn fetch_public_webpage_context(raw_url: &str) -> Option<WebpageContext> {
    let mut current_url = raw_url.trim().to_owned();
    let mut final_url = current_url.clone();
    let mut final_hostname = String::new();
    let mut final_html: Option<String> = None;

    for hop in 0..=3 {
        let validated = validate_public_capture_url(&current_url).await.ok()?;
        let response = client::get(&validated.url)
            .timeout(8.seconds())
            .header("accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8")
            .header("user-agent", "EkalliptusPortfolioBot/1.0")
            .configure_transport(|transport| transport.redirect(Policy::none()))
            .await
            .ok()?;

        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            if hop == 3 {
                return None;
            }
            let location = response.header("location")?;
            let base = ParsedUrl::parse(&validated.url)?;
            current_url = base.resolve_relative(location)?.to_normalized_string();
            continue;
        }

        if status != 200 {
            return None;
        }
        let content_type = response.header("content-type").unwrap_or("").to_ascii_lowercase();
        if !content_type.contains("text/html") {
            return None;
        }

        let raw_html: String = response.text().chars().take(300_000).collect();
        if raw_html.is_empty() {
            return None;
        }
        final_url = validated.url;
        final_hostname = validated.hostname;
        final_html = Some(raw_html);
        break;
    }

    let raw_html = final_html?;
    Some(extract_webpage_context(&raw_html, &final_url, &final_hostname))
}

/// Extracts metadata, headings, visible text, tech clues, and internal subpages from HTML.
pub fn extract_webpage_context(raw_html: &str, final_url: &str, final_hostname: &str) -> WebpageContext {
    let meta_map = extract_meta_map(raw_html);
    let title_from_tag = find_first_tag_inner(raw_html, "title").map(strip_tags);
    let title = title_from_tag
        .filter(|s| !s.is_empty())
        .or_else(|| meta_map.get("og:title").cloned())
        .unwrap_or_default();
    let description = meta_map
        .get("description")
        .or_else(|| meta_map.get("og:description"))
        .cloned()
        .unwrap_or_default();
    let keywords = meta_map.get("keywords").cloned().unwrap_or_default();

    let og_image_url = meta_map
        .get("og:image")
        .or_else(|| meta_map.get("twitter:image"))
        .and_then(|raw_og| {
            let base = ParsedUrl::parse(final_url)?;
            let resolved = base.resolve_relative(raw_og)?;
            (resolved.scheme == "https").then(|| resolved.to_normalized_string())
        });

    let headings = extract_headings(raw_html);
    let stripped_html = strip_ignored_blocks(raw_html);
    let visible_text: String = strip_tags(&stripped_html).chars().take(3200).collect();

    WebpageContext {
        url: final_url.to_owned(),
        hostname: final_hostname.to_owned(),
        title: title.chars().take(200).collect(),
        description: description.chars().take(400).collect(),
        keywords: keywords.chars().take(300).collect(),
        headings,
        detected_tech_clues: detect_tech_clues_from_html(raw_html, &visible_text),
        visible_text,
        og_image_url,
        subpage_urls: extract_internal_subpages(raw_html, final_url),
    }
}

fn decode_html_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        rest = &rest[amp_idx..];
        if let Some(semi_idx) = rest[..rest.len().min(16)].find(';') {
            let entity = &rest[..=semi_idx];
            if let Some(decoded) = decode_single_entity(entity) {
                out.push_str(&decoded);
                rest = &rest[semi_idx + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);

    let no_em = out.replace('\u{2014}', ", ");
    no_em.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_single_entity(entity: &str) -> Option<String> {
    let lower = entity.to_ascii_lowercase();
    match lower.as_str() {
        "&amp;" => Some("&".to_owned()),
        "&quot;" => Some("\"".to_owned()),
        "&#39;" | "&apos;" => Some("'".to_owned()),
        "&lt;" => Some("<".to_owned()),
        "&gt;" => Some(">".to_owned()),
        "&nbsp;" => Some(" ".to_owned()),
        _ if lower.starts_with("&#x") && lower.ends_with(';') => {
            let hex = &lower[3..lower.len() - 1];
            let code = u32::from_str_radix(hex, 16).ok()?;
            let ch = (32..=0x10ffff)
                .contains(&code)
                .then(|| char::from_u32(code))
                .flatten()
                .unwrap_or(' ');
            Some(ch.to_string())
        }
        _ if lower.starts_with("&#") && lower.ends_with(';') => {
            let dec = &lower[2..lower.len() - 1];
            let code = dec.parse::<u32>().ok()?;
            let ch = (32..=0x10ffff)
                .contains(&code)
                .then(|| char::from_u32(code))
                .flatten()
                .unwrap_or(' ');
            Some(ch.to_string())
        }
        _ => None,
    }
}

fn strip_tags(raw: &str) -> String {
    let mut no_tags = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(open) = rest.find('<') {
        no_tags.push_str(&rest[..open]);
        if let Some(close) = rest[open..].find('>') {
            no_tags.push(' ');
            rest = &rest[open + close + 1..];
        } else {
            no_tags.push_str(&rest[open..]);
            rest = "";
            break;
        }
    }
    no_tags.push_str(rest);
    decode_html_entities(&no_tags)
}

fn find_first_tag_inner<'a>(html: &'a str, tag: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let start = lower.find(&open_pat)?;
    let after_name = lower.as_bytes().get(start + open_pat.len()).copied();
    if !after_name.is_some_and(|b| b == b'>' || b.is_ascii_whitespace()) {
        return None;
    }
    let gt = lower[start..].find('>')? + start + 1;
    let end = lower[gt..].find(&close_pat)? + gt;
    Some(&html[gt..end])
}

fn strip_ignored_blocks(html: &str) -> String {
    let mut s = remove_delimited_ci(html, "<!--", "-->");
    for tag in ["script", "style", "noscript", "svg"] {
        s = remove_tag_blocks(&s, tag);
    }
    s
}

fn remove_delimited_ci(input: &str, start_pat: &str, end_pat: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel_start) = lower[pos..].find(start_pat) {
        let abs_start = pos + rel_start;
        out.push_str(&input[pos..abs_start]);
        out.push(' ');
        let search_from = abs_start + start_pat.len();
        match lower[search_from..].find(end_pat) {
            Some(rel_end) => pos = search_from + rel_end + end_pat.len(),
            None => return out,
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn remove_tag_blocks(input: &str, tag: &str) -> String {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel_start) = lower[pos..].find(&open_pat) {
        let abs_start = pos + rel_start;
        let next_byte = lower.as_bytes().get(abs_start + open_pat.len()).copied();
        let is_tag_open =
            matches!(next_byte, Some(b'>') | Some(b'/')) || next_byte.is_some_and(|b| b.is_ascii_whitespace());
        if !is_tag_open {
            out.push_str(&input[pos..abs_start + open_pat.len()]);
            pos = abs_start + open_pat.len();
            continue;
        }
        out.push_str(&input[pos..abs_start]);
        out.push(' ');
        match lower[abs_start..].find(&close_pat) {
            Some(rel_end) => pos = abs_start + rel_end + close_pat.len(),
            None => return out,
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn extract_meta_map(html: &str) -> HashMap<String, String> {
    let mut meta_map = HashMap::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("<meta") {
        let abs_start = pos + rel;
        let next_b = lower.as_bytes().get(abs_start + 5).copied();
        if !next_b.is_some_and(|b| b.is_ascii_whitespace()) {
            pos = abs_start + 5;
            continue;
        }
        let Some(rel_end) = html[abs_start..].find('>') else {
            break;
        };
        let tag = &html[abs_start..=abs_start + rel_end];
        let attrs = parse_html_attributes(tag);
        let key = attrs
            .get("property")
            .or_else(|| attrs.get("name"))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !key.is_empty()
            && let Some(content) = attrs.get("content")
            && !content.is_empty()
        {
            meta_map.entry(key).or_insert_with(|| decode_html_entities(content));
        }
        pos = abs_start + rel_end + 1;
    }
    meta_map
}

fn parse_html_attributes(tag: &str) -> HashMap<String, String> {
    let mut attrs = HashMap::new();
    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && !is_attr_name_char(bytes[i]) {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && is_attr_name_char(bytes[i]) {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = tag[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote == b'"' || quote == b'\'' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            if i < bytes.len() {
                attrs.insert(name, tag[val_start..i].to_owned());
                i += 1;
            }
        }
    }
    attrs
}

fn is_attr_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-')
}

fn extract_headings(html: &str) -> Vec<String> {
    let mut headings = Vec::new();
    let mut seen = HashSet::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    while headings.len() < 12 && pos < lower.len() {
        let Some(rel) = lower[pos..].find("<h") else {
            break;
        };
        let abs = pos + rel;
        let level_char = lower.as_bytes().get(abs + 2).copied();
        let after_char = lower.as_bytes().get(abs + 3).copied();
        let valid_level = matches!(level_char, Some(b'1' | b'2' | b'3'));
        let valid_sep = matches!(after_char, Some(b'>')) || after_char.is_some_and(|b| b.is_ascii_whitespace());
        if !valid_level || !valid_sep {
            pos = abs + 2;
            continue;
        }
        let Some(gt_rel) = lower[abs..].find('>') else {
            break;
        };
        let content_start = abs + gt_rel + 1;
        let close_tag = format!("</h{}>", level_char.unwrap() as char);
        let Some(close_rel) = lower[content_start..].find(&close_tag) else {
            pos = content_start;
            continue;
        };
        let clean: String = strip_tags(&html[content_start..content_start + close_rel])
            .chars()
            .take(160)
            .collect();
        if !clean.is_empty() && seen.insert(clean.to_ascii_lowercase()) {
            headings.push(clean);
        }
        pos = content_start + close_rel + close_tag.len();
    }
    headings
}

fn detect_tech_clues_from_html(html: &str, visible_text: &str) -> Vec<String> {
    let mut clues = Vec::new();
    let html_lower = html.to_ascii_lowercase();
    let vis_lower = visible_text.to_ascii_lowercase();

    let mut add = |label: &str| {
        if !clues.iter().any(|c| c == label) {
            clues.push(label.to_owned());
        }
    };
    if html.contains("/_next/static") {
        add("Next.js");
    }
    if html.contains("/_astro/") {
        add("Astro");
    }
    if html.contains("/_nuxt/") {
        add("Nuxt");
    }
    if html.contains("wp-content") {
        add("WordPress");
    }
    if html_lower.contains("flutter") {
        add("Flutter");
    }
    if html.contains("manifest.webmanifest") {
        add("PWA");
    }
    if has_ascii_word(&vis_lower, "android") || vis_lower.contains("unduh apk") || has_ext_word(&vis_lower, "apk") {
        add("Android App");
    }
    if vis_lower.contains("github releases") {
        add("GitHub Releases");
    }
    if has_ascii_word(&vis_lower, "qris") {
        add("QRIS Payment");
    }
    clues
}

fn has_ascii_word(text_lower: &str, word: &str) -> bool {
    let bytes = text_lower.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = text_lower[start..].find(word) {
        let abs = start + rel;
        let before_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let after_idx = abs + word.len();
        let after_ok = after_idx >= bytes.len() || !bytes[after_idx].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn has_ext_word(text_lower: &str, ext: &str) -> bool {
    let pat = format!(".{ext}");
    let bytes = text_lower.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = text_lower[start..].find(&pat) {
        let after = start + rel + pat.len();
        if after >= bytes.len() || !bytes[after].is_ascii_alphanumeric() {
            return true;
        }
        start += rel + 1;
    }
    false
}

fn score_subpage_path(pathname: &str) -> i32 {
    let lower = pathname.to_ascii_lowercase();
    let matches_prefix = |prefixes: &[&str]| -> bool {
        prefixes.iter().any(|p| {
            let p_slash = format!("/{p}");
            lower == p_slash || lower.starts_with(&format!("{p_slash}/"))
        })
    };
    if matches_prefix(&["fitur", "features"]) {
        100
    } else if matches_prefix(&["harga", "pricing"]) {
        95
    } else if matches_prefix(&["download", "demo"]) {
        90
    } else if matches_prefix(&["produk", "products"]) {
        85
    } else if matches_prefix(&["galeri", "gallery"]) {
        80
    } else if matches_prefix(&["panduan", "guide"]) {
        70
    } else if matches_prefix(&["tentang", "about"]) {
        60
    } else {
        10
    }
}

fn extract_internal_subpages(html: &str, base_url: &str) -> Vec<String> {
    let Some(base) = ParsedUrl::parse(base_url) else {
        return Vec::new();
    };
    let origin = base.origin();
    let mut discovered: Vec<(String, i32, usize)> = Vec::new();
    let mut seen_paths = HashSet::new();

    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    let mut order = 0usize;
    while let Some(rel) = lower[pos..].find("href") {
        let abs = pos + rel;
        let before_ok = abs == 0 || lower.as_bytes()[abs - 1].is_ascii_whitespace();
        let mut cursor = abs + 4;
        while cursor < html.len() && html.as_bytes()[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if !before_ok || html.as_bytes().get(cursor).copied() != Some(b'=') {
            pos = abs + 4;
            continue;
        }
        cursor += 1;
        while cursor < html.len() && html.as_bytes()[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let quote = html.as_bytes().get(cursor).copied();
        if quote != Some(b'"') && quote != Some(b'\'') {
            pos = cursor;
            continue;
        }
        cursor += 1;
        let quote = quote.unwrap();
        let Some(end_rel) = html[cursor..].find(quote as char) else {
            break;
        };
        let raw_href = html[cursor..cursor + end_rel].trim();
        pos = cursor + end_rel + 1;

        if raw_href.is_empty()
            || raw_href.starts_with('#')
            || raw_href.to_ascii_lowercase().starts_with("mailto:")
            || raw_href.to_ascii_lowercase().starts_with("tel:")
            || raw_href.to_ascii_lowercase().starts_with("javascript:")
        {
            continue;
        }
        let Some(resolved) = base.resolve_relative(raw_href) else {
            continue;
        };
        if resolved.scheme != "https" || resolved.origin() != origin {
            continue;
        }
        let clean_path = resolved.path.trim_end_matches('/');
        let clean_path = if clean_path.is_empty() { "/" } else { clean_path };
        if clean_path == "/" || !seen_paths.insert(clean_path.to_owned()) {
            continue;
        }
        let path_lower = clean_path.to_ascii_lowercase();
        if EXCLUDED_SUBPAGE_PREFIXES.iter().any(|p| path_lower.starts_with(p)) {
            continue;
        }
        if EXCLUDED_SUBPAGE_EXTS.iter().any(|ext| path_lower.ends_with(ext)) {
            continue;
        }

        discovered.push((
            format!("{}{}", resolved.origin(), clean_path),
            score_subpage_path(clean_path),
            order,
        ));
        order += 1;
    }

    discovered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    discovered.into_iter().take(2).map(|(url, _, _)| url).collect()
}

/// Checks lowercase kebab-case slugs (`^[a-z0-9]+(?:-[a-z0-9]+)*$`).
pub fn is_kebab_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .split('-')
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// Validates PNG, JPEG, or WEBP magic bytes within `[4096..=8MB]`, matching `detectSafeRasterMime`.
pub fn detect_safe_raster_mime(bytes: &[u8]) -> Option<SafeRasterMime> {
    if bytes.len() < MIN_IMAGE_BYTES || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some(SafeRasterMime::Png);
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(SafeRasterMime::Jpeg);
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some(SafeRasterMime::Webp);
    }
    None
}

/// Percent-encodes UTF-8 strings the way JavaScript `encodeURIComponent` does.
pub fn encode_uri_component(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

/// Resolves the public HTTPS API origin (`services/public-origin.ts`).
pub fn resolve_public_origin(request: &Request) -> String {
    let config = laravel::config();
    let cfg = config.section::<Portfolio>();
    if let Some(base) = cfg
        .public_api_base_url
        .as_deref()
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
    {
        return base.to_owned();
    }

    let host = request
        .header("x-forwarded-host")
        .or_else(|| request.header("host"))
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(host) = host {
        let raw_proto = request
            .header("x-forwarded-proto")
            .and_then(|v| v.split(',').next())
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let is_local = host.starts_with("localhost") || host.starts_with("127.0.0.1") || host.starts_with("[::1]");
        let proto = match raw_proto.as_str() {
            "http" => "http",
            "https" => "https",
            _ if is_local => "http",
            _ => "https",
        };
        return format!("{proto}://{host}");
    }

    String::new()
}

/// Captures a desktop or mobile screenshot for a validated public URL via Cloudflare, mShots, and Microlink fallbacks.
pub async fn capture_demo_variant(url: &str, variant: DemoCaptureVariant) -> CaptureVariantResult {
    let mut failure_reasons = Vec::new();
    let (cf_account_id, cf_token) = {
        let config = laravel::config();
        let cfg = config.section::<Portfolio>();
        (
            cfg.cloudflare_account_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            cfg.cloudflare_browser_token
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        )
    };

    if let (Some(account_id), Some(token)) = (cf_account_id, cf_token) {
        match try_cloudflare_screenshot(url, variant, &account_id, &token).await {
            res @ CaptureVariantResult::Ok { .. } => return res,
            CaptureVariantResult::Err { reason } => failure_reasons.push(reason),
        }
    }

    match try_mshots_screenshot(url, variant).await {
        res @ CaptureVariantResult::Ok { .. } => return res,
        CaptureVariantResult::Err { reason } => failure_reasons.push(reason),
    }

    match try_microlink_screenshot(url, variant).await {
        res @ CaptureVariantResult::Ok { .. } => return res,
        CaptureVariantResult::Err { reason } => failure_reasons.push(reason),
    }

    CaptureVariantResult::Err {
        reason: if failure_reasons.is_empty() {
            "Tidak ada layanan screenshot live yang berhasil.".to_owned()
        } else {
            failure_reasons.join(" | ")
        },
    }
}

fn variant_dims(variant: DemoCaptureVariant) -> (u32, u32, u32, u32) {
    match variant {
        DemoCaptureVariant::Desktop => (1440, 900, 1440, 900),
        DemoCaptureVariant::Mobile => (390, 844, 480, 960),
    }
}

fn read_bounded_image_bytes(response: &client::Response) -> Option<Vec<u8>> {
    if let Some(len_str) = response.header("content-length")
        && let Ok(parsed_len) = len_str.trim().parse::<usize>()
        && parsed_len > MAX_IMAGE_BYTES
    {
        return None;
    }
    let bytes = response.bytes();
    if bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    Some(bytes.to_vec())
}

async fn try_cloudflare_screenshot(
    url: &str,
    variant: DemoCaptureVariant,
    account_id: &str,
    token: &str,
) -> CaptureVariantResult {
    let (width, height, _, _) = variant_dims(variant);
    let endpoint = format!(
        "https://api.cloudflare.com/client/v4/accounts/{}/browser-rendering/screenshot",
        encode_uri_component(account_id)
    );

    let res = match client::post(&endpoint)
        .timeout(15.seconds())
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .configure_transport(|t| t.redirect(Policy::none()))
        .json(json!({
            "url": url,
            "viewport": { "width": width, "height": height },
            "gotoOptions": { "waitUntil": "networkidle2", "timeout": 14000 },
            "screenshotOptions": { "type": "jpeg", "quality": 88 }
        }))
        .await
    {
        Ok(res) => res,
        Err(err) => {
            return CaptureVariantResult::Err {
                reason: err.to_string(),
            };
        }
    };

    if !res.successful() {
        return CaptureVariantResult::Err {
            reason: format!("Cloudflare Browser Rendering HTTP {}", res.status().as_u16()),
        };
    }
    let Some(bytes) = read_bounded_image_bytes(&res) else {
        return CaptureVariantResult::Err {
            reason: "Ukuran gambar Cloudflare melebihi batas.".to_owned(),
        };
    };
    let Some(mime) = detect_safe_raster_mime(&bytes) else {
        return CaptureVariantResult::Err {
            reason: "Format file Cloudflare bukan gambar raster yang valid.".to_owned(),
        };
    };
    CaptureVariantResult::Ok {
        bytes,
        mime,
        provider: DemoCaptureProvider::Cloudflare,
    }
}

async fn try_mshots_screenshot(url: &str, variant: DemoCaptureVariant) -> CaptureVariantResult {
    let (width, height, mshots_w, mshots_h) = variant_dims(variant);
    let mshots_url = format!(
        "https://s0.wp.com/mshots/v1/{}?w={mshots_w}&h={mshots_h}&vpw={width}&vph={height}",
        encode_uri_component(url)
    );
    let sleeper = laravel::resolve::<CaptureSleeper>()
        .await
        .unwrap_or_else(|_| Arc::new(CaptureSleeper::system()).into());

    let deadline_ms = laravel::now().timestamp().as_millisecond() + 15_000;
    let mut last_reason = "mShots belum mengembalikan screenshot.".to_owned();

    for attempt in 0..5 {
        let remaining = deadline_ms - laravel::now().timestamp().as_millisecond();
        if remaining <= 500 {
            break;
        }
        let timeout_ms = remaining.min(8_000);
        match client::get(&mshots_url)
            .timeout(timeout_ms.milliseconds())
            .header("accept", "image/jpeg,image/png,image/webp,*/*")
            .configure_transport(|t| t.redirect(Policy::none()))
            .await
        {
            Ok(res) => {
                let status = res.status().as_u16();
                if status == 307 || status == 302 {
                    last_reason = "mShots masih memproses antrean render URL demo.".to_owned();
                } else if status == 200 {
                    let content_type = res.header("content-type").unwrap_or("").to_ascii_lowercase();
                    if content_type.starts_with("image/") {
                        if let Some(bytes) = read_bounded_image_bytes(&res) {
                            if let Some(mime) = detect_safe_raster_mime(&bytes) {
                                return CaptureVariantResult::Ok {
                                    bytes,
                                    mime,
                                    provider: DemoCaptureProvider::Mshots,
                                };
                            }
                            last_reason = "Hasil gambar mShots terlalu kecil atau bukan WEBP/PNG/JPG.".to_owned();
                        } else {
                            last_reason = "Ukuran screenshot mShots melebihi batas.".to_owned();
                        }
                    } else {
                        let ct_label = if content_type.is_empty() {
                            "kosong"
                        } else {
                            content_type.as_str()
                        };
                        last_reason = format!("mShots mengembalikan tipe konten tidak valid ({ct_label}).");
                    }
                } else {
                    last_reason = format!("mShots mengembalikan HTTP {status}.");
                }
            }
            Err(err) => {
                last_reason = err.to_string();
            }
        }

        if attempt < 4 && deadline_ms - laravel::now().timestamp().as_millisecond() > 2200 {
            sleeper.sleep_ms(2000).await;
        }
    }

    CaptureVariantResult::Err { reason: last_reason }
}

async fn try_microlink_screenshot(url: &str, variant: DemoCaptureVariant) -> CaptureVariantResult {
    let (width, height, _, _) = variant_dims(variant);
    let endpoint = format!(
        "https://api.microlink.io/?url={}&screenshot=true&meta=false&viewport.width={width}&viewport.height={height}",
        encode_uri_component(url)
    );

    let res = match client::get(&endpoint)
        .timeout(10.seconds())
        .header("accept", "application/json")
        .configure_transport(|t| t.redirect(Policy::none()))
        .await
    {
        Ok(res) => res,
        Err(err) => {
            return CaptureVariantResult::Err {
                reason: err.to_string(),
            };
        }
    };

    if !res.successful() {
        return CaptureVariantResult::Err {
            reason: format!("Microlink mengembalikan HTTP {}.", res.status().as_u16()),
        };
    }

    let payload: Value = res.json().unwrap_or(Value::Null);
    let screenshot_url = payload
        .get("data")
        .and_then(|d| d.get("screenshot"))
        .and_then(|s| s.get("url"))
        .and_then(Value::as_str);
    if payload.get("status").and_then(Value::as_str) != Some("success") {
        return CaptureVariantResult::Err {
            reason: "Microlink tidak mengembalikan URL screenshot yang valid.".to_owned(),
        };
    }
    let Some(raw_screenshot_url) = screenshot_url else {
        return CaptureVariantResult::Err {
            reason: "Microlink tidak mengembalikan URL screenshot yang valid.".to_owned(),
        };
    };
    let validated_screenshot = match validate_public_capture_url(raw_screenshot_url).await {
        Ok(v) => v,
        Err(_) => {
            return CaptureVariantResult::Err {
                reason: "URL screenshot Microlink tidak valid atau tidak aman.".to_owned(),
            };
        }
    };

    let img_res = match client::get(&validated_screenshot.url)
        .timeout(10.seconds())
        .configure_transport(|t| t.redirect(Policy::none()))
        .await
    {
        Ok(r) => r,
        Err(err) => {
            return CaptureVariantResult::Err {
                reason: err.to_string(),
            };
        }
    };

    if !img_res.successful() {
        return CaptureVariantResult::Err {
            reason: format!("Unduhan gambar Microlink gagal (HTTP {}).", img_res.status().as_u16()),
        };
    }
    let Some(bytes) = read_bounded_image_bytes(&img_res) else {
        return CaptureVariantResult::Err {
            reason: "Ukuran gambar Microlink melebihi batas.".to_owned(),
        };
    };
    let Some(mime) = detect_safe_raster_mime(&bytes) else {
        return CaptureVariantResult::Err {
            reason: "Format gambar Microlink bukan WEBP/PNG/JPG yang valid.".to_owned(),
        };
    };
    CaptureVariantResult::Ok {
        bytes,
        mime,
        provider: DemoCaptureProvider::Microlink,
    }
}

/// Downloads an `og:image` / remote raster asset with strict SSRF checks on up to 2 redirects (`fetchSafeRemoteImage`).
pub async fn fetch_safe_remote_image(raw_image_url: &str) -> CaptureVariantResult {
    let mut current_url = raw_image_url.trim().to_owned();
    for hop in 0..=2 {
        let validated = match validate_public_capture_url(&current_url).await {
            Ok(v) => v,
            Err(reason) => return CaptureVariantResult::Err { reason },
        };

        let res = match client::get(&validated.url)
            .timeout(8.seconds())
            .header("accept", "image/webp,image/png,image/jpeg,image/*;q=0.8")
            .configure_transport(|t| t.redirect(Policy::none()))
            .await
        {
            Ok(r) => r,
            Err(err) => {
                return CaptureVariantResult::Err {
                    reason: err.to_string(),
                };
            }
        };

        let status = res.status().as_u16();
        if (300..400).contains(&status) {
            let Some(location) = res.header("location") else {
                return CaptureVariantResult::Err {
                    reason: "Terlalu banyak pengalihan saat mengunduh gambar situs.".to_owned(),
                };
            };
            if hop == 2 {
                return CaptureVariantResult::Err {
                    reason: "Terlalu banyak pengalihan saat mengunduh gambar situs.".to_owned(),
                };
            }
            let Some(next) = ParsedUrl::parse(&validated.url).and_then(|base| base.resolve_relative(location)) else {
                return CaptureVariantResult::Err {
                    reason: "URL pengalihan gambar situs tidak valid.".to_owned(),
                };
            };
            current_url = next.to_normalized_string();
            continue;
        }

        if status != 200 {
            return CaptureVariantResult::Err {
                reason: format!("Gambar situs mengembalikan HTTP {status}."),
            };
        }
        let Some(bytes) = read_bounded_image_bytes(&res) else {
            return CaptureVariantResult::Err {
                reason: "Ukuran gambar situs melebihi batas 8 MB.".to_owned(),
            };
        };
        let Some(mime) = detect_safe_raster_mime(&bytes) else {
            return CaptureVariantResult::Err {
                reason: "Format gambar situs bukan PNG/JPEG/WEBP minimal 4 KB.".to_owned(),
            };
        };
        return CaptureVariantResult::Ok {
            bytes,
            mime,
            provider: DemoCaptureProvider::OgImage,
        };
    }

    CaptureVariantResult::Err {
        reason: "Gagal mengambil gambar situs.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_ip_and_capture_ssrf_checks_match_node() {
        let public_resolver = PublicDnsResolver::from_fn(|_| Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]));
        assert!(validate_public_capture_url_with("https://ekalliptus.com/demo", &public_resolver).is_ok());
        assert!(validate_public_capture_url_with("http://ekalliptus.com", &public_resolver).is_err());
        assert!(validate_public_capture_url_with("https://127.0.0.1/test", &public_resolver).is_err());
        assert!(validate_public_capture_url_with("https://localhost/test", &public_resolver).is_err());
        assert!(validate_public_capture_url_with("https://api.microlink.io/", &public_resolver).is_err());

        let private_dns = PublicDnsResolver::from_fn(|_| Ok(vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 8))]));
        assert!(validate_public_capture_url_with("https://internal.example.com", &private_dns).is_err());

        assert!(is_private_or_reserved_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(is_private_or_reserved_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_private_or_reserved_ip("100.64.0.1".parse().unwrap()));
        assert!(!is_private_or_reserved_ip("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn extracts_public_urls_and_ignores_source_file_extensions() {
        assert_eq!(
            extract_public_url_from_text("Lihat demo http://saver.ekalliptus.com/fitur!"),
            Some("https://saver.ekalliptus.com/fitur".to_owned())
        );
        assert_eq!(
            extract_public_url_from_text("Web toko my.ekalliptus.com dan index.ts"),
            Some("https://my.ekalliptus.com/".to_owned())
        );
        assert_eq!(
            extract_public_url_from_text("Cuma file package.json and localhost"),
            None
        );
    }

    #[test]
    fn slugifies_titles_cleanly() {
        assert_eq!(slugify_portfolio_title("POS & App Retail!"), "pos-app-retail");
        assert_eq!(slugify_portfolio_title("  ---Hello World--- "), "hello-world");
    }

    #[test]
    fn extracts_webpage_context_metadata_clues_and_subpages() {
        let html = r#"
        <html>
          <head>
            <title>EL-Saver &#39;Pro&#39; &amp; Fast</title>
            <meta name="description" content="Unduh video &#x2014; mudah" />
            <meta name="keywords" content="video,android" />
            <meta property="og:image" content="/og.png" />
            <link rel="manifest" href="/manifest.webmanifest" />
          </head>
          <body>
            <script src="/_next/static/chunk.js"></script>
            <h1>Simpan Video</h1>
            <h2>Bayar QRIS Sekali</h2>
            <a href="/privacy">Privacy</a>
            <a href="/fitur">Fitur</a>
            <a href="/harga">Harga</a>
            <p>Unduh APK via GitHub Releases untuk Android.</p>
          </body>
        </html>
        "#;
        let ctx = extract_webpage_context(html, "https://saver.ekalliptus.com/", "saver.ekalliptus.com");
        assert_eq!(ctx.title, "EL-Saver 'Pro' & Fast");
        assert_eq!(ctx.description, "Unduh video , mudah");
        assert_eq!(ctx.og_image_url.as_deref(), Some("https://saver.ekalliptus.com/og.png"));
        assert_eq!(ctx.headings, vec!["Simpan Video", "Bayar QRIS Sekali"]);
        assert_eq!(
            ctx.subpage_urls,
            vec![
                "https://saver.ekalliptus.com/fitur",
                "https://saver.ekalliptus.com/harga"
            ]
        );
        assert!(ctx.detected_tech_clues.contains(&"Next.js".to_owned()));
        assert!(ctx.detected_tech_clues.contains(&"PWA".to_owned()));
        assert!(ctx.detected_tech_clues.contains(&"Android App".to_owned()));
        assert!(ctx.detected_tech_clues.contains(&"GitHub Releases".to_owned()));
        assert!(ctx.detected_tech_clues.contains(&"QRIS Payment".to_owned()));
    }

    #[test]
    fn validates_raster_mimes_uri_encoding_and_kebab_slugs() {
        let mut png = vec![0u8; 4200];
        png[..8].copy_from_slice(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(detect_safe_raster_mime(&png), Some(SafeRasterMime::Png));

        let mut jpg = vec![0u8; 4200];
        jpg[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
        assert_eq!(detect_safe_raster_mime(&jpg), Some(SafeRasterMime::Jpeg));

        let mut webp = vec![0u8; 4200];
        webp[..4].copy_from_slice(b"RIFF");
        webp[8..12].copy_from_slice(b"WEBP");
        assert_eq!(detect_safe_raster_mime(&webp), Some(SafeRasterMime::Webp));

        let tiny = vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
        assert_eq!(detect_safe_raster_mime(&tiny), None);
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".repeat(120);
        assert_eq!(detect_safe_raster_mime(&svg), None);

        assert_eq!(
            encode_uri_component("https://ekalliptus.com/a b?x=1"),
            "https%3A%2F%2Fekalliptus.com%2Fa%20b%3Fx%3D1"
        );
        assert!(is_kebab_slug("pos-kasir-v2"));
        assert!(!is_kebab_slug("Pos-Kasir"));
        assert!(!is_kebab_slug("bad--slug"));
    }
}
