use std::collections::BTreeSet;

use laravel::db;
use laravel::str::Uuid;
use laravel::time::{Dates, Timestamp};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};

pub const MAX_PRINT_FILE_BYTES: i64 = 26_214_400;
pub const PRINT_PAPER_SIZES: [&str; 7] = ["a4", "f4", "legal", "letter", "a5", "4x6", "5x7"];
pub const PRINT_COLOR_MODES: [&str; 2] = ["color", "mono"];
pub const PRINT_QUALITIES: [&str; 3] = ["draft", "normal", "high"];
pub const PRINT_ORIENTATIONS: [&str; 3] = ["auto", "portrait", "landscape"];
pub const PRINT_FITS: [&str; 3] = ["contain", "cover", "stretch"];
pub const PRINT_MANUAL_SOURCES: [&str; 2] = ["manual_web", "manual_mobile"];

#[derive(Clone, Debug, db::FromRow)]
pub struct PrintJob {
    pub id: Uuid,
    pub job_code: String,
    pub source: String,
    pub device_id: Option<Uuid>,
    pub wa_message_id: Option<String>,
    pub wa_chat_id: Option<String>,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub customer_note: Option<String>,
    pub file_name: String,
    pub file_mime: String,
    pub file_size_bytes: i64,
    pub file_object_key: String,
    pub detected_page_count: i32,
    pub paper_size: String,
    pub color_mode: String,
    pub quality: String,
    pub copies: i32,
    pub orientation: String,
    pub fit: String,
    pub borderless: bool,
    pub duplex: bool,
    pub page_range: Option<String>,
    pub pages_to_print: i32,
    pub unit_price_per_page: i64,
    pub discount_amount: i64,
    pub total_price: i64,
    pub status: String,
    pub reject_reason: Option<String>,
    pub ipp_job_id: Option<i32>,
    pub error_message: Option<String>,
    pub finance_account_id: Option<Uuid>,
    pub finance_transaction_id: Option<Uuid>,
    pub finance_posted_at: Option<Timestamp>,
    pub approved_by: Option<Uuid>,
    pub approved_at: Option<Timestamp>,
    pub printed_at: Option<Timestamp>,
    pub file_deleted_at: Option<Timestamp>,
    pub created_by: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PrintJob {
    /// Serializes a print job matching the Node `jsonSafe` contract with bigint fields as strings.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "job_code": self.job_code,
            "source": self.source,
            "device_id": self.device_id,
            "wa_message_id": self.wa_message_id,
            "wa_chat_id": self.wa_chat_id,
            "customer_name": self.customer_name,
            "customer_phone": self.customer_phone,
            "customer_note": self.customer_note,
            "file_name": self.file_name,
            "file_mime": self.file_mime,
            "file_size_bytes": self.file_size_bytes.to_string(),
            "file_object_key": self.file_object_key,
            "detected_page_count": self.detected_page_count,
            "paper_size": self.paper_size,
            "color_mode": self.color_mode,
            "quality": self.quality,
            "copies": self.copies,
            "orientation": self.orientation,
            "fit": self.fit,
            "borderless": self.borderless,
            "duplex": self.duplex,
            "page_range": self.page_range,
            "pages_to_print": self.pages_to_print,
            "unit_price_per_page": self.unit_price_per_page.to_string(),
            "discount_amount": self.discount_amount.to_string(),
            "total_price": self.total_price.to_string(),
            "status": self.status,
            "reject_reason": self.reject_reason,
            "ipp_job_id": self.ipp_job_id,
            "error_message": self.error_message,
            "finance_account_id": self.finance_account_id,
            "finance_transaction_id": self.finance_transaction_id,
            "finance_posted_at": self.finance_posted_at.map(|ts| format!("{ts:.3}")),
            "approved_by": self.approved_by,
            "approved_at": self.approved_at.map(|ts| format!("{ts:.3}")),
            "printed_at": self.printed_at.map(|ts| format!("{ts:.3}")),
            "file_deleted_at": self.file_deleted_at.map(|ts| format!("{ts:.3}")),
            "created_by": self.created_by,
            "created_at": format!("{:.3}", self.created_at),
            "updated_at": format!("{:.3}", self.updated_at),
        })
    }
}

