use std::collections::HashSet;

use serde::Serialize;
use serde_json::Value;

use crate::actions::ai_provider::{
    AiChatMessage, clean_no_em_dash, extract_balanced_json_objects, strip_markdown_fence, strip_think_blocks,
    try_parse_json_object,
};
use crate::actions::web_fetch::slugify_portfolio_title;

pub const DEFAULT_BLOG_AUTOFILL_SYSTEM_PROMPT: &str = "Kamu adalah editor teknologi dan penulis artikel SEO senior di Ekalliptus Digital. Susun artikel blog bahasa Indonesia yang informatif, terstruktur dengan heading H2/H3, paragraf yang enak dibaca, daftar poin praktis, serta metadata SEO yang jujur tanpa mengarang studi kasus palsu dan tanpa karakter em dash. Balas HANYA satu objek JSON valid tanpa teks tambahan.";

pub const DEFAULT_BLOG_COVER_SYSTEM_PROMPT: &str = "Kamu adalah art director editorial studio Ekalliptus Digital. Ubah topik dan ringkasan artikel menjadi arahan visual cover editorial yang tegas, rapi, tidak klise, serta bebas karakter em dash. Jika menghasilkan prompt gambar, buat prompt bahasa Inggris sinematik tanpa teks bertumpuk yang berantakan. Balas HANYA satu objek JSON valid.";

pub const BLOG_COVER_MOTIFS: [&str; 9] = [
    "grid-browser",
    "growth-chart",
    "security-shield",
    "mobile-pwa",
    "cloud-server",
    "code-speed",
    "design-system",
    "video-studio",
    "seo-compass",
];

