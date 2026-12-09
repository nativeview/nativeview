//! Document kind detection (magic bytes first, then filename extension) and MIME mapping.

use std::path::Path;

/// Detected logical document format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentKind {
    /// Portable Document Format (`.pdf`).
    Pdf,
    /// Office Open XML Word document (`.docx`).
    Docx,
    /// Plain text, CSV, TSV, JSON, EML, or other unformatted text files.
    PlainText,
    /// Markdown document (`.md`, `.markdown`).
    Markdown,
    /// HTML document (`.html`, `.htm`, `.xhtml`).
    Html,
    /// Rich Text Format (`.rtf`).
    Rtf,
    /// Raster image suitable for OCR (PNG, JPEG, TIFF, HEIC, BMP, WebP, GIF).
    Image,
    /// Unrecognized binary or unknown format.
    Unknown,
}

impl DocumentKind {
    /// Short uppercase human-readable label suitable for UI chips and badges.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Docx => "DOCX",
            Self::PlainText => "TEXT",
            Self::Markdown => "MD",
            Self::Html => "HTML",
            Self::Rtf => "RTF",
            Self::Image => "IMAGE",
            Self::Unknown => "FILE",
        }
    }
}

/// Detects [`DocumentKind`] from magic bytes first, falling back to file extension.
#[must_use]
pub fn detect_kind(name: &str, bytes: &[u8]) -> DocumentKind {
    if let Some(kind) = detect_from_magic(name, bytes) {
        return kind;
    }
    if let Some(kind) = detect_from_extension(name) {
        return kind;
    }
    if looks_like_text(bytes) {
        return DocumentKind::PlainText;
    }
    DocumentKind::Unknown
}

/// Infers a best-effort MIME type for `kind`, inspecting magic bytes and extension for images
/// and structured text types.
#[must_use]
pub fn detect_mime(kind: DocumentKind, name: &str, bytes: &[u8]) -> &'static str {
    let ext = extension_str(name);
    match kind {
        DocumentKind::Pdf => "application/pdf",
        DocumentKind::Docx => {
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        }
        DocumentKind::Markdown => "text/markdown",
        DocumentKind::Html => "text/html",
        DocumentKind::Rtf => "application/rtf",
        DocumentKind::PlainText => match ext {
            Some(e) if e.eq_ignore_ascii_case("csv") => "text/csv",
            Some(e) if e.eq_ignore_ascii_case("tsv") => "text/tab-separated-values",
            Some(e) if e.eq_ignore_ascii_case("json") => "application/json",
            Some(e) if e.eq_ignore_ascii_case("eml") => "message/rfc822",
            _ => "text/plain",
        },
        DocumentKind::Image => detect_image_mime(bytes, ext),
        DocumentKind::Unknown => "application/octet-stream",
    }
}

fn detect_from_magic(name: &str, bytes: &[u8]) -> Option<DocumentKind> {
    if bytes.is_empty() {
        return None;
    }
    if is_pdf_magic(bytes) {
        return Some(DocumentKind::Pdf);
    }
    if is_image_magic(bytes) {
        return Some(DocumentKind::Image);
    }
    if is_zip_magic(bytes) {
        // Distinguish DOCX from generic ZIP archives by inspecting entry names or `.docx` ext.
        if looks_like_docx_zip(bytes)
            || extension_str(name).is_some_and(|e| e.eq_ignore_ascii_case("docx"))
        {
            return Some(DocumentKind::Docx);
        }
        return Some(DocumentKind::Unknown);
    }
    let trimmed = trim_leading_bom_and_ws(bytes);
    if trimmed.starts_with(b"{\\rtf") {
        return Some(DocumentKind::Rtf);
    }
    if is_html_magic(trimmed) {
        return Some(DocumentKind::Html);
    }
    None
}

fn detect_from_extension(name: &str) -> Option<DocumentKind> {
    let ext = extension_str(name)?;
    if ext.eq_ignore_ascii_case("pdf") {
        Some(DocumentKind::Pdf)
    } else if ext.eq_ignore_ascii_case("docx") {
        Some(DocumentKind::Docx)
    } else if ext_in(ext, &["md", "markdown", "mdx"]) {
        Some(DocumentKind::Markdown)
    } else if ext_in(ext, &["html", "htm", "xhtml"]) {
        Some(DocumentKind::Html)
    } else if ext.eq_ignore_ascii_case("rtf") {
        Some(DocumentKind::Rtf)
    } else if ext_in(
        ext,
        &[
            "txt", "text", "csv", "tsv", "json", "eml", "log", "xml", "yaml", "yml", "toml",
            "ini", "cfg",
        ],
    ) {
        Some(DocumentKind::PlainText)
    } else if ext_in(
        ext,
        &[
            "png", "jpg", "jpeg", "tif", "tiff", "heic", "heif", "bmp", "webp", "gif",
        ],
    ) {
        Some(DocumentKind::Image)
    } else {
        None
    }
}