#[derive(Clone, Debug, db::FromRow)]
pub struct FinanceTransaction {
    pub id: Uuid,
    pub account_id: Uuid,
    pub target_account_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    #[db(rename = "type")]
    pub tx_type: String,
    pub amount: i64,
    pub description: String,
    pub reference_type: Option<String>,
    pub reference_id: Option<Uuid>,
    pub receipt_object_key: Option<String>,
    pub status: String,
    pub created_by: Uuid,
    pub approved_by: Option<Uuid>,
    pub transacted_at: Timestamp,
}

impl FinanceTransaction {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "account_id": self.account_id,
            "target_account_id": self.target_account_id,
            "category_id": self.category_id,
            "type": self.tx_type,
            "amount": self.amount.to_string(),
            "description": self.description,
            "reference_type": self.reference_type,
            "reference_id": self.reference_id,
            "receipt_object_key": self.receipt_object_key,
            "status": self.status,
            "created_by": self.created_by,
            "approved_by": self.approved_by,
            "transacted_at": format!("{:.3}", self.transacted_at),
        })
    }
}

pub fn fallback_price(paper_size: &str, color_mode: &str) -> i64 {
    match (paper_size, color_mode) {
        ("a4", "mono") | ("letter", "mono") => 500,
        ("a4", "color") | ("letter", "color") => 1500,
        ("f4", "mono") | ("legal", "mono") => 600,
        ("f4", "color") | ("legal", "color") => 1800,
        ("a5", "mono") => 400,
        ("a5", "color") => 1000,
        ("4x6", "mono") => 2000,
        ("4x6", "color") => 3500,
        ("5x7", "mono") => 3000,
        ("5x7", "color") => 5000,
        _ => 1500,
    }
}

pub fn is_safe_print_object_key(key: &str) -> bool {
    if key.is_empty()
        || key.bytes().any(|b| b <= 0x1f || b == 0x7f)
        || key.contains('\\')
        || key.starts_with('/')
        || key.ends_with('/')
    {
        return false;
    }
    let segments: Vec<&str> = key.split('/').collect();
    segments.len() >= 2
        && segments
            .iter()
            .all(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        && key.starts_with("print-jobs/")
}

pub fn is_valid_page_range_syntax(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return false;
        }
        if let Some((start, end)) = part.split_once('-') {
            let start = start.trim();
            let end = end.trim();
            if start.is_empty()
                || end.is_empty()
                || !start.bytes().all(|b| b.is_ascii_digit())
                || !end.bytes().all(|b| b.is_ascii_digit())
            {
                return false;
            }
        } else if !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    true
}

pub fn parse_page_range_count(page_range: Option<&str>, detected_page_count: i32) -> Result<i32, String> {
    let total_pages = detected_page_count.max(1);
    let Some(raw) = page_range.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(total_pages);
    };

    let mut unique_pages = BTreeSet::new();
    for raw_part in raw.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((start_str, end_str)) = part.split_once('-') {
            let start_trimmed = start_str.trim();
            let end_trimmed = end_str.trim();
            if start_trimmed.bytes().all(|b| b.is_ascii_digit())
                && end_trimmed.bytes().all(|b| b.is_ascii_digit())
                && !start_trimmed.is_empty()
                && !end_trimmed.is_empty()
            {
                let start: i32 = start_trimmed
                    .parse()
                    .map_err(|_| format!("Rentang halaman tidak valid: \"{part}\"."))?;
                let end: i32 = end_trimmed
                    .parse()
                    .map_err(|_| format!("Rentang halaman tidak valid: \"{part}\"."))?;
                if start < 1 || end < start {
                    return Err(format!("Rentang halaman tidak valid: \"{part}\"."));
                }
                if end > total_pages {
                    return Err(format!("Halaman {end} melebihi total halaman dokumen ({total_pages})."));
                }
                for page in start..=end {
                    unique_pages.insert(page);
                }
                continue;
            }
        }

        if part.bytes().all(|b| b.is_ascii_digit()) {
            let page: i32 = part
                .parse()
                .map_err(|_| format!("Nomor halaman tidak valid: \"{part}\"."))?;
            if page < 1 {
                return Err(format!("Nomor halaman tidak valid: \"{part}\"."));
            }
            if page > total_pages {
                return Err(format!(
                    "Halaman {page} melebihi total halaman dokumen ({total_pages})."
                ));
            }
            unique_pages.insert(page);
            continue;
        }

        return Err(format!("Format rentang halaman tidak valid: \"{part}\"."));
    }

    if unique_pages.is_empty() {
        return Err("Rentang halaman tidak memilih halaman mana pun.".to_owned());
    }

    i32::try_from(unique_pages.len()).map_err(|_| "Rentang halaman terlalu besar.".to_owned())
}