pub const BLOG_COVER_PALETTES: [&str; 6] = ["emerald", "sapphire", "amber", "violet", "teal", "coral"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BlogAutofillDraft {
    pub title: String,
    pub slug: String,
    pub category: String,
    pub description: String,
    pub body_html: String,
    pub tags: Vec<String>,
    pub image_alt: String,
    pub seo_meta_title: String,
    pub seo_meta_description: String,
    pub cover_prompt: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BlogCoverArtDirection {
    pub eyebrow: String,
    pub headline: String,
    pub subtitle: String,
    pub motif: String,
    pub palette: String,
    pub accent_chips: Vec<String>,
    pub metric_badge: String,
    pub image_alt: String,
    pub image_prompt: String,
}

pub struct BlogAutofillPromptInput<'a> {
    pub brief: &'a str,
    pub title: &'a str,
    pub category: Option<&'a str>,
    pub keywords_hint: &'a str,
    pub tone: &'a str,
    pub language: &'a str,
}

pub fn build_blog_autofill_messages(
    input: &BlogAutofillPromptInput<'_>,
    custom_system_prompt: &str,
    extra_instructions: Option<&str>,
) -> Vec<AiChatMessage> {
    let base_prompt = if custom_system_prompt.trim().is_empty() {
        DEFAULT_BLOG_AUTOFILL_SYSTEM_PROMPT
    } else {
        custom_system_prompt.trim()
    };
    let mut sys_parts = vec![clean_no_em_dash(base_prompt)];
    if let Some(extra) = extra_instructions.map(str::trim).filter(|s| !s.is_empty()) {
        sys_parts.push(format!("Instruksi tambahan admin:\n{}", clean_no_em_dash(extra)));
    }

    let lang_label = if input.language == "en" {
        "Inggris profesional"
    } else {
        "Indonesia profesional yang natural untuk pembaca bisnis dan developer"
    };

    let schema_hint = r#"
Kembalikan HANYA 1 objek JSON valid dengan skema PERSIS seperti ini:
{
  "title": "Judul artikel SEO yang spesifik dan jelas (maks 95 karakter)",
  "slug": "slug-url-kebab-case-tanpa-tanda-baca",
  "category": "Salah satu dari: Web Development | Mobile App | WordPress | Digital Marketing | Multimedia | Tips & Tutorial",
  "description": "Ringkasan/excerpt informatif 120-180 karakter",
  "body_html": "<h2>...</h2><p>...</p><ul><li>...</li></ul><h3>...</h3><p>...</p>",
  "tags": ["Tag1", "Tag2", "Tag3", "Tag4"],
  "image_alt": "Alt text deskriptif untuk gambar cover artikel",
  "seo_meta_title": "Meta title SEO <= 60 karakter | Ekalliptus Digital",
  "seo_meta_description": "Meta description SEO 130-155 karakter yang kuat",
  "cover_prompt": "Detailed visual prompt in English for a sleek minimalist digital agency editorial blog cover illustration, 16:9 widescreen, high contrast, no embedded text clutter"
}
Aturan wajib:
1. DILARANG memakai karakter em dash ("\u2014"). Gunakan koma atau tanda hubung biasa jika perlu.
2. body_html hanya memakai tag HTML aman (<h2>, <h3>, <p>, <ul>, <ol>, <li>, <strong>, <em>, <blockquote>, <code>, <pre>). JANGAN pakai <h1>, <script>, <iframe>, atau inline style.
3. Panjang isi artikel memadai (minimal 4 bagian <h2> dengan penjelasan praktis).
4. Jangan menulis teks markdown ```json atau kalimat penjelasan di luar JSON."#;
    sys_parts.push(schema_hint.trim().to_owned());

    let mut user_lines = vec![format!("Bahasa penulisan: {lang_label}.")];
    if !input.title.trim().is_empty() {
        user_lines.push(format!("Judul atau topik awal: {}", clean_no_em_dash(input.title)));
    }
    if let Some(cat) = input.category.map(str::trim).filter(|s| !s.is_empty()) {
        user_lines.push(format!("Kategori target: {cat}"));
    }
    if !input.keywords_hint.trim().is_empty() {
        user_lines.push(format!(
            "Kata kunci / tag fokus: {}",
            clean_no_em_dash(input.keywords_hint)
        ));
    }
    if !input.tone.trim().is_empty() {
        user_lines.push(format!("Gaya artikel: {}", clean_no_em_dash(input.tone)));
    }
    if !input.brief.trim().is_empty() {
        user_lines.push(format!(
            "Catatan / brief artikel dari admin:\n{}",
            clean_no_em_dash(input.brief)
        ));
    }

    vec![
        AiChatMessage {
            role: "system".to_owned(),
            content: sys_parts.join("\n"),
        },
        AiChatMessage {
            role: "user".to_owned(),
            content: user_lines.join("\n"),
        },
    ]
}

fn is_dangerous_container_tag(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "iframe"
            | "object"
            | "embed"
            | "svg"
            | "math"
            | "template"
            | "noscript"
            | "form"
            | "textarea"
            | "select"
            | "button"
            | "input"
            | "link"
            | "meta"
            | "base"
            | "applet"
    )
}

fn is_allowed_blog_tag(tag: &str) -> bool {
    matches!(
        tag,
        "h2" | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "p"
            | "br"
            | "hr"
            | "ul"
            | "ol"
            | "li"
            | "strong"
            | "b"
            | "em"
            | "i"
            | "u"
            | "s"
            | "del"
            | "code"
            | "pre"
            | "blockquote"
            | "a"
            | "img"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "figure"
            | "figcaption"
            | "span"
            | "div"
            | "sub"
            | "sup"
            | "mark"
    )
}

fn is_void_blog_tag(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "img")
}

fn escape_html_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_safe_blog_href(raw: &str, allow_mailto_and_hash: bool) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    let lower = compact.to_ascii_lowercase();
    if lower.starts_with("//") {
        return false;
    }
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return true;
    }
    if allow_mailto_and_hash && (lower.starts_with("mailto:") || lower.starts_with('#')) {
        return true;
    }
    trimmed.starts_with('/') && !trimmed.starts_with("//")
}

fn parse_html_attributes(attr_src: &str) -> Vec<(String, String)> {
    let bytes = attr_src.as_bytes();
    let mut idx = 0usize;
    let mut attrs = Vec::new();
    while idx < bytes.len() {
        while idx < bytes.len() && (bytes[idx].is_ascii_whitespace() || bytes[idx] == b'/') {
            idx += 1;
        }
        if idx >= bytes.len() {
            break;
        }
        let name_start = idx;
        while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() && bytes[idx] != b'=' && bytes[idx] != b'/' {
            idx += 1;
        }
        let name = attr_src[name_start..idx].to_ascii_lowercase();
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        let value = if idx < bytes.len() && bytes[idx] == b'=' {
            idx += 1;
            while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
                idx += 1;
            }
            if idx >= bytes.len() {
                String::new()
            } else if bytes[idx] == b'"' || bytes[idx] == b'\'' {
                let quote = bytes[idx];
                idx += 1;
                let val_start = idx;
                while idx < bytes.len() && bytes[idx] != quote {
                    idx += 1;
                }
                let slice = &attr_src[val_start..idx];
                if idx < bytes.len() {
                    idx += 1;
                }
                slice.to_owned()
            } else {
                let val_start = idx;
                while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() {
                    idx += 1;
                }
                attr_src[val_start..idx].to_owned()
            }
        } else {
            String::new()
        };
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
    attrs
}

fn format_allowed_attrs(tag: &str, attr_src: &str) -> String {
    let parsed = parse_html_attributes(attr_src);
    let mut kept = Vec::new();
    let mut needs_noopener = false;

    for (name, val) in parsed {
        if name.starts_with("on") || name == "style" || name == "srcdoc" || name == "formaction" {
            continue;
        }
        match (tag, name.as_str()) {
            ("a", "href") if is_safe_blog_href(&val, true) => {
                kept.push(format!("href=\"{}\"", escape_html_attr(val.trim())));
            }
            ("a", "target") if val.trim() == "_blank" => {
                needs_noopener = true;
                kept.push("target=\"_blank\"".to_owned());
            }
            ("a", "title") | ("img", "alt" | "title") => {
                let trimmed = val.trim();
                if trimmed.chars().count() <= 300 {
                    kept.push(format!("{name}=\"{}\"", escape_html_attr(trimmed)));
                }
            }
            ("img", "src") if is_safe_blog_href(&val, false) => {
                kept.push(format!("src=\"{}\"", escape_html_attr(val.trim())));
            }
            ("img", "width" | "height")
                if !val.trim().is_empty()
                    && val.trim().len() <= 5
                    && val.trim().bytes().all(|b| b.is_ascii_digit()) =>
            {
                kept.push(format!("{name}=\"{}\"", val.trim()));
            }
            ("img", "loading") if matches!(val.trim(), "lazy" | "eager") => {
                kept.push(format!("loading=\"{}\"", val.trim()));
            }
            ("th" | "td", "colspan" | "rowspan") if val.trim().parse::<u16>().is_ok_and(|n| (1..=20).contains(&n)) => {
                kept.push(format!("{name}=\"{}\"", val.trim()));
            }
            ("code" | "pre", "class") => {
                let trimmed = val.trim();
                if !trimmed.is_empty()
                    && trimmed.len() <= 64
                    && trimmed
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b' ')
                {
                    kept.push(format!("class=\"{trimmed}\""));
                }
            }
            _ => {}
        }
    }

    if needs_noopener {
        kept.push("rel=\"noopener noreferrer\"".to_owned());
    }
    if kept.is_empty() {
        String::new()
    } else {
        format!(" {}", kept.join(" "))
    }
}

fn find_tag_end(raw: &str, from: usize) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut i = from;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Strict dependency-free allowlist HTML sanitizer for blog articles and AI-generated HTML.
pub fn sanitize_blog_html(raw: &str) -> String {
    let cleaned = clean_no_em_dash(raw);
    let mut out = String::with_capacity(cleaned.len());
    let mut idx = 0usize;
    let mut danger_depth: usize = 0;
    let mut active_danger_tag: Option<String> = None;

    while idx < cleaned.len() {
        let rest = &cleaned[idx..];
        let Some(rel_lt) = rest.find('<') else {
            if danger_depth == 0 {
                out.push_str(rest);
            }
            break;
        };

        if danger_depth == 0 && rel_lt > 0 {
            out.push_str(&rest[..rel_lt]);
        }
        let tag_start = idx + rel_lt;
        let after_lt = &cleaned[tag_start + 1..];

        if after_lt.starts_with("!--") {
            if let Some(end_comment) = after_lt.find("-->") {
                idx = tag_start + 1 + end_comment + 3;
                continue;
            }
            break;
        }

        if after_lt.starts_with('!') || after_lt.starts_with('?') {
            if let Some(gt) = find_tag_end(&cleaned, tag_start + 1) {
                idx = gt + 1;
                continue;
            }
            break;
        }

        let Some(gt) = find_tag_end(&cleaned, tag_start + 1) else {
            if danger_depth == 0 {
                out.push_str(&escape_html_attr(&cleaned[tag_start..]));
            }
            break;
        };

        let inner = cleaned[tag_start + 1..gt].trim();
        idx = gt + 1;
        if inner.is_empty() {
            continue;
        }

        let (is_closing, tag_body) = if let Some(stripped) = inner.strip_prefix('/') {
            (true, stripped.trim())
        } else {
            (false, inner)
        };

        let name_end = tag_body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(tag_body.len());
        let tag_name = tag_body[..name_end].to_ascii_lowercase();
        let attr_part = tag_body[name_end..].trim();

        if tag_name.is_empty() || !tag_name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            continue;
        }

        if is_dangerous_container_tag(&tag_name) {
            if is_closing {
                if danger_depth > 0 && active_danger_tag.as_deref() == Some(tag_name.as_str()) {
                    danger_depth = danger_depth.saturating_sub(1);
                    if danger_depth == 0 {
                        active_danger_tag = None;
                    }
                }
            } else {
                let self_closed = attr_part.ends_with('/');
                if !self_closed {
                    if active_danger_tag.is_none() {
                        active_danger_tag = Some(tag_name);
                        danger_depth = 1;
                    } else if active_danger_tag.as_deref() == Some(tag_name.as_str()) {
                        danger_depth += 1;
                    }
                }
            }
            continue;
        }

        if danger_depth > 0 || !is_allowed_blog_tag(&tag_name) {
            continue;
        }

        if is_closing {
            if !is_void_blog_tag(&tag_name) {
                out.push_str(&format!("</{tag_name}>"));
            }
        } else {
            let formatted_attrs = format_allowed_attrs(&tag_name, attr_part);
            out.push('<');
            out.push_str(&tag_name);
            out.push_str(&formatted_attrs);
            out.push('>');
        }
    }

    out.trim().to_owned()
}

fn sanitize_generated_html(raw: &str) -> String {
    sanitize_blog_html(raw)
}

pub fn parse_blog_autofill_json(raw_content: &str) -> Result<BlogAutofillDraft, String> {
    let without_think = strip_think_blocks(raw_content);
    let without_fence = strip_markdown_fence(&without_think);
    let candidates = extract_balanced_json_objects(without_fence);

    let parsed = candidates
        .into_iter()
        .rev()
        .find_map(try_parse_json_object)
        .ok_or_else(|| "Model AI tidak mengembalikan JSON artikel blog yang valid.".to_owned())?;

    let take_str = |key: &str, max_len: usize| -> String {
        parsed
            .get(key)
            .and_then(Value::as_str)
            .map(clean_no_em_dash)
            .map(|s| s.chars().take(max_len).collect())
            .unwrap_or_default()
    };

    let raw_title = take_str("title", 140);
    let title = if raw_title.is_empty() {
        "Panduan Teknologi Digital Ekalliptus".to_owned()
    } else {
        raw_title
    };

    let raw_slug = take_str("slug", 120);
    let slug = {
        let s = slugify_portfolio_title(if raw_slug.is_empty() { &title } else { &raw_slug });
        if s.is_empty() {
            "artikel-ekalliptus-digital".to_owned()
        } else {
            s
        }
    };

    let category = {
        let c = take_str("category", 60);
        if c.is_empty() { "Web Development".to_owned() } else { c }
    };

    let description = take_str("description", 320);
    let body_html = parsed
        .get("body_html")
        .and_then(Value::as_str)
        .map(sanitize_generated_html)
        .unwrap_or_default();

    if body_html.chars().count() < 40 {
        return Err("Konten body_html dari AI masih kosong atau terlalu singkat.".to_owned());
    }

    let mut seen = HashSet::new();
    let mut tags = Vec::new();
    if let Some(arr) = parsed.get("tags").and_then(Value::as_array) {
        for item in arr {
            let Some(s) = item.as_str() else {
                continue;
            };
            let cleaned: String = clean_no_em_dash(s).chars().take(40).collect();
            if cleaned.is_empty() || !seen.insert(cleaned.to_ascii_lowercase()) {
                continue;
            }
            tags.push(cleaned);
            if tags.len() >= 8 {
                break;
            }
        }
    }

    let image_alt = {
        let alt = take_str("image_alt", 180);
        if alt.is_empty() { title.clone() } else { alt }
    };
    let seo_meta_title = {
        let mt = take_str("seo_meta_title", 80);
        if mt.is_empty() {
            format!("{} | Ekalliptus Digital", title.chars().take(45).collect::<String>())
        } else {
            mt
        }
    };
    let seo_meta_description = {
        let md = take_str("seo_meta_description", 180);
        if md.is_empty() { description.clone() } else { md }
    };
    let cover_prompt = take_str("cover_prompt", 600);

    Ok(BlogAutofillDraft {
        title,
        slug,
        category,
        description,
        body_html,
        tags,
        image_alt,
        seo_meta_title,
        seo_meta_description,
        cover_prompt,
    })
}

pub fn infer_motif_and_palette(title: &str, category: &str, tags: &[String]) -> (&'static str, &'static str) {
    let hay = format!("{} {} {}", title, category, tags.join(" ")).to_ascii_lowercase();
    if hay.contains("keamanan") || hay.contains("security") || hay.contains("ssl") || hay.contains("proteksi") {
        ("security-shield", "coral")
    } else if hay.contains("marketing") || hay.contains("umkm") || hay.contains("konversi") || hay.contains("profit") {
        ("growth-chart", "emerald")
    } else if hay.contains("mobile") || hay.contains("android") || hay.contains("ios") || hay.contains("pwa") {
        ("mobile-pwa", "violet")
    } else if hay.contains("hosting") || hay.contains("domain") || hay.contains("cloud") || hay.contains("server") {
        ("cloud-server", "teal")
    } else if hay.contains("kecepatan") || hay.contains("speed") || hay.contains("performa") || hay.contains("statis") {
        ("code-speed", "amber")
    } else if hay.contains("ui/ux") || hay.contains("desain") || hay.contains("design") || hay.contains("tren") {
        ("design-system", "violet")
    } else if hay.contains("video") || hay.contains("editing") || hay.contains("multimedia") {
        ("video-studio", "coral")
    } else if hay.contains("seo") || hay.contains("google") || hay.contains("tips") {
        ("seo-compass", "emerald")
    } else {
        ("grid-browser", "sapphire")
    }
}

pub fn default_blog_cover_direction(
    title: &str,
    category: &str,
    description: &str,
    tags: &[String],
    custom_prompt: Option<&str>,
) -> BlogCoverArtDirection {
    let clean_title = clean_no_em_dash(title);
    let headline_src = if clean_title.is_empty() {
        "Insight Digital Ekalliptus".to_owned()
    } else {
        clean_title.clone()
    };
    let headline: String = headline_src.chars().take(72).collect();
    let cat_clean = clean_no_em_dash(if category.trim().is_empty() {
        "Ekalliptus Journal"
    } else {
        category
    });
    let eyebrow: String = cat_clean.chars().take(32).collect();
    let subtitle: String = {
        let base = if !description.trim().is_empty() {
            clean_no_em_dash(description)
        } else {
            format!("Panduan praktis seputar {cat_clean} dari tim studio Ekalliptus Digital.")
        };
        base.chars().take(120).collect()
    };

    let (motif, palette) = infer_motif_and_palette(&headline, &cat_clean, tags);
    let mut chips: Vec<String> = tags
        .iter()
        .map(|t| clean_no_em_dash(t))
        .filter(|t| !t.is_empty())
        .take(3)
        .collect();
    if chips.is_empty() {
        chips.push(eyebrow.clone());
        chips.push("Ekalliptus 2026".to_owned());
    }

    let custom_snippet = custom_prompt.map(clean_no_em_dash).filter(|s| !s.is_empty());
    let image_prompt = match custom_snippet {
        Some(extra) => format!(
            "Clean modern editorial technology blog cover artwork (16:9 widescreen) for article '{}', category '{}'. Visual direction: {}. Sleek architectural composition, deep contrast, subtle grid depth, crisp geometric light accents, no messy overlapping text.",
            headline, cat_clean, extra
        ),
        None => format!(
            "Clean modern editorial technology blog cover artwork (16:9 widescreen) illustrating '{}' in category '{}', motif {}, refined dark-slate studio aesthetic with glowing {} highlights, geometric tech illustration, no messy text overlays.",
            headline, cat_clean, motif, palette
        ),
    };

    BlogCoverArtDirection {
        eyebrow,
        headline: headline.clone(),
        subtitle,
        motif: motif.to_owned(),
        palette: palette.to_owned(),
        accent_chips: chips,
        metric_badge: "EDISI 2026".to_owned(),
        image_alt: format!("Ilustrasi cover artikel: {headline}"),
        image_prompt,
    }
}

pub struct BlogCoverDirectionPromptInput<'a> {
    pub title: &'a str,
    pub category: &'a str,
    pub description: &'a str,
    pub tags: &'a [String],
    pub custom_prompt: Option<&'a str>,
    pub style: Option<&'a str>,
}

pub fn build_blog_cover_direction_messages(
    input: &BlogCoverDirectionPromptInput<'_>,
    custom_system_prompt: &str,
    extra_instructions: Option<&str>,
) -> Vec<AiChatMessage> {
    let base_prompt = if custom_system_prompt.trim().is_empty() {
        DEFAULT_BLOG_COVER_SYSTEM_PROMPT
    } else {
        custom_system_prompt.trim()
    };
    let mut sys_parts = vec![clean_no_em_dash(base_prompt)];
    if let Some(extra) = extra_instructions.map(str::trim).filter(|s| !s.is_empty()) {
        sys_parts.push(format!("Instruksi tambahan admin:\n{}", clean_no_em_dash(extra)));
    }
    let schema = format!(
        r#"Kembalikan HANYA 1 objek JSON valid dengan skema ini:
{{
  "eyebrow": "Label singkat kategori/topik (maks 28 karakter)",
  "headline": "Judul ringkas cover (maks 68 karakter, tegas)",
  "subtitle": "Subjudul 1 kalimat padat (maks 110 karakter)",
  "motif": "Salah satu dari: {}",
  "palette": "Salah satu dari: {}",
  "accent_chips": ["Chip1", "Chip2", "Chip3"],
  "metric_badge": "Badge singkat 2-3 kata (mis. GUIDE 2026 / WEB AUDIT / SEO PRO)",
  "image_alt": "Alt text deskriptif bahasa Indonesia untuk aksesibilitas SEO",
  "image_prompt": "Cinematic minimalist 16:9 editorial tech cover illustration prompt in English (no embedded paragraphs of text)"
}}
DILARANG memakai karakter em dash ("\u2014")."#,
        BLOG_COVER_MOTIFS.join(" | "),
        BLOG_COVER_PALETTES.join(" | ")
    );
    sys_parts.push(schema);

    let mut user_lines = vec![
        format!("Judul Artikel: {}", clean_no_em_dash(input.title)),
        format!(
            "Kategori: {}",
            clean_no_em_dash(if input.category.trim().is_empty() {
                "Web Development"
            } else {
                input.category
            })
        ),
    ];
    if !input.description.trim().is_empty() {
        user_lines.push(format!("Ringkasan: {}", clean_no_em_dash(input.description)));
    }
    if !input.tags.is_empty() {
        user_lines.push(format!("Tags: {}", clean_no_em_dash(&input.tags.join(", "))));
    }
    if let Some(st) = input.style.map(str::trim).filter(|s| !s.is_empty()) {
        user_lines.push(format!("Gaya visual yang diminta: {}", clean_no_em_dash(st)));
    }
    if let Some(cp) = input.custom_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        user_lines.push(format!("Arahan khusus dari penulis: {}", clean_no_em_dash(cp)));
    }

    vec![
        AiChatMessage {
            role: "system".to_owned(),
            content: sys_parts.join("\n"),
        },
        AiChatMessage {
            role: "user".to_owned(),
            content: user_lines.join("\n"),
        },
    ]
}

pub fn parse_blog_cover_direction_json(
    raw_content: &str,
    fallback_title: &str,
    fallback_category: &str,
    fallback_description: &str,
    fallback_tags: &[String],
    custom_prompt: Option<&str>,
) -> BlogCoverArtDirection {
    let fallback = default_blog_cover_direction(
        fallback_title,
        fallback_category,
        fallback_description,
        fallback_tags,
        custom_prompt,
    );

    let without_think = strip_think_blocks(raw_content);
    let without_fence = strip_markdown_fence(&without_think);
    let candidates = extract_balanced_json_objects(without_fence);
    let Some(parsed) = candidates.into_iter().rev().find_map(try_parse_json_object) else {
        return fallback;
    };

    let pick_str = |key: &str, max_len: usize, fb: &str| -> String {
        parsed
            .get(key)
            .and_then(Value::as_str)
            .map(clean_no_em_dash)
            .map(|s| s.chars().take(max_len).collect::<String>())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fb.to_owned())
    };

    let motif = parsed
        .get("motif")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| BLOG_COVER_MOTIFS.contains(&s.as_str()))
        .unwrap_or_else(|| fallback.motif.clone());

    let palette = parsed
        .get("palette")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| BLOG_COVER_PALETTES.contains(&s.as_str()))
        .unwrap_or_else(|| fallback.palette.clone());

    let accent_chips = parsed
        .get("accent_chips")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(clean_no_em_dash)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(24).collect::<String>())
                .take(3)
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.accent_chips.clone());

    BlogCoverArtDirection {
        eyebrow: pick_str("eyebrow", 32, &fallback.eyebrow),
        headline: pick_str("headline", 72, &fallback.headline),
        subtitle: pick_str("subtitle", 120, &fallback.subtitle),
        motif,
        palette,
        accent_chips,
        metric_badge: pick_str("metric_badge", 24, &fallback.metric_badge),
        image_alt: pick_str("image_alt", 180, &fallback.image_alt),
        image_prompt: pick_str("image_prompt", 700, &fallback.image_prompt),
    }
}

fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn wrap_lines(text: &str, max_chars_per_line: usize, max_lines: usize) -> Vec<String> {
    let clean = clean_no_em_dash(text);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in clean.split_whitespace() {
        let next_len = if current.is_empty() {
            word.chars().count()
        } else {
            current.chars().count() + 1 + word.chars().count()
        };
        if next_len > max_chars_per_line && !current.is_empty() {
            lines.push(current);
            if lines.len() >= max_lines {
                return lines;
            }
            current = word.to_owned();
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(clean);
    }
    lines
}

struct CoverColors {
    bg: &'static str,
    surface: &'static str,
    surface_alt: &'static str,
    border: &'static str,
    text_primary: &'static str,
    text_secondary: &'static str,
    accent: &'static str,
    accent_secondary: &'static str,
    accent_soft: &'static str,
    grid_stroke: &'static str,
}

fn cover_colors(palette: &str, theme: &str) -> CoverColors {
    let (accent, accent_secondary, accent_soft_dark, accent_soft_light) = match palette {
        "sapphire" => ("#38BDF8", "#6366F1", "#0F2942", "#E0F2FE"),
        "amber" => ("#FBBF24", "#F97316", "#2E210A", "#FEF3C7"),
        "violet" => ("#A78BFA", "#EC4899", "#24173B", "#EDE9FE"),
        "teal" => ("#2DD4BF", "#0EA5E9", "#0D2B2B", "#CCFBF1"),
        "coral" => ("#FB7185", "#F59E0B", "#32141E", "#FFE4E6"),
        _ => ("#34D399", "#14B8A6", "#0D2D22", "#D1FAE5"),
    };

    if theme == "light" {
        CoverColors {
            bg: "#F8FAF9",
            surface: "#FFFFFF",
            surface_alt: "#EEF3F0",
            border: "#CBD5CE",
            text_primary: "#0F1714",
            text_secondary: "#3B4A43",
            accent: match palette {
                "sapphire" => "#0284C7",
                "amber" => "#D97706",
                "violet" => "#7C3AED",
                "teal" => "#0D9488",
                "coral" => "#E11D48",
                _ => "#059669",
            },
            accent_secondary,
            accent_soft: accent_soft_light,
            grid_stroke: "#DCE4DF",
        }
    } else {
        CoverColors {
            bg: "#090D0C",
            surface: "#111816",
            surface_alt: "#17211E",
            border: "#263631",
            text_primary: "#F3F7F5",
            text_secondary: "#A5B5AE",
            accent,
            accent_secondary,
            accent_soft: accent_soft_dark,
            grid_stroke: "#17201D",
        }
    }
}

fn render_motif_artwork(motif: &str, c: &CoverColors) -> String {
    match motif {
        "growth-chart" => format!(
            r##"
            <rect x="970" y="210" width="490" height="390" rx="22" fill="{}" stroke="{}" stroke-width="2"/>
            <line x1="1015" y1="530" x2="1415" y2="530" stroke="{}" stroke-width="2"/>
            <line x1="1015" y1="450" x2="1415" y2="450" stroke="{}" stroke-width="1.5" stroke-dasharray="6 6"/>
            <line x1="1015" y1="370" x2="1415" y2="370" stroke="{}" stroke-width="1.5" stroke-dasharray="6 6"/>
            <rect x="1035" y="455" width="46" height="75" rx="8" fill="{}"/>
            <rect x="1105" y="410" width="46" height="120" rx="8" fill="{}"/>
            <rect x="1175" y="360" width="46" height="170" rx="8" fill="{}"/>
            <rect x="1245" y="315" width="46" height="215" rx="8" fill="{}"/>
            <rect x="1315" y="265" width="46" height="265" rx="8" fill="{}"/>
            <polyline points="1058,430 1128,390 1198,340 1268,295 1338,245 1405,230" fill="none" stroke="{}" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>
            <circle cx="1405" cy="230" r="10" fill="{}"/>
            "##,
            c.surface_alt,
            c.border,
            c.border,
            c.border,
            c.border,
            c.border,
            c.accent_soft,
            c.accent_secondary,
            c.accent,
            c.accent,
            c.accent,
            c.accent_secondary
        ),
        "security-shield" => format!(
            r##"
            <rect x="970" y="200" width="490" height="410" rx="24" fill="{}" stroke="{}" stroke-width="2"/>
            <path d="M1215 245 L1335 292 V398 C1335 478 1280 538 1215 568 C1150 538 1095 478 1095 398 V292 Z" fill="{}" stroke="{}" stroke-width="4"/>
            <path d="M1215 280 L1302 315 V395 C1302 454 1262 500 1215 524 C1168 500 1128 454 1128 395 V315 Z" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1176" y="388" width="78" height="62" rx="12" fill="{}"/>
            <path d="M1193 388 V366 A22 22 0 0 1 1237 366 V388" fill="none" stroke="{}" stroke-width="7" stroke-linecap="round"/>
            <circle cx="1215" cy="418" r="8" fill="{}"/>
            "##,
            c.surface_alt,
            c.border,
            c.accent_soft,
            c.accent,
            c.surface,
            c.border,
            c.accent,
            c.accent_secondary,
            c.surface
        ),
        "mobile-pwa" => format!(
            r##"
            <rect x="1080" y="165" width="275" height="500" rx="34" fill="{}" stroke="{}" stroke-width="4"/>
            <rect x="1182" y="188" width="72" height="10" rx="5" fill="{}"/>
            <rect x="1110" y="220" width="215" height="92" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1128" y="242" width="110" height="16" rx="8" fill="{}"/>
            <rect x="1128" y="272" width="155" height="12" rx="6" fill="{}"/>
            <rect x="1110" y="332" width="100" height="96" rx="14" fill="{}"/>
            <rect x="1225" y="332" width="100" height="96" rx="14" fill="{}"/>
            <rect x="1110" y="448" width="215" height="64" rx="14" fill="{}"/>
            <rect x="1145" y="544" width="145" height="44" rx="22" fill="{}"/>
            <circle cx="1390" cy="270" r="34" fill="{}" stroke="{}" stroke-width="3"/>
            <path d="M1376 270 L1386 280 L1405 258" fill="none" stroke="{}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
            "##,
            c.surface_alt,
            c.accent,
            c.border,
            c.surface,
            c.border,
            c.accent,
            c.text_secondary,
            c.accent_soft,
            c.surface,
            c.surface,
            c.accent_secondary,
            c.accent_soft,
            c.accent,
            c.accent
        ),
        "cloud-server" => format!(
            r##"
            <rect x="980" y="210" width="470" height="110" rx="18" fill="{}" stroke="{}" stroke-width="2.5"/>
            <circle cx="1032" cy="265" r="14" fill="{}"/>
            <rect x="1068" y="250" width="190" height="14" rx="7" fill="{}"/>
            <rect x="1068" y="274" width="120" height="10" rx="5" fill="{}"/>
            <rect x="1340" y="250" width="76" height="28" rx="14" fill="{}"/>
            <rect x="980" y="346" width="470" height="110" rx="18" fill="{}" stroke="{}" stroke-width="2.5"/>
            <circle cx="1032" cy="401" r="14" fill="{}"/>
            <rect x="1068" y="386" width="220" height="14" rx="7" fill="{}"/>
            <rect x="1068" y="410" width="145" height="10" rx="5" fill="{}"/>
            <rect x="1340" y="386" width="76" height="28" rx="14" fill="{}"/>
            <rect x="980" y="482" width="470" height="110" rx="18" fill="{}" stroke="{}" stroke-width="2.5"/>
            <circle cx="1032" cy="537" r="14" fill="{}"/>
            <rect x="1068" y="522" width="170" height="14" rx="7" fill="{}"/>
            <rect x="1068" y="546" width="130" height="10" rx="5" fill="{}"/>
            "##,
            c.surface_alt,
            c.accent,
            c.accent,
            c.text_primary,
            c.border,
            c.accent_soft,
            c.surface_alt,
            c.border,
            c.accent_secondary,
            c.text_primary,
            c.border,
            c.accent_soft,
            c.surface_alt,
            c.border,
            c.accent,
            c.text_primary,
            c.border
        ),
        "code-speed" => format!(
            r##"
            <rect x="970" y="205" width="490" height="400" rx="22" fill="{}" stroke="{}" stroke-width="2.5"/>
            <circle cx="1014" cy="245" r="7" fill="{}"/>
            <circle cx="1038" cy="245" r="7" fill="{}"/>
            <circle cx="1062" cy="245" r="7" fill="{}"/>
            <line x1="970" y1="278" x2="1460" y2="278" stroke="{}" stroke-width="2"/>
            <rect x="1010" y="312" width="170" height="16" rx="8" fill="{}"/>
            <rect x="1040" y="346" width="280" height="14" rx="7" fill="{}"/>
            <rect x="1040" y="378" width="230" height="14" rx="7" fill="{}"/>
            <rect x="1010" y="410" width="190" height="14" rx="7" fill="{}"/>
            <path d="M1290 485 A86 86 0 1 1 1410 485" fill="none" stroke="{}" stroke-width="14" stroke-linecap="round"/>
            <path d="M1290 485 A86 86 0 1 1 1390 420" fill="none" stroke="{}" stroke-width="14" stroke-linecap="round"/>
            <text x="1350" y="478" text-anchor="middle" font-family="Inter, sans-serif" font-size="30" font-weight="800" fill="{}">99</text>
            "##,
            c.surface_alt,
            c.border,
            c.accent_secondary,
            c.accent,
            c.border,
            c.border,
            c.accent,
            c.text_secondary,
            c.border,
            c.accent_secondary,
            c.border,
            c.accent,
            c.text_primary
        ),
        "design-system" => format!(
            r##"
            <rect x="970" y="195" width="490" height="410" rx="24" fill="{}" stroke="{}" stroke-width="2.5"/>
            <circle cx="1065" cy="285" r="46" fill="{}"/>
            <circle cx="1175" cy="285" r="46" fill="{}"/>
            <circle cx="1285" cy="285" r="46" fill="{}"/>
            <circle cx="1395" cy="285" r="46" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1020" y="366" width="390" height="82" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1044" y="392" width="140" height="16" rx="8" fill="{}"/>
            <rect x="1044" y="420" width="240" height="12" rx="6" fill="{}"/>
            <rect x="1020" y="472" width="185" height="92" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1225" y="472" width="185" height="92" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <path d="M1065 535 L1100 500 L1135 535 Z" fill="{}"/>
            <rect x="1285" y="496" width="64" height="42" rx="10" fill="{}"/>
            "##,
            c.surface_alt,
            c.border,
            c.accent,
            c.accent_secondary,
            c.accent_soft,
            c.surface,
            c.border,
            c.surface,
            c.border,
            c.text_primary,
            c.text_secondary,
            c.surface,
            c.border,
            c.surface,
            c.border,
            c.accent,
            c.accent_secondary
        ),
        "video-studio" => format!(
            r##"
            <rect x="970" y="200" width="490" height="400" rx="24" fill="{}" stroke="{}" stroke-width="2.5"/>
            <rect x="1005" y="232" width="420" height="225" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <circle cx="1215" cy="344" r="44" fill="{}" stroke="{}" stroke-width="2.5"/>
            <polygon points="1202,324 1202,364 1238,344" fill="{}"/>
            <rect x="1005" y="478" width="420" height="42" rx="10" fill="{}" stroke="{}" stroke-width="1.5"/>
            <rect x="1018" y="488" width="120" height="22" rx="6" fill="{}"/>
            <rect x="1148" y="488" width="150" height="22" rx="6" fill="{}"/>
            <rect x="1308" y="488" width="95" height="22" rx="6" fill="{}"/>
            <line x1="1185" y1="468" x2="1185" y2="560" stroke="{}" stroke-width="3"/>
            <rect x="1005" y="534" width="420" height="30" rx="8" fill="{}"/>
            "##,
            c.surface_alt,
            c.border,
            c.surface,
            c.border,
            c.accent_soft,
            c.accent,
            c.accent,
            c.surface,
            c.border,
            c.accent,
            c.accent_secondary,
            c.accent_soft,
            c.accent,
            c.border
        ),
        "seo-compass" => format!(
            r##"
            <rect x="970" y="200" width="490" height="400" rx="24" fill="{}" stroke="{}" stroke-width="2.5"/>
            <rect x="1010" y="236" width="410" height="54" rx="27" fill="{}" stroke="{}" stroke-width="2"/>
            <circle cx="1044" cy="263" r="11" fill="none" stroke="{}" stroke-width="3"/>
            <line x1="1052" y1="271" x2="1062" y2="281" stroke="{}" stroke-width="3" stroke-linecap="round"/>
            <rect x="1078" y="256" width="210" height="14" rx="7" fill="{}"/>
            <rect x="1010" y="316" width="410" height="82" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1034" y="336" width="190" height="14" rx="7" fill="{}"/>
            <rect x="1034" y="362" width="320" height="12" rx="6" fill="{}"/>
            <rect x="1010" y="416" width="410" height="82" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1034" y="436" width="150" height="14" rx="7" fill="{}"/>
            <rect x="1034" y="462" width="280" height="12" rx="6" fill="{}"/>
            <circle cx="1376" cy="536" r="42" fill="{}" stroke="{}" stroke-width="3"/>
            <polygon points="1376,506 1390,536 1376,566 1362,536" fill="{}"/>
            "##,
            c.surface_alt,
            c.border,
            c.surface,
            c.border,
            c.accent,
            c.accent,
            c.text_secondary,
            c.surface,
            c.accent,
            c.accent,
            c.text_secondary,
            c.surface,
            c.border,
            c.accent_secondary,
            c.text_secondary,
            c.accent_soft,
            c.accent,
            c.accent
        ),
        _ => format!(
            r##"
            <rect x="970" y="195" width="490" height="410" rx="24" fill="{}" stroke="{}" stroke-width="2.5"/>
            <rect x="970" y="195" width="490" height="58" rx="24" fill="{}"/>
            <circle cx="1014" cy="224" r="7" fill="{}"/>
            <circle cx="1038" cy="224" r="7" fill="{}"/>
            <circle cx="1062" cy="224" r="7" fill="{}"/>
            <rect x="1008" y="282" width="414" height="122" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1032" y="308" width="190" height="20" rx="10" fill="{}"/>
            <rect x="1032" y="344" width="290" height="14" rx="7" fill="{}"/>
            <rect x="1032" y="370" width="220" height="12" rx="6" fill="{}"/>
            <rect x="1008" y="426" width="196" height="142" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <rect x="1226" y="426" width="196" height="142" rx="16" fill="{}" stroke="{}" stroke-width="2"/>
            <circle cx="1056" cy="472" r="18" fill="{}"/>
            <circle cx="1274" cy="472" r="18" fill="{}"/>
            <rect x="1032" y="510" width="140" height="14" rx="7" fill="{}"/>
            <rect x="1250" y="510" width="140" height="14" rx="7" fill="{}"/>
            "##,
            c.surface_alt,
            c.border,
            c.surface,
            c.accent_secondary,
            c.accent,
            c.border,
            c.surface,
            c.accent,
            c.accent,
            c.text_secondary,
            c.border,
            c.surface,
            c.border,
            c.surface,
            c.border,
            c.accent_soft,
            c.accent_soft,
            c.text_primary,
            c.text_primary
        ),
    }
}

/// Renders a crisp 1600x900 SVG editorial cover artwork from AI art direction metadata.
pub fn render_editorial_blog_svg(dir: &BlogCoverArtDirection, theme: &str) -> String {
    let c = cover_colors(&dir.palette, theme);
    let headline_lines = wrap_lines(&dir.headline, 24, 3);
    let subtitle_lines = wrap_lines(&dir.subtitle, 44, 2);

    let mut headline_svg = String::new();
    for (idx, line) in headline_lines.iter().enumerate() {
        let y = 272 + idx * 64;
        headline_svg.push_str(&format!(
            r##"<text x="110" y="{y}" font-family="'Plus Jakarta Sans', Inter, system-ui, sans-serif" font-size="52" font-weight="800" letter-spacing="-0.02em" fill="{}">{}</text>"##,
            c.text_primary,
            escape_xml(line)
        ));
    }

    let sub_start_y = 272 + headline_lines.len() * 64 + 24;
    let mut subtitle_svg = String::new();
    for (idx, line) in subtitle_lines.iter().enumerate() {
        let y = sub_start_y + idx * 34;
        subtitle_svg.push_str(&format!(
            r##"<text x="110" y="{y}" font-family="Inter, system-ui, sans-serif" font-size="24" font-weight="500" fill="{}">{}</text>"##,
            c.text_secondary,
            escape_xml(line)
        ));
    }

    let chips_y = sub_start_y + subtitle_lines.len() * 34 + 34;
    let mut chips_svg = String::new();
    let mut chip_x = 110usize;
    for chip in dir.accent_chips.iter().take(3) {
        let safe = escape_xml(chip);
        let w = (chip.chars().count().max(4) * 12 + 34).min(240);
        chips_svg.push_str(&format!(
            r##"<rect x="{chip_x}" y="{chips_y}" width="{w}" height="40" rx="20" fill="{}" stroke="{}" stroke-width="1.5"/>
<text x="{}" y="{}" text-anchor="middle" font-family="Inter, system-ui, sans-serif" font-size="16" font-weight="600" fill="{}">{safe}</text>"##,
            c.surface_alt,
            c.border,
            chip_x + w / 2,
            chips_y + 26,
            c.text_primary
        ));
        chip_x += w + 12;
        if chip_x > 760 {
            break;
        }
    }

    let artwork = render_motif_artwork(&dir.motif, &c);
    let badge_w = (dir.metric_badge.chars().count().max(6) * 11 + 36).min(260);
    let badge_x = 1450usize.saturating_sub(badge_w);

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1600 900" width="1600" height="900" role="img" aria-label="{}">
  <defs>
    <pattern id="bgGrid" width="48" height="48" patternUnits="userSpaceOnUse">
      <path d="M 48 0 L 0 0 0 48" fill="none" stroke="{}" stroke-width="1"/>
    </pattern>
    <radialGradient id="glowLeft" cx="18%" cy="22%" r="55%">
      <stop offset="0%" stop-color="{}" stop-opacity="0.22"/>
      <stop offset="100%" stop-color="{}" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="glowRight" cx="82%" cy="62%" r="50%">
      <stop offset="0%" stop-color="{}" stop-opacity="0.20"/>
      <stop offset="100%" stop-color="{}" stop-opacity="0"/>
    </radialGradient>
  </defs>

  <rect width="1600" height="900" fill="{}"/>
  <rect width="1600" height="900" fill="url(#bgGrid)"/>
  <rect width="1600" height="900" fill="url(#glowLeft)"/>
  <rect width="1600" height="900" fill="url(#glowRight)"/>

  <rect x="48" y="48" width="1504" height="804" rx="34" fill="none" stroke="{}" stroke-width="2"/>

  <!-- Eyebrow Pill -->
  <rect x="110" y="138" width="290" height="44" rx="22" fill="{}" stroke="{}" stroke-width="1.5"/>
  <circle cx="138" cy="160" r="6" fill="{}"/>
  <text x="156" y="166" font-family="Inter, system-ui, sans-serif" font-size="16" font-weight="700" letter-spacing="0.06em" fill="{}">{}</text>

  <!-- Headline & Subtitle -->
  {headline_svg}
  {subtitle_svg}
  {chips_svg}

  <!-- Right Studio Showcase Artwork -->
  {artwork}

  <!-- Floating Badge -->
  <rect x="{badge_x}" y="138" width="{badge_w}" height="42" rx="14" fill="{}" stroke="{}" stroke-width="1.5"/>
  <text x="{}" y="165" text-anchor="middle" font-family="monospace" font-size="16" font-weight="700" fill="{}">{}</text>

  <!-- Footer Studio Attribution -->
  <line x1="110" y1="744" x2="1490" y2="744" stroke="{}" stroke-width="1.5"/>
  <circle cx="128" cy="792" r="14" fill="{}"/>
  <text x="156" y="798" font-family="Inter, system-ui, sans-serif" font-size="20" font-weight="700" fill="{}">Ekalliptus Digital Journal</text>
  <text x="1490" y="798" text-anchor="end" font-family="monospace" font-size="18" font-weight="600" fill="{}">ekalliptus.com/id/blog</text>
</svg>"##,
        escape_xml(&dir.image_alt),
        c.grid_stroke,
        c.accent,
        c.bg,
        c.accent_secondary,
        c.bg,
        c.bg,
        c.border,
        c.accent_soft,
        c.accent,
        c.accent,
        c.text_primary,
        escape_xml(&dir.eyebrow.to_ascii_uppercase()),
        c.surface_alt,
        c.accent,
        badge_x + badge_w / 2,
        c.accent,
        escape_xml(&dir.metric_badge),
        c.border,
        c.accent,
        c.text_primary,
        c.text_secondary
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_blog_autofill_json_and_sanitizes_em_dash_and_scripts() {
        let raw = r#"<think>Ok</think>
```json
{
  "title": "Panduan Website — Cepat 2026",
  "slug": "Panduan Website Cepat 2026!",
  "category": "Web Development",
  "description": "Ringkasan artikel — praktis.",
  "body_html": "<h2>Kecepatan</h2><p>Materi — lengkap untuk bisnis digital modern saat ini.</p><script>alert(1)</script>",
  "tags": ["Web", "SEO", "Web"],
  "cover_prompt": "Minimalist server speed visual"
}
```"#;

        let draft = parse_blog_autofill_json(raw).expect("valid blog draft");
        assert_eq!(draft.slug, "panduan-website-cepat-2026");
        assert!(!draft.title.contains('\u{2014}'));
        assert!(!draft.body_html.contains('\u{2014}'));
        assert!(!draft.body_html.contains("<script>"));
        assert_eq!(draft.tags, vec!["Web", "SEO"]);
    }

    #[test]
    fn renders_valid_1600x900_editorial_cover_svg() {
        let dir = default_blog_cover_direction(
            "Strategi Digital Marketing UMKM 2026",
            "Digital Marketing",
            "Panduan meningkatkan penjualan UMKM lewat website dan iklan.",
            &["UMKM".to_owned(), "SEO".to_owned()],
            None,
        );
        let svg = render_editorial_blog_svg(&dir, "dark");
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("viewBox=\"0 0 1600 900\""));
        assert!(svg.contains("Strategi Digital Marketing"));
    }

    #[test]
    fn sanitizes_xss_payloads_while_preserving_valid_blog_markup() {
        let dirty = concat!(
            "<h2>Judul &amp; Panduan</h2>",
            "<p>Paragraf <strong onclick=\"alert(1)\">tebal</strong> dan ",
            "<a href=\"https://ekalliptus.com/id\" target=\"_blank\" onmouseover=\"evil()\">link</a>.</p>",
            "<scr<script>ipt>alert(1)</script><script>alert(2)</script>",
            "<svg/onload=alert(1)><path d='M0 0'/></svg>",
            "<img src=\"x\" onerror=\"alert(1)\">",
            "<img src=\"https://erp-api.ekalliptus.com/api/public/blog/media/1\" alt=\"Cover\" width=\"1600\" height=\"900\">",
            "<a href=\"JaVaScRiPt:alert(1)\">bad</a>",
            "<iframe src=\"https://evil.test\">blocked</iframe>"
        );
        let safe = sanitize_blog_html(dirty);
        assert!(safe.contains("<h2>Judul &amp; Panduan</h2>"));
        assert!(safe.contains("<strong>tebal</strong>"));
        assert!(safe.contains("href=\"https://ekalliptus.com/id\""));
        assert!(safe.contains("rel=\"noopener noreferrer\""));
        assert!(!safe.to_ascii_lowercase().contains("<script"));
        assert!(!safe.to_ascii_lowercase().contains("onerror"));
        assert!(!safe.to_ascii_lowercase().contains("onclick"));
        assert!(!safe.to_ascii_lowercase().contains("onmouseover"));
        assert!(!safe.to_ascii_lowercase().contains("javascript:"));
        assert!(!safe.to_ascii_lowercase().contains("<svg"));
        assert!(!safe.to_ascii_lowercase().contains("<iframe"));
        assert!(safe.contains("<img src=\"https://erp-api.ekalliptus.com/api/public/blog/media/1\" alt=\"Cover\" width=\"1600\" height=\"900\">"));
    }
}