fn extension_str(name: &str) -> Option<&str> {
    Path::new(name).extension().and_then(|e| e.to_str())
}

fn ext_in(ext: &str, candidates: &[&str]) -> bool {
    candidates.iter().any(|c| ext.eq_ignore_ascii_case(c))
}

fn is_pdf_magic(bytes: &[u8]) -> bool {
    let head_len = bytes.len().min(1024);
    bytes[..head_len].windows(5).any(|w| w == b"%PDF-")
}

fn is_zip_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && (bytes.starts_with(b"PK\x03\x04")
            || bytes.starts_with(b"PK\x05\x06")
            || bytes.starts_with(b"PK\x07\x08"))
}

fn looks_like_docx_zip(bytes: &[u8]) -> bool {
    // Fast scan for OOXML markers in local headers or central directory (zero allocation).
    bytes.windows(17).any(|w| w == b"word/document.xml")
        || bytes.windows(19).any(|w| w == b"[Content_Types].xml")
            && bytes.windows(5).any(|w| w == b"word/")
}

fn is_image_magic(bytes: &[u8]) -> bool {
    // PNG
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return true;
    }
    // JPEG
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return true;
    }
    // GIF
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return true;
    }
    // BMP
    if bytes.len() >= 2 && bytes[0] == b'B' && bytes[1] == b'M' && bytes.len() >= 14 {
        return true;
    }
    // TIFF (little-endian or big-endian)
    if bytes.starts_with(&[b'I', b'I', 0x2A, 0x00]) || bytes.starts_with(&[b'M', b'M', 0x00, 0x2A])
    {
        return true;
    }
    // WebP: RIFF....WEBP
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return true;
    }
    // HEIC / HEIF / AVIF ISO BMFF: ....ftyp(heic|heix|hevc|hevx|mif1|msf1)
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if matches!(
            brand,
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1" | b"heim" | b"heis"
        ) {
            return true;
        }
    }
    false
}

fn detect_image_mime(bytes: &[u8], ext: Option<&str>) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return "image/png";
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return "image/jpeg";
    }
    if bytes.starts_with(&[b'I', b'I', 0x2A, 0x00]) || bytes.starts_with(&[b'M', b'M', 0x00, 0x2A])
    {
        return "image/tiff";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return "image/heic";
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if bytes.len() >= 2 && bytes[0] == b'B' && bytes[1] == b'M' {
        return "image/bmp";
    }
    match ext {
        Some(e) if e.eq_ignore_ascii_case("png") => "image/png",
        Some(e) if ext_in(e, &["jpg", "jpeg"]) => "image/jpeg",
        Some(e) if ext_in(e, &["tif", "tiff"]) => "image/tiff",
        Some(e) if ext_in(e, &["heic", "heif"]) => "image/heic",
        Some(e) if e.eq_ignore_ascii_case("bmp") => "image/bmp",
        Some(e) if e.eq_ignore_ascii_case("webp") => "image/webp",
        Some(e) if e.eq_ignore_ascii_case("gif") => "image/gif",
        _ => "image/octet-stream",
    }
}

fn trim_leading_bom_and_ws(mut bytes: &[u8]) -> &[u8] {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        bytes = rest;
    }
    while let Some((&b, rest)) = bytes.split_first() {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn is_html_magic(trimmed: &[u8]) -> bool {
    let prefix_len = trimmed.len().min(64);
    let prefix: String = trimmed[..prefix_len]
        .iter()
        .map(|&b| (b as char).to_ascii_lowercase())
        .collect();
    prefix.starts_with("<!doctype html")
        || prefix.starts_with("<html")
        || prefix.starts_with("<head")
        || prefix.starts_with("<body")
}

fn looks_like_text(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    // UTF-16 BOMs are text.
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let sample = &bytes[..bytes.len().min(4096)];
    let mut control_count = 0usize;
    for &b in sample {
        if b == 0 {
            return false;
        }
        if b < 0x09 || (b > 0x0D && b < 0x20) {
            control_count += 1;
        }
    }
    control_count * 20 <= sample.len()
}
