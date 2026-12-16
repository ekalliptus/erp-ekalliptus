//! QRIS (EMVCo merchant-presented QR) helpers: turns the shop's static QRIS into a dynamic one that
//! carries the exact amount, so the customer's app fills in the amount by itself.
//!
//! Same rules as EL-Saver's `QrisService` (`C:\dev\el-saver\server\laravel-api\app\Services\QrisService.php`):
//! tag 01 becomes `12`, the amount goes in tag 54 right before the country code (tag 58), any old
//! amount or fee tags (54 to 57) are dropped, and the CRC (tag 63) is computed again.

/// Tags the conversion writes itself: amount, the fee indicator and values, and the CRC.
const MANAGED_TAGS: [&str; 5] = ["54", "55", "56", "57", "63"];
const REQUIRED_TAGS: [&str; 8] = ["00", "01", "52", "53", "58", "59", "60", "63"];

/// CRC-16/CCITT-FALSE over the bytes, as tag 63 needs it: four uppercase hex digits.
pub fn crc16(payload: &str) -> String {
    let mut crc: u16 = 0xFFFF;
    for byte in payload.bytes() {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    format!("{crc:04X}")
}

/// Splits a TLV string into (tag, value) pairs; refuses anything left over or malformed.
/// Lengths count bytes, as the spec does, so a value is cut on byte boundaries.
pub fn parse(payload: &str) -> Result<Vec<(String, String)>, String> {
    let bytes = payload.as_bytes();
    let mut pairs = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let head = bytes.get(pos..pos + 4).ok_or("QRIS terpotong.")?;
        if !head.iter().all(u8::is_ascii_digit) {
            return Err("QRIS rusak: tag atau panjang bukan angka.".into());
        }
        let length = usize::from((head[2] - b'0') * 10 + (head[3] - b'0'));
        let value = bytes.get(pos + 4..pos + 4 + length).ok_or("QRIS terpotong.")?;
        let value = std::str::from_utf8(value).map_err(|_| "QRIS rusak: isi tag terpotong.")?;
        pairs.push((String::from_utf8_lossy(&head[..2]).into_owned(), value.to_owned()));
        pos += 4 + length;
    }
    Ok(pairs)
}

fn build(pairs: &[(String, String)]) -> Result<String, String> {
    let mut out = String::new();
    for (tag, value) in pairs {
        if value.len() > 99 {
            return Err(format!("Isi tag {tag} lebih dari 99 byte."));
        }
        out.push_str(&format!("{tag}{:02}{value}", value.len()));
    }
    Ok(out)
}

/// Why a static QRIS cannot be used, or `Ok` when it can.
pub fn validate_static(qris: &str) -> Result<(), String> {
    let qris = qris.trim();
    if qris.len() < 20 || !qris.starts_with("000201") || !qris.is_char_boundary(qris.len() - 4) {
        return Err("Bukan QRIS: harus diawali 000201.".into());
    }
    let (body, declared) = qris.split_at(qris.len() - 4);
    if crc16(body) != declared.to_ascii_uppercase() {
        return Err("CRC QRIS tidak cocok; salin ulang teks QRIS dari aplikasi merchant.".into());
    }
    let pairs = parse(qris)?;
    let first = |wanted: &str| pairs.iter().find(|(tag, _)| tag == wanted).map(|(_, v)| v.as_str());
    if let Some(missing) = REQUIRED_TAGS.iter().find(|tag| first(tag).is_none()) {
        return Err(format!("QRIS tidak lengkap: tag {missing} tidak ada."));
    }
    if !matches!(first("01"), Some("11" | "12")) {
        return Err("QRIS tidak sah: tag 01 harus 11 atau 12.".into());
    }
    if !first("52").is_some_and(|mcc| mcc.len() == 4 && mcc.bytes().all(|b| b.is_ascii_digit())) {
        return Err("QRIS tidak sah: kode kategori merchant (tag 52) harus 4 angka.".into());
    }
    let has_account = pairs
        .iter()
        .any(|(tag, _)| tag.parse::<u8>().is_ok_and(|n| (26..=51).contains(&n)));
    if !has_account {
        return Err("QRIS tidak punya akun merchant (tag 26 sampai 51).".into());
    }
    Ok(())
}

