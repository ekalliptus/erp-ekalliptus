use std::fmt::Write as _;

use laravel::time::{Dates, Timestamp};

pub struct InvoicePdfInput<'a> {
    pub id: &'a str,
    pub account_name: &'a str,
    pub category_name: Option<&'a str>,
    pub tx_type: &'a str,
    pub amount: i64,
    pub description: &'a str,
    pub status: &'a str,
    pub transacted_at: Timestamp,
    pub created_by_name: &'a str,
}

pub struct PosReceiptItemInput<'a> {
    pub item_name: &'a str,
    pub qty: i32,
    pub unit: &'a str,
    pub unit_price: i64,
    pub line_total: i64,
    /// What a repair line is made of, as (name, rupiah added); empty for a plain line.
    pub details: Vec<(String, i64)>,
}

pub struct PosReceiptPdfInput<'a> {
    pub sale_number: &'a str,
    pub created_at: Timestamp,
    pub cashier_name: &'a str,
    pub customer_name: Option<&'a str>,
    pub warehouse_name: Option<&'a str>,
    pub account_name: &'a str,
    pub payment_method: &'a str,
    pub status: &'a str,
    pub items: Vec<PosReceiptItemInput<'a>>,
    pub subtotal: i64,
    pub discount_type: &'a str,
    pub discount_value: i64,
    pub discount_amount: i64,
    pub tax_percent: i32,
    pub tax_amount: i64,
    pub total_amount: i64,
    pub paid_amount: i64,
    pub change_amount: i64,
    pub note: Option<&'a str>,
}

pub struct PayrollSlipPdfInput<'a> {
    pub run_id: &'a str,
    pub period_start: &'a str,
    pub period_end: &'a str,
    pub employee_code: &'a str,
    pub employee_name: &'a str,
    pub employee_email: &'a str,
    pub base_salary: i64,
    pub allowances: i64,
    pub overtime_pay: i64,
    pub deductions: i64,
    pub net_salary: i64,
    pub paid_at: Timestamp,
}

const INK: (f32, f32, f32) = (0.067, 0.094, 0.082);
const MUTED: (f32, f32, f32) = (0.294, 0.341, 0.317);
const ACCENT: (f32, f32, f32) = (0.059, 0.463, 0.431);
const DANGER: (f32, f32, f32) = (0.725, 0.11, 0.11);

/// Renders an A4 invoice PDF matching the structure of Node `generateInvoicePdf`.
pub fn generate_invoice_pdf(input: &InvoicePdfInput<'_>) -> Vec<u8> {
    let mut pdf = PdfBuilder::new(595.28, 841.89);
    let mut y = 780.0_f32;

    pdf.draw_text("F2", 18.0, 48.0, y, ACCENT, "EKALLIPTUS DIGITAL");
    pdf.draw_text("F2", 10.0, 48.0, y - 20.0, MUTED, "BUKTI TRANSAKSI & INVOICE ERP");
    pdf.draw_text(
        "F1",
        9.0,
        330.0,
        y,
        MUTED,
        "alul@ekalliptus.com | https://ekalliptus.com",
    );

    y -= 42.0;
    pdf.draw_line(48.0, y, 547.0, y, 1.0, (0.886, 0.902, 0.882));

    let transacted = format!("{:.3}", input.transacted_at);
    let tx_upper = input.tx_type.to_ascii_uppercase();
    let status_upper = input.status.to_ascii_uppercase();
    let rows = [
        ("ID Referensi", input.id, true),
        ("Tanggal Transaksi", transacted.as_str(), true),
        ("Tipe Mutasi", tx_upper.as_str(), false),
        ("Rekening / Kas", input.account_name, false),
        ("Kategori", input.category_name.unwrap_or("-"), false),
        ("Status", status_upper.as_str(), false),
        ("Dicatat Oleh", input.created_by_name, false),
        ("Keterangan", input.description, false),
    ];

    y -= 30.0;
    for (label, value, is_mono) in rows {
        pdf.draw_text("F2", 10.0, 48.0, y, MUTED, label);
        let truncated: String = value.chars().take(72).collect();
        let font = if is_mono { "F3" } else { "F1" };
        pdf.draw_text(font, 10.0, 190.0, y, INK, &truncated);
        y -= 24.0;
    }

    y -= 10.0;
    pdf.draw_line(48.0, y, 547.0, y, 1.0, (0.886, 0.902, 0.882));
    y -= 30.0;
    pdf.draw_text("F2", 11.0, 48.0, y, MUTED, "NOMINAL TOTAL");
    pdf.draw_text("F3", 16.0, 190.0, y, ACCENT, &format_idr(input.amount));

    y -= 60.0;
    pdf.draw_text(
        "F1",
        8.5,
        48.0,
        y,
        MUTED,
        "Dokumen resmi diterbitkan otomatis oleh Ekalliptus ERP. Hubungi alul@ekalliptus.com untuk verifikasi.",
    );

    pdf.finish()
}

