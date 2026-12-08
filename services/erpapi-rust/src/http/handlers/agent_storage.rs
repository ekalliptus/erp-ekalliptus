use laravel::http::{Request, client};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::ToSpan;
use serde_json::{Map, Value, json};

use crate::config::services::Storage;
use crate::http::handlers::print_jobs::parse_required_string;
use crate::models::PrintDevice;

const DOWNLOAD_TTL_SECONDS: i64 = 600;
const SIGNAL_TTL_SECONDS: i64 = 43_200;
const SIGNAL_OBJECT_KEY: &str = "print-signals/wakeup.json";
const MAX_PRINT_FILE_BYTES: i64 = 26_214_400;
const PRINT_EXTENSIONS: [&str; 22] = [
    ".pdf",
    ".png",
    ".jpg",
    ".jpeg",
    ".webp",
    ".bmp",
    ".gif",
    ".tif",
    ".tiff",
    ".docx",
    ".doc",
    ".xlsx",
    ".xls",
    ".pptx",
    ".ppt",
    ".odt",
    ".ods",
    ".odp",
    ".txt",
    ".md",
    ".markdown",
    ".csv",
];
const BLOCKED_PRINT_EXTENSIONS: [&str; 6] = [".html", ".htm", ".xhtml", ".mhtml", ".svg", ".svgz"];
const BLOCKED_PRINT_MIMES: [&str; 3] = ["text/html", "application/xhtml+xml", "image/svg+xml"];
const INTERNAL_HOSTS: [&str; 3] = ["supabase-envoy", "127.0.0.1", "localhost"];

/// `POST /api/print-agent/jobs/presign-upload`: an upload URL for a file the bridge is about to print.
pub async fn presign_upload(
    Authenticated(_device): Authenticated<PrintDevice>,
    request: Request,
) -> laravel::Result<Response> {
    let body: Value = serde_json::from_slice(request.content().map_or(&[][..], |body| body)).unwrap_or(Value::Null);
    let Some(object) = body.as_object() else {
        return Ok(invalid(
            json!({ "formErrors": ["Expected an object"], "fieldErrors": {} }),
        ));
    };

    let mut field_errors = Map::new();
    let filename = parse_required_string(object, "filename", 1, 180, &mut field_errors);
    let content_type = parse_required_string(object, "content_type", 3, 120, &mut field_errors);
    if let Some(size) = object.get("file_size_bytes") {
        let valid = size
            .as_i64()
            .or_else(|| size.as_str().and_then(|text| text.trim().parse().ok()))
            .is_some_and(|size| size > 0 && size <= MAX_PRINT_FILE_BYTES);
        if !valid {
            field_errors.insert(
                "file_size_bytes".into(),
                json!([format!("Expected a whole number from 1 to {MAX_PRINT_FILE_BYTES}")]),
            );
        }
    }
    if !field_errors.is_empty() {
        return Ok(invalid(json!({ "formErrors": [], "fieldErrors": field_errors })));
    }
    let (filename, content_type) = (filename.expect("validated"), content_type.expect("validated"));

    let lower_name = filename.to_ascii_lowercase();
    let lower_mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if BLOCKED_PRINT_EXTENSIONS.iter().any(|ext| lower_name.ends_with(ext))
        || BLOCKED_PRINT_MIMES.contains(&lower_mime.as_str())
    {
        return Ok(invalid(
            "Format HTML dan SVG dinonaktifkan demi keamanan. Gunakan PDF atau gambar PNG/JPG.".into(),
        ));
    }

    let printable = PRINT_EXTENSIONS.iter().any(|extension| lower_name.ends_with(extension))
        || lower_mime.starts_with("image/")
        || lower_mime == "application/pdf";
    if !printable {
        return Ok(invalid(
            format!("Ekstensi atau tipe file \"{filename}\" tidak didukung untuk cetak.").into(),
        ));
    }

    let storage = StorageApi::configured()?;
    let object_key = format!(
        "print-jobs/{}/{}-{}",
        laravel::now().format("%Y/%m"),
        laravel::str::uuid(),
        sanitize_filename(&filename)
    );
    let upload_url = storage.signed_url("upload/sign", &object_key, json!({}), true).await?;

    Ok(Json(json!({ "object_key": object_key, "upload_url": upload_url, "expires_in": 900 })).into_response())
}

/// A URL the bridge may download a claimed job's file from, valid for ten minutes.
pub(super) async fn download(key: &str) -> laravel::Result<String> {
    let storage = StorageApi::configured()?;
    storage
        .signed_url("sign", key, json!({ "expiresIn": DOWNLOAD_TTL_SECONDS }), false)
        .await
}