/// The static QRIS with `amount` whole rupiah in it, ready to be shown as a QR code.
pub fn to_dynamic(static_qris: &str, amount: u64) -> Result<String, String> {
    if amount == 0 {
        return Err("Nominal QRIS harus lebih dari Rp 0.".into());
    }
    let pairs = parse(static_qris.trim())?;
    if !pairs.iter().any(|(tag, _)| tag == "01") {
        return Err("QRIS tidak punya tag 01 (metode inisiasi).".into());
    }
    let amount_tag = ("54".to_owned(), amount.to_string());
    let mut out = Vec::with_capacity(pairs.len() + 1);
    let mut placed = false;
    for (tag, value) in pairs {
        if MANAGED_TAGS.contains(&tag.as_str()) {
            continue;
        }
        if tag == "58" && !placed {
            out.push(amount_tag.clone());
            placed = true;
        }
        let value = if tag == "01" { "12".to_owned() } else { value };
        out.push((tag, value));
    }
    if !placed {
        out.push(amount_tag);
    }
    let body = format!("{}6304", build(&out)?);
    let crc = crc16(&body);
    Ok(format!("{body}{crc}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(entries: &[(&str, &str)]) -> String {
        let body: String = entries
            .iter()
            .map(|(tag, value)| format!("{tag}{:02}{value}", value.len()))
            .collect();
        let without_crc = format!("{body}6304");
        format!("{without_crc}{}", crc16(&without_crc))
    }

    /// The shape of a real merchant QRIS, with made-up account numbers.
    fn static_qris(extra: &[(&str, &str)]) -> String {
        let mut entries = vec![
            ("00", "01"),
            ("01", "11"),
            ("26", "0011ID.DANA.WWW011893600915000000000102150000000000000010303UMI"),
            ("51", "0014ID.CO.QRIS.WWW0215ID10200000000000303UMI"),
            ("52", "8999"),
            ("53", "360"),
        ];
        entries.extend_from_slice(extra);
        entries.extend_from_slice(&[
            ("58", "ID"),
            ("59", "Ekalliptus Digital"),
            ("60", "Kota Tegal"),
            ("61", "52111"),
        ]);
        build(&entries)
    }

    fn tag<'a>(pairs: &'a [(String, String)], wanted: &str) -> Vec<&'a str> {
        pairs
            .iter()
            .filter(|(t, _)| t == wanted)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    #[test]
    fn computes_the_ccitt_false_checksum() {
        // The standard check value of CRC-16/CCITT-FALSE.
        assert_eq!(crc16("123456789"), "29B1");
        assert_eq!(crc16(""), "FFFF");
    }

    #[test]
    fn makes_a_static_qris_dynamic_with_the_amount_before_the_country() {
        let dynamic = to_dynamic(&static_qris(&[]), 199_973).unwrap();
        let pairs = parse(&dynamic).unwrap();
        assert_eq!(tag(&pairs, "01"), ["12"]);
        assert_eq!(tag(&pairs, "54"), ["199973"]);
        let order: Vec<&str> = pairs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            order,
            ["00", "01", "26", "51", "52", "53", "54", "58", "59", "60", "61", "63"]
        );
        assert_eq!(&dynamic[dynamic.len() - 4..], crc16(&dynamic[..dynamic.len() - 4]));
        assert!(validate_static(&dynamic).is_ok(), "a dynamic QRIS is still well formed");
    }

    #[test]
    fn replaces_an_old_amount_and_fee_instead_of_adding_a_second_one() {
        let old = static_qris(&[("54", "1000"), ("55", "02"), ("56", "250")]);
        let pairs = parse(&to_dynamic(&old, 25_000).unwrap()).unwrap();
        assert_eq!(tag(&pairs, "54"), ["25000"]);
        assert!(tag(&pairs, "55").is_empty() && tag(&pairs, "56").is_empty());
        assert_eq!(tag(&pairs, "63").len(), 1);
    }

    #[test]
    fn accepts_a_real_static_qris_and_refuses_a_broken_one() {
        let good = static_qris(&[]);
        assert_eq!(validate_static(&good), Ok(()));

        let bad_crc = format!("{}0000", &good[..good.len() - 4]);
        assert!(validate_static(&bad_crc).unwrap_err().contains("CRC"));
        assert!(validate_static("").is_err());
        assert!(validate_static("  ").is_err());
        // No merchant account (tags 26 to 51) and no name: nobody to pay.
        let incomplete = build(&[("00", "01"), ("01", "11"), ("53", "360"), ("58", "ID")]);
        assert!(validate_static(&incomplete).is_err());
        // Point of initiation must be 11 or 12.
        let odd = build(&[
            ("00", "01"),
            ("01", "13"),
            ("26", "0011ID.DANA.WWW"),
            ("52", "8999"),
            ("53", "360"),
            ("58", "ID"),
            ("59", "A"),
            ("60", "B"),
        ]);
        assert!(validate_static(&odd).is_err());
    }

    #[test]
    fn refuses_malformed_tlv_and_a_zero_amount() {
        assert!(parse("zz99abc").is_err());
        assert!(parse("000201XY").is_err(), "trailing bytes are not ignored");
        assert!(parse("0005abc").is_err(), "a value shorter than its length");
        assert!(to_dynamic(&static_qris(&[]), 0).is_err());
        assert!(to_dynamic("not a qris", 1000).is_err());
        // Tag 01 is what turns static into dynamic; without it there is nothing to convert.
        let no_initiation = build(&[("00", "01"), ("26", "0011ID.DANA.WWW"), ("58", "ID")]);
        assert!(to_dynamic(&no_initiation, 1000).is_err());
    }

    #[test]
    fn counts_lengths_in_bytes_like_the_spec() {
        // A merchant name with a multi-byte letter: the length prefix counts bytes, not characters.
        let qris = build(&[
            ("00", "01"),
            ("01", "11"),
            ("26", "0011ID.DANA.WWW"),
            ("52", "8999"),
            ("53", "360"),
            ("58", "ID"),
            ("59", "Café Tegal"),
            ("60", "Tegal"),
        ]);
        let pairs = parse(&to_dynamic(&qris, 5_000).unwrap()).unwrap();
        assert_eq!(tag(&pairs, "59"), ["Café Tegal"]);
    }
}