pub fn calculate_print_job_pricing(
    pages_to_print: i32,
    copies: i32,
    price_per_page: i64,
    duplex: bool,
    duplex_discount_per_page: i64,
    discount_amount: i64,
) -> (i64, i64) {
    let pages = i128::from(pages_to_print.max(1));
    let copies = i128::from(copies.max(1));
    let unit = if duplex {
        price_per_page.saturating_sub(duplex_discount_per_page).max(0)
    } else {
        price_per_page.max(0)
    };
    let gross = i128::from(unit) * pages * copies;
    let discount = i128::from(discount_amount.max(0));
    let total = (gross - discount).max(0).min(i128::from(i64::MAX)) as i64;
    (unit, total)
}

pub fn generate_print_job_code() -> String {
    let jakarta = laravel::now()
        .in_tz("Asia/Jakarta")
        .expect("Asia/Jakarta timezone should exist");
    let date_part = jakarta.format("%Y%m%d");
    let mut bytes = [0u8; 3];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random should provide 3 bytes");
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut suffix = String::with_capacity(6);
    for byte in bytes {
        suffix.push(HEX[usize::from(byte >> 4)] as char);
        suffix.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    format!("PRT-{date_part}-{suffix}")
}

pub fn format_rupiah(amount: i64) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let digits = amount.unsigned_abs().to_string();
    let len = digits.len();
    let mut formatted = String::with_capacity(len + len / 3 + 4);
    formatted.push_str(sign);
    formatted.push_str("Rp");
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            formatted.push('.');
        }
        formatted.push(ch);
    }
    formatted
}

pub fn build_wa_message_text(kind: &str, job: &PrintJob) -> String {
    let size_upper = job.paper_size.to_ascii_uppercase();
    let color_label = if job.color_mode == "mono" {
        "Hitam Putih"
    } else {
        "Warna"
    };
    let total_text = format_rupiah(job.total_price);

    match kind {
        "received" => format!(
            "Dokumen \"{}\" diterima (Kode: {}). Menunggu persetujuan operator. Estimasi awal {} hal {} {}: {}.",
            job.file_name, job.job_code, job.pages_to_print, size_upper, color_label, total_text
        ),
        "approved" => format!(
            "Pesanan cetak {} disetujui. Sedang masuk antrean printer ({} hal x {} salinan, {}, {}). Total: {}.",
            job.job_code, job.pages_to_print, job.copies, size_upper, color_label, total_text
        ),
        "printed" => format!(
            "Cetak {} ({}) selesai. Total tagihan: {}.",
            job.job_code, job.file_name, total_text
        ),
        "rejected" => {
            let reason = job
                .reject_reason
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Tidak memenuhi syarat cetak");
            format!(
                "Permintaan cetak {} ditolak oleh operator. Alasan: {reason}.",
                job.job_code
            )
        }
        "failed" => {
            let err = job
                .error_message
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Gangguan perangkat");
            format!(
                "Cetak {} gagal diproses printer ({err}). Operator akan segera meninjau.",
                job.job_code
            )
        }
        _ => String::new(),
    }
}