/// The bytes of a stored object, read with the service role the way `downloadObjectBytes` does in Node.
pub(crate) async fn download_bytes(key: &str) -> laravel::Result<Vec<u8>> {
    let storage = StorageApi::configured()?;
    let url = storage.object_url("authenticated", key)?;
    let response = client::get(url)
        .timeout(30.seconds())
        .headers(storage.headers())
        .ensure_successful()
        .await?;
    Ok(response.bytes().to_vec())
}

/// A presigned download URL for a stored object, or `None` when the key is empty, storage is unconfigured, or signing fails.
pub(crate) async fn sign_download_optional(key: Option<&str>, expires_in: i64) -> Option<String> {
    let key = key.filter(|key| !key.is_empty())?;
    let storage = StorageApi::configured().ok()?;
    storage
        .signed_url("sign", key, json!({ "expiresIn": expires_in }), false)
        .await
        .ok()
}

/// Returns a presigned upload URL for a stored object.
pub(crate) async fn sign_upload(key: &str) -> laravel::Result<String> {
    let storage = StorageApi::configured()?;
    storage.signed_url("upload/sign", key, json!({}), true).await
}

/// Uploads raw bytes to Supabase Storage (with upsert).
pub(crate) async fn upload_object(key: &str, bytes: Vec<u8>, content_type: &str) -> laravel::Result<()> {
    let storage = StorageApi::configured()?;
    storage.upload_object(key, bytes, content_type).await
}

/// Returns a presigned public download URL for a stored object.
pub(crate) async fn sign_download(key: &str, expires_in: i64) -> laravel::Result<String> {
    sign_download_with_filename(key, expires_in, None).await
}

/// Returns a presigned public download URL with an optional `download` attachment filename override.
pub(crate) async fn sign_download_with_filename(
    key: &str,
    expires_in: i64,
    filename: Option<&str>,
) -> laravel::Result<String> {
    let storage = StorageApi::configured()?;
    storage
        .signed_url_with_download("sign", key, json!({ "expiresIn": expires_in }), false, filename)
        .await
}

/// Removes one object from the bucket. A missing object counts as removed.
pub(crate) async fn delete_object(key: &str) -> laravel::Result<()> {
    if !super::storage::is_safe_object_key(key) {
        return Err(laravel::Error::msg("Invalid storage object key."));
    }
    let storage = StorageApi::configured()?;
    let response = client::delete(format!("{}/storage/v1/object/{}", storage.internal, storage.bucket))
        .timeout(10.seconds())
        .headers(storage.headers())
        .header("content-type", "application/json")
        .json(json!({ "prefixes": [key] }))
        .await?;
    if response.status() == 404 {
        return Ok(());
    }
    response.ensure_successful()?;
    Ok(())
}

/// Best-effort deletion that ignores unconfigured storage or transport errors.
pub(crate) async fn delete_object_optional(key: &str) {
    if let Err(error) = delete_object(key).await {
        tracing::warn!(%key, %error, "[storage] Gagal menghapus objek storage");
    }
}

/// Updates the shared wakeup signal object for the print bridge, ignoring storage errors.
pub(crate) async fn touch_print_signal(reason: &str, device_id: Option<Uuid>) {
    let Ok(storage) = StorageApi::configured() else {
        return;
    };
    let Ok(url) = storage.object_url("", SIGNAL_OBJECT_KEY) else {
        return;
    };
    let now = laravel::now().timestamp();
    let result = client::post(url)
        .timeout(10.seconds())
        .headers(storage.headers())
        .header("content-type", "application/json")
        .header("x-upsert", "true")
        .json(json!({
            "seq": format!("{}-{}", now.as_millisecond(), laravel::str::uuid()),
            "reason": reason,
            "device_id": device_id,
            "updated_at": format!("{now:.3}"),
        }))
        .ensure_successful()
        .await;
    if let Err(error) = result {
        tracing::warn!(%reason, %error, "[print-signal] Gagal memperbarui sinyal S3");
    }
}

/// Uploads raw bytes to Supabase Storage (with upsert) and returns a presigned public download URL.
pub(crate) async fn upload_and_sign_download(
    key: &str,
    bytes: Vec<u8>,
    content_type: &str,
    expires_in: i64,
) -> laravel::Result<String> {
    let storage = StorageApi::configured()?;
    storage.upload_object(key, bytes, content_type).await?;
    storage
        .signed_url("sign", key, json!({ "expiresIn": expires_in }), false)
        .await
}