/// Renders an 80mm-style thermal POS receipt PDF matching Node `generatePosReceiptPdf`.
pub fn generate_pos_receipt_pdf(input: &PosReceiptPdfInput<'_>) -> Vec<u8> {
    let width = 240.0_f32;
    let detail_lines: usize = input.items.iter().map(|item| item.details.len()).sum();
    let height =
        (265 + input.items.len() * 26 + detail_lines * 10 + usize::from(input.note.is_some()) * 18).max(380) as f32;
    let mut pdf = PdfBuilder::new(width, height);

    let left = 14.0_f32;
    let right = width - 14.0;
    let mut y = height - 24.0;
    let line_h = 12.0_f32;

    pdf.draw_text("F2", 11.0, 44.0, y, ACCENT, "EKALLIPTUS DIGITAL");
    y -= line_h;
    pdf.draw_text("F2", 8.0, 42.0, y, MUTED, "STRUK PENJUALAN KASIR (POS)");
    y -= line_h;
    if input.status == "void" {
        y -= 2.0;
        pdf.draw_text("F2", 8.0, 24.0, y, DANGER, "*** TRANSAKSI VOID / DIBATALKAN ***");
        y -= line_h;
    }

    y -= 4.0;
    pdf.draw_line(left, y + 4.0, right, y + 4.0, 0.6, (0.82, 0.85, 0.83));
    y -= 6.0;

    let jakarta_time = input
        .created_at
        .in_tz("Asia/Jakarta")
        .map(|dt| format!("{} WIB", dt.format("%d-%m-%Y %H.%M.%S")))
        .unwrap_or_else(|_| format!("{:.3}", input.created_at));

    let pairs = [
        ("No. Struk", input.sale_number),
        ("Waktu", jakarta_time.as_str()),
        ("Kasir", input.cashier_name),
        ("Akun Kas", input.account_name),
    ];
    for (label, val) in pairs {
        pdf.draw_text("F1", 7.5, left, y, MUTED, label);
        pdf.draw_text("F3", 7.5, 110.0, y, INK, val);
        y -= line_h;
    }
    if let Some(customer) = input.customer_name.filter(|s| !s.is_empty()) {
        pdf.draw_text("F1", 7.5, left, y, MUTED, "Pelanggan");
        pdf.draw_text("F1", 7.5, 110.0, y, INK, customer);
        y -= line_h;
    }
    if let Some(warehouse) = input.warehouse_name.filter(|s| !s.is_empty()) {
        pdf.draw_text("F1", 7.5, left, y, MUTED, "Outlet/Gudang");
        pdf.draw_text("F1", 7.5, 110.0, y, MUTED, warehouse);
        y -= line_h;
    }

    y -= 2.0;
    pdf.draw_line(left, y + 4.0, right, y + 4.0, 0.6, (0.82, 0.85, 0.83));
    y -= 6.0;

    for item in &input.items {
        let name: String = item.item_name.chars().take(34).collect();
        pdf.draw_text("F2", 8.2, left, y, INK, &name);
        y -= 10.0;
        let qty_detail = format!("{} {} x {}", item.qty, item.unit, format_idr(item.unit_price));
        pdf.draw_text("F3", 7.8, left, y, MUTED, &qty_detail);
        pdf.draw_text("F3", 7.8, 150.0, y, MUTED, &format_idr(item.line_total));
        y -= line_h + 2.0;
        for (name, delta) in &item.details {
            let name: String = name.chars().take(26).collect();
            pdf.draw_text("F3", 7.0, left + 6.0, y, MUTED, &name);
            pdf.draw_text(
                "F3",
                7.0,
                150.0,
                y,
                MUTED,
                &format!("{}{}", if *delta < 0 { "-" } else { "+" }, format_idr(delta.abs())),
            );
            y -= 10.0;
        }
    }

    pdf.draw_line(left, y + 4.0, right, y + 4.0, 0.6, (0.82, 0.85, 0.83));
    y -= 6.0;

    pdf.draw_text("F1", 8.0, left, y, INK, "Subtotal");
    pdf.draw_text("F3", 8.0, 145.0, y, INK, &format_idr(input.subtotal));
    y -= line_h;
    if input.discount_amount > 0 {
        let disc_label = if input.discount_type == "percent" {
            format!("Diskon ({}%)", input.discount_value)
        } else {
            "Diskon".to_owned()
        };
        let disc_val = format!("-{}", format_idr(input.discount_amount));
        pdf.draw_text("F1", 8.0, left, y, INK, &disc_label);
        pdf.draw_text("F3", 8.0, 145.0, y, INK, &disc_val);
        y -= line_h;
    }
    if input.tax_amount > 0 {
        let tax_label = format!("PPN ({}%)", input.tax_percent);
        pdf.draw_text("F1", 8.0, left, y, INK, &tax_label);
        pdf.draw_text("F3", 8.0, 145.0, y, INK, &format_idr(input.tax_amount));
        y -= line_h;
    }

    y -= 2.0;
    let total_color = if input.status == "void" { DANGER } else { ACCENT };
    pdf.draw_text("F2", 9.5, left, y, total_color, "TOTAL BAYAR");
    pdf.draw_text("F3", 9.5, 140.0, y, total_color, &format_idr(input.total_amount));
    y -= line_h;

    pdf.draw_line(left, y + 4.0, right, y + 4.0, 0.6, (0.82, 0.85, 0.83));
    y -= 6.0;

    let pay_label = format!("Bayar ({})", payment_method_display(input.payment_method));
    pdf.draw_text("F1", 8.0, left, y, INK, &pay_label);
    pdf.draw_text("F3", 8.0, 145.0, y, INK, &format_idr(input.paid_amount));
    y -= line_h;
    pdf.draw_text("F1", 8.0, left, y, INK, "Kembalian");
    pdf.draw_text("F3", 8.0, 145.0, y, INK, &format_idr(input.change_amount));
    y -= line_h;

    if let Some(note) = input.note.map(str::trim).filter(|s| !s.is_empty()) {
        y -= 4.0;
        let line: String = format!("Catatan: {note}").chars().take(49).collect();
        pdf.draw_text("F1", 7.5, left, y, MUTED, &line);
        y -= line_h;
    }

    y -= 8.0;
    pdf.draw_text("F2", 8.0, 38.0, y, INK, "Terima kasih atas kunjungan Anda");
    y -= line_h;
    pdf.draw_text("F1", 7.0, 74.0, y, MUTED, "MyEkalliptus ERP POS");

    pdf.finish()
}

/// Renders an A4 employee payroll slip PDF matching Node `generatePayrollSlipPdf`.
pub fn generate_payroll_slip_pdf(input: &PayrollSlipPdfInput<'_>) -> Vec<u8> {
    let mut pdf = PdfBuilder::new(595.28, 841.89);
    let mut y = 780.0_f32;

    pdf.draw_text("F2", 18.0, 48.0, y, ACCENT, "EKALLIPTUS DIGITAL");
    pdf.draw_text("F2", 10.0, 48.0, y - 20.0, MUTED, "SLIP GAJI KARYAWAN (PAYROLL SLIP)");
    pdf.draw_text("F1", 9.0, 360.0, y, MUTED, "HR & Finance: alul@ekalliptus.com");

    y -= 42.0;
    pdf.draw_line(48.0, y, 547.0, y, 1.0, (0.886, 0.902, 0.882));

    let period = format!("{} s/d {}", input.period_start, input.period_end);
    let paid_at_str = format!("{:.3}", input.paid_at);
    let meta = [
        ("Payroll Run ID", input.run_id),
        ("Periode", period.as_str()),
        ("Kode Karyawan", input.employee_code),
        ("Nama Karyawan", input.employee_name),
        ("Email", input.employee_email),
        ("Tanggal Bayar", paid_at_str.as_str()),
    ];

    y -= 28.0;
    for (label, value) in meta {
        pdf.draw_text("F2", 10.0, 48.0, y, MUTED, label);
        pdf.draw_text("F1", 10.0, 190.0, y, INK, value);
        y -= 22.0;
    }

    y -= 10.0;
    pdf.draw_line(48.0, y, 547.0, y, 1.0, (0.886, 0.902, 0.882));
    y -= 28.0;

    let breakdown = [
        ("Gaji Pokok (Base Salary)", input.base_salary),
        ("Tunjangan (Allowances)", input.allowances),
        ("Lembur (Overtime Pay)", input.overtime_pay),
        ("Potongan (Deductions)", input.deductions.saturating_neg()),
    ];
    for (label, val) in breakdown {
        pdf.draw_text("F1", 10.5, 48.0, y, INK, label);
        pdf.draw_text("F3", 10.5, 370.0, y, INK, &format_idr(val));
        y -= 24.0;
    }

    y -= 8.0;
    pdf.draw_line(48.0, y, 547.0, y, 1.0, (0.886, 0.902, 0.882));
    y -= 30.0;
    pdf.draw_text("F2", 11.0, 48.0, y, ACCENT, "GAJI BERSIH DITERIMA (NET SALARY)");
    pdf.draw_text("F3", 14.0, 370.0, y, ACCENT, &format_idr(input.net_salary));

    y -= 55.0;
    pdf.draw_text(
        "F1",
        8.5,
        48.0,
        y,
        MUTED,
        "Slip gaji diterbitkan secara elektronik oleh sistem Ekalliptus ERP (alul@ekalliptus.com).",
    );

    pdf.finish()
}