/// The URL the bridge polls to be woken early, or `None` when storage can't provide one.
pub(super) async fn signal() -> Option<Value> {
    let Ok(storage) = StorageApi::configured() else {
        return None;
    };
    let signal = async {
        let auth_url = storage.object_url("authenticated", SIGNAL_OBJECT_KEY)?;
        let exists = client::head(auth_url)
            .timeout(8.seconds())
            .headers(storage.headers())
            .await?
            .successful();
        if !exists {
            let now = laravel::now().timestamp();
            let post_url = storage.object_url("", SIGNAL_OBJECT_KEY)?;
            client::post(post_url)
                .timeout(30.seconds())
                .headers(storage.headers())
                .header("content-type", "application/json")
                .header("x-upsert", "true")
                .json(json!({
                    "seq": format!("{}-{}", now.as_millisecond(), laravel::str::uuid()),
                    "reason": "init",
                    "device_id": null,
                    "updated_at": format!("{now:.3}"),
                }))
                .ensure_successful()
                .await?;
        }

        let url = storage
            .signed_url(
                "sign",
                SIGNAL_OBJECT_KEY,
                json!({ "expiresIn": SIGNAL_TTL_SECONDS }),
                false,
            )
            .await?;
        let expires_at = laravel::now().plus(SIGNAL_TTL_SECONDS.seconds()).timestamp();
        Ok::<_, laravel::Error>(json!({ "url": url, "expires_at": format!("{expires_at:.3}") }))
    }
    .await;

    signal
        .map_err(|error| tracing::warn!(%error, "[print-signal] Gagal membuat presigned URL sinyal"))
        .ok()
}

/// Supabase Storage as the Node.js service reaches it: calls go to the internal URL, signed URLs come back on the public one.
pub(crate) struct StorageApi {
    pub(crate) internal: String,
    public: String,
    key: String,
    pub(crate) bucket: String,
}

impl StorageApi {
    pub(crate) fn configured() -> laravel::Result<Self> {
        let config = laravel::config();
        let storage = config.section::<Storage>();
        let url = |value: &Option<String>| {
            value
                .as_deref()
                .map(|value| value.trim().trim_end_matches('/'))
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };

        let internal = url(&storage.internal_url).or_else(|| url(&storage.public_url));
        let public = url(&storage.public_url).or_else(|| url(&storage.internal_url));
        let key = storage
            .service_role_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_owned);

        match (internal, public) {
            (Some(internal), Some(public)) => {
                let Some(key) = key else {
                    return Err(laravel::Error::msg(
                        "SUPABASE_SERVICE_ROLE_KEY is required for storage.",
                    ));
                };
                Ok(Self {
                    internal,
                    public,
                    key,
                    bucket: storage.bucket.clone(),
                })
            }
            _ => Err(laravel::Error::msg(
                "SUPABASE_INTERNAL_URL or SUPABASE_PUBLIC_URL is required for storage.",
            )),
        }
    }

    pub(crate) fn headers(&self) -> [(&'static str, String); 2] {
        [
            ("apikey", self.key.clone()),
            ("authorization", format!("Bearer {}", self.key)),
        ]
    }

    fn object_url(&self, prefix: &str, key: &str) -> laravel::Result<String> {
        if !super::storage::is_safe_object_key(key) {
            return Err(laravel::Error::msg("Invalid storage object key."));
        }
        let prefix = if prefix.is_empty() {
            String::new()
        } else {
            format!("/{prefix}")
        };
        let key: Vec<String> = key
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(encode_segment)
            .collect();
        Ok(format!(
            "{}/storage/v1/object{}/{}/{}",
            self.internal,
            prefix,
            self.bucket,
            key.join("/")
        ))
    }

    async fn upload_object(&self, key: &str, bytes: Vec<u8>, content_type: &str) -> laravel::Result<()> {
        let url = self.object_url("", key)?;
        client::post(url)
            .timeout(30.seconds())
            .headers(self.headers())
            .header("x-upsert", "true")
            .body(bytes, content_type)
            .ensure_successful()
            .await?;
        Ok(())
    }

    async fn signed_url(&self, kind: &str, key: &str, body: Value, upsert: bool) -> laravel::Result<String> {
        self.signed_url_with_download(kind, key, body, upsert, None).await
    }

    async fn signed_url_with_download(
        &self,
        kind: &str,
        key: &str,
        body: Value,
        upsert: bool,
        download_filename: Option<&str>,
    ) -> laravel::Result<String> {
        let url = self.object_url(kind, key)?;
        let mut request = client::post(url).timeout(10.seconds());
        for (name, value) in self.headers() {
            request = request.header(name, value);
        }
        if upsert {
            request = request.header("x-upsert", "true");
        }

        let response = request.json(body).ensure_successful().await?;
        let data: Value = response.json()?;
        let raw = ["url", "signedURL", "signedUrl"]
            .iter()
            .find_map(|field| data[field].as_str())
            .filter(|raw| !raw.is_empty())
            .ok_or_else(|| laravel::Error::msg("Respons signed URL dari Supabase Storage kosong."))?;

        Ok(normalize_signed_url(raw, &self.public, download_filename))
    }
}