fn payment_method_display(method: &str) -> &'static str {
    match method {
        "cash" => "TUNAI",
        "qris" => "QRIS",
        "transfer" => "TRANSFER BANK",
        "ewallet" => "E-WALLET",
        _ => "LAINNYA",
    }
}

fn format_idr(amount: i64) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let digits = amount.unsigned_abs().to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3 + 5);
    out.push_str(sign);
    out.push_str("Rp ");
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

struct PdfBuilder {
    width: f32,
    height: f32,
    ops: String,
}

impl PdfBuilder {
    fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            ops: String::new(),
        }
    }

    fn draw_text(&mut self, font: &str, size: f32, x: f32, y: f32, (r, g, b): (f32, f32, f32), text: &str) {
        let escaped = escape_pdf_text(text);
        let _ = writeln!(
            self.ops,
            "BT /{font} {size:.2} Tf {r:.3} {g:.3} {b:.3} rg 1 0 0 1 {x:.2} {y:.2} Tm ({escaped}) Tj ET"
        );
    }

    fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, (r, g, b): (f32, f32, f32)) {
        let _ = writeln!(
            self.ops,
            "q {width:.2} w {r:.3} {g:.3} {b:.3} RG {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S Q"
        );
    }

    fn finish(self) -> Vec<u8> {
        let stream = self.ops.into_bytes();
        let objects = [
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_vec(),
            format!(
                "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 4 0 R /F2 5 0 R /F3 6 0 R >> >> /Contents 7 0 R >>\nendobj\n",
                self.width, self.height
            )
            .into_bytes(),
            b"4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
            b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>\nendobj\n".to_vec(),
            b"6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>\nendobj\n".to_vec(),
            {
                let mut obj = format!("7 0 obj\n<< /Length {} >>\nstream\n", stream.len()).into_bytes();
                obj.extend_from_slice(&stream);
                obj.extend_from_slice(b"\nendstream\nendobj\n");
                obj
            },
        ];

        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for obj in &objects {
            offsets.push(out.len());
            out.extend_from_slice(obj);
        }

        let xref_offset = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }
}

fn escape_pdf_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            ch if ch.is_ascii() && !ch.is_ascii_control() => out.push(ch),
            ch if !ch.is_control() => out.push('?'),
            _ => out.push(' '),
        }
    }
    out
}