/// Rewrites a signed URL Supabase issued for an internal or relative address into a public HTTPS one.
fn normalize_signed_url(raw: &str, public: &str, download_filename: Option<&str>) -> String {
    let (mut origin, mut path) = match raw.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, tail) = rest.split_once('/').unwrap_or((rest, ""));
            (format!("{scheme}://{authority}"), format!("/{tail}"))
        }
        None => (
            public.to_owned(),
            if raw.starts_with('/') {
                raw.to_owned()
            } else {
                format!("/{raw}")
            },
        ),
    };

    let authority = origin.trim_start_matches("http://").trim_start_matches("https://");
    if INTERNAL_HOSTS.contains(&authority.split(':').next().unwrap_or(authority)) {
        origin = public.to_owned();
    }
    let needs_prefix = path.starts_with("/object/") || (!raw.contains("://") && !path.starts_with("/storage/v1/"));
    if needs_prefix {
        path = format!("/storage/v1{path}");
    }

    let base_url = format!("{origin}{path}");
    let Some(cleaned) = download_filename
        .map(|name| name.replace('"', ""))
        .filter(|name| !name.is_empty())
    else {
        return base_url;
    };

    let (without_frag, fragment) = match base_url.split_once('#') {
        Some((left, frag)) => (left, Some(frag)),
        None => (base_url.as_str(), None),
    };
    let (path_only, existing_query) = match without_frag.split_once('?') {
        Some((left, query)) => (left, Some(query)),
        None => (without_frag, None),
    };

    let mut params: Vec<String> = existing_query
        .into_iter()
        .flat_map(|query| query.split('&'))
        .filter(|pair| !pair.is_empty() && *pair != "download" && !pair.starts_with("download="))
        .map(str::to_owned)
        .collect();
    params.push(format!("download={}", encode_segment(&cleaned)));

    let mut out = format!("{path_only}?{}", params.join("&"));
    if let Some(frag) = fragment {
        out.push('#');
        out.push_str(frag);
    }
    out
}

fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn sanitize_filename(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || "._-".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let mut cleaned = String::with_capacity(mapped.len());
    for ch in mapped.chars() {
        if ch != '_' || !cleaned.ends_with('_') {
            cleaned.push(ch);
        }
    }
    let cleaned: String = cleaned.chars().take(96).collect();
    if cleaned.is_empty() {
        "document.pdf".to_owned()
    } else {
        cleaned
    }
}

fn invalid(error: Value) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::normalize_signed_url;

    #[test]
    fn normalizes_signed_url_and_appends_download_filename() {
        let public = "https://supabase.example.test";
        assert_eq!(
            normalize_signed_url(
                "/object/sign/assets/releases/android/app.apk?token=abc",
                public,
                Some("My\"Ekalliptus v1.apk"),
            ),
            "https://supabase.example.test/storage/v1/object/sign/assets/releases/android/app.apk?token=abc&download=MyEkalliptus%20v1.apk"
        );
        assert_eq!(
            normalize_signed_url(
                "http://supabase-envoy:8000/storage/v1/object/sign/assets/app.apk?download=old.apk&token=xyz",
                public,
                Some("new.apk"),
            ),
            "https://supabase.example.test/storage/v1/object/sign/assets/app.apk?token=xyz&download=new.apk"
        );
        assert_eq!(
            normalize_signed_url("/object/sign/assets/a.apk", public, Some("file.apk")),
            "https://supabase.example.test/storage/v1/object/sign/assets/a.apk?download=file.apk"
        );
        assert_eq!(
            normalize_signed_url("/object/sign/assets/a.apk?token=1", public, None),
            "https://supabase.example.test/storage/v1/object/sign/assets/a.apk?token=1"
        );
    }
}
