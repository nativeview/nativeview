//! Build-time Google Fonts CSS2 URL/rule helper, Unicode-range subset planner, and local font
//! CSS/manifest generator ready for `nativeview-web-pack` consumption.

use std::collections::BTreeSet;
use std::path::Path;

use nativeview_abi::ByteLen;
use nativeview_hash::xxh64;

use crate::inspector::{FontInspectError, inspect_font};
use crate::spec::{FontAxis, FontFormat, FontStyle};

/// Canonical ASCII unicode-range descriptor.
pub const UNICODE_RANGE_ASCII: &str = "U+0020-007E";
/// Canonical Basic Latin + Latin-1 Supplement unicode-range descriptor.
pub const UNICODE_RANGE_LATIN: &str = "U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+2000-206F, U+20AC, U+2122, U+FEFF, U+FFFD";
/// Canonical Latin Extended-A/B unicode-range descriptor.
pub const UNICODE_RANGE_LATIN_EXT: &str = "U+0100-02BA, U+02BD-02C5, U+02C7-02CC, U+02CE-02D7, U+02DD-02FF, U+1E00-1EFF";
/// Canonical Cyrillic unicode-range descriptor.
pub const UNICODE_RANGE_CYRILLIC: &str = "U+0301, U+0400-045F, U+0490-0491, U+04B0-04B1, U+2116";
/// Canonical Greek unicode-range descriptor.
pub const UNICODE_RANGE_GREEK: &str = "U+0370-0377, U+037A-037F, U+0384-038A, U+038C, U+038E-03A1, U+03A3-03FF";

/// CSS `font-display` policy emitted into `@font-face` rules and manifests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontDisplayPolicy {
    Auto,
    Block,
    #[default]
    Swap,
    Fallback,
    Optional,
}

impl FontDisplayPolicy {
    /// Returns the CSS `font-display` keyword.
    #[must_use]
    pub const fn as_css(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Block => "block",
            Self::Swap => "swap",
            Self::Fallback => "fallback",
            Self::Optional => "optional",
        }
    }
}

/// Inclusive Unicode scalar range (`start..=end`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnicodeCodepointRange {
    pub start: u32,
    pub end: u32,
}

impl UnicodeCodepointRange {
    /// Returns true if `cp` falls within this range.
    #[must_use]
    pub const fn contains(self, cp: u32) -> bool {
        cp >= self.start && cp <= self.end
    }

    /// Formats the range as a CSS `U+XXXX` or `U+XXXX-YYYY` token.
    #[must_use]
    pub fn to_css_token(self) -> String {
        if self.start == self.end {
            format!("U+{:04X}", self.start)
        } else {
            format!("U+{:04X}-{:04X}", self.start, self.end)
        }
    }
}

/// Computes a minimal sorted CSS `unicode-range` descriptor covering every distinct non-control
/// scalar value appearing in `text`.
#[must_use]
pub fn unicode_range_for_text(text: &str) -> String {
    let mut cps: BTreeSet<u32> = BTreeSet::new();
    for ch in text.chars() {
        let cp = u32::from(ch);
        if cp >= 0x20 {
            cps.insert(cp);
        }
    }
    if cps.is_empty() {
        return String::new();
    }
    let mut ranges: Vec<UnicodeCodepointRange> = Vec::new();
    for cp in cps {
        if let Some(last) = ranges.last_mut()
            && cp == last.end.saturating_add(1)
        {
            last.end = cp;
            continue;
        }
        ranges.push(UnicodeCodepointRange { start: cp, end: cp });
    }
    ranges
        .into_iter()
        .map(UnicodeCodepointRange::to_css_token)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parses a CSS `unicode-range` list (e.g. `"U+0000-00FF, U+0131, U+20??"`) into inclusive ranges.
#[must_use]
pub fn parse_unicode_range_list(spec: &str) -> Vec<UnicodeCodepointRange> {
    let mut out = Vec::new();
    for raw in spec.split(',') {
        let token = raw.trim();
        let Some(body) = token.strip_prefix("U+").or_else(|| token.strip_prefix("u+")) else {
            continue;
        };
        if let Some((a, b)) = body.split_once('-') {
            if let (Ok(start), Ok(end)) = (u32::from_str_radix(a.trim(), 16), u32::from_str_radix(b.trim(), 16))
                && start <= end
            {
                out.push(UnicodeCodepointRange { start, end });
            }
        } else if body.contains('?') {
            let low_str: String = body.chars().map(|c| if c == '?' { '0' } else { c }).collect();
            let high_str: String = body.chars().map(|c| if c == '?' { 'F' } else { c }).collect();
            if let (Ok(start), Ok(end)) = (u32::from_str_radix(&low_str, 16), u32::from_str_radix(&high_str, 16))
                && start <= end
            {
                out.push(UnicodeCodepointRange { start, end });
            }
        } else if let Ok(cp) = u32::from_str_radix(body, 16) {
            out.push(UnicodeCodepointRange { start: cp, end: cp });
        }
    }
    out
}

/// Declarative Google Fonts CSS2 request builder (for build-time fetch & subsetting).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleFontRequest {
    pub family: String,
    /// Discrete weights (e.g. `[400, 600, 700]`) when `weight_range` is `None`.
    pub weights: Vec<u16>,
    /// Variable font weight axis range `(min, max)` (e.g. `Some((100, 900))`).
    pub weight_range: Option<(u16, u16)>,
    pub include_italic: bool,
    pub display: FontDisplayPolicy,
    /// Optional explicit character subset string appended as `&text=...` for aggressive subsetting.
    pub subset_text: Option<String>,
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

impl GoogleFontRequest {
    /// Creates a request for a variable-weight Google Font family.
    #[must_use]
    pub fn variable(family: impl Into<String>, min_weight: u16, max_weight: u16) -> Self {
        Self {
            family: family.into(),
            weights: Vec::new(),
            weight_range: Some((min_weight.min(max_weight), min_weight.max(max_weight))),
            include_italic: false,
            display: FontDisplayPolicy::Swap,
            subset_text: None,
        }
    }

    /// Creates a request for discrete static weights.
    #[must_use]
    pub fn static_weights(family: impl Into<String>, weights: impl Into<Vec<u16>>) -> Self {
        Self {
            family: family.into(),
            weights: weights.into(),
            weight_range: None,
            include_italic: false,
            display: FontDisplayPolicy::Swap,
            subset_text: None,
        }
    }

    /// Builds the canonical Google Fonts CSS2 endpoint URL.
    #[must_use]
    pub fn css2_url(&self) -> String {
        let fam = percent_encode_query(self.family.trim());
        let axis_spec = if let Some((lo, hi)) = self.weight_range {
            if self.include_italic {
                format!(":ital,wght@0,{lo}..{hi};1,{lo}..{hi}")
            } else {
                format!(":wght@{lo}..{hi}")
            }
        } else if !self.weights.is_empty() {
            let mut sorted = self.weights.clone();
            sorted.sort_unstable();
            sorted.dedup();
            if self.include_italic {
                let mut pairs = Vec::with_capacity(sorted.len() * 2);
                for &w in &sorted {
                    pairs.push(format!("0,{w}"));
                }
                for &w in &sorted {
                    pairs.push(format!("1,{w}"));
                }
                format!(":ital,wght@{}", pairs.join(";"))
            } else {
                let list = sorted
                    .into_iter()
                    .map(|w| w.to_string())
                    .collect::<Vec<_>>()
                    .join(";");
                format!(":wght@{list}")
            }
        } else {
            String::new()
        };

        let mut url = format!(
            "https://fonts.googleapis.com/css2?family={fam}{axis_spec}&display={}",
            self.display.as_css()
        );
        if let Some(text) = &self.subset_text {
            let dedup: BTreeSet<char> = text.chars().collect();
            let unique: String = dedup.into_iter().collect();
            if !unique.is_empty() {
                url.push_str("&text=");
                url.push_str(&percent_encode_query(&unique));
            }
        }
        url
    }
}

/// One parsed `@font-face` rule returned by Google Fonts CSS2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleFontFaceRule {
    pub subset: Option<String>,
    pub family: String,
    pub style: String,
    pub weight: String,
    pub display: String,
    pub src_url: String,
    pub format: String,
    pub unicode_range: Option<String>,
}

fn unquote_css(val: &str) -> String {
    let t = val.trim();
    if t.len() >= 2
        && ((t.starts_with('\'') && t.ends_with('\''))
            || (t.starts_with('"') && t.ends_with('"')))
    {
        return t[1..t.len() - 1].to_owned();
    }
    t.to_owned()
}

fn extract_src_url_and_format(src_val: &str) -> (String, String) {
    let url = src_val
        .find("url(")
        .and_then(|start| {
            let rest = &src_val[start + 4..];
            rest.find(')').map(|end| unquote_css(&rest[..end]))
        })
        .unwrap_or_default();
    let format = src_val
        .find("format(")
        .and_then(|start| {
            let rest = &src_val[start + 7..];
            rest.find(')').map(|end| unquote_css(&rest[..end]))
        })
        .unwrap_or_default();
    (url, format)
}

/// Deterministically parses Google Fonts CSS2 `@font-face` blocks (including leading `/* subset */`
/// comments) with zero regex and zero panics.
#[must_use]
pub fn parse_google_fonts_css(css: &str) -> Vec<GoogleFontFaceRule> {
    let mut rules = Vec::new();
    let mut pending_subset: Option<String> = None;
    let mut rest = css;

    while !rest.is_empty() {
        let trimmed = rest.trim_start();
        if let Some(after_open) = trimmed.strip_prefix("/*") {
            let Some(close) = after_open.find("*/") else {
                break;
            };
            let comment = after_open[..close].trim();
            if !comment.is_empty() {
                pending_subset = Some(comment.to_owned());
            }
            rest = &after_open[close + 2..];
            continue;
        }
        let Some(ff_idx) = trimmed.find("@font-face") else {
            break;
        };
        let after_ff = &trimmed[ff_idx + "@font-face".len()..];
        let Some(open) = after_ff.find('{') else {
            break;
        };
        let body_start = &after_ff[open + 1..];
        let Some(close) = body_start.find('}') else {
            break;
        };
        let body = &body_start[..close];
        rest = &body_start[close + 1..];

        let mut family = String::new();
        let mut style = "normal".to_owned();
        let mut weight = "400".to_owned();
        let mut display = "swap".to_owned();
        let mut src_url = String::new();
        let mut format = String::new();
        let mut unicode_range = None;

        for decl in body.split(';') {
            let Some((k, v)) = decl.split_once(':') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("font-family") {
                family = unquote_css(val);
            } else if key.eq_ignore_ascii_case("font-style") {
                style = val.to_owned();
            } else if key.eq_ignore_ascii_case("font-weight") {
                weight = val.to_owned();
            } else if key.eq_ignore_ascii_case("font-display") {
                display = val.to_owned();
            } else if key.eq_ignore_ascii_case("src") {
                (src_url, format) = extract_src_url_and_format(val);
            } else if key.eq_ignore_ascii_case("unicode-range") && !val.is_empty() {
                unicode_range = Some(val.to_owned());
            }
        }
        if !family.is_empty() && !src_url.is_empty() {
            rules.push(GoogleFontFaceRule {
                subset: pending_subset.take(),
                family,
                style,
                weight,
                display,
                src_url,
                format,
                unicode_range,
            });
        } else {
            pending_subset = None;
        }
    }
    rules
}

/// Filters parsed `@font-face` subset rules to only those whose `unicode-range` intersects `text`
/// (rules without a `unicode-range` are always retained).
#[must_use]
pub fn filter_rules_for_text<'a>(
    rules: &'a [GoogleFontFaceRule],
    text: &str,
) -> Vec<&'a GoogleFontFaceRule> {
    let cps: BTreeSet<u32> = text.chars().map(u32::from).collect();
    rules
        .iter()
        .filter(|rule| {
            let Some(range_str) = &rule.unicode_range else {
                return true;
            };
            let ranges = parse_unicode_range_list(range_str);
            ranges.is_empty() || cps.iter().any(|&cp| ranges.iter().any(|r| r.contains(cp)))
        })
        .collect()
}

/// One resolved font face entry in a build-time [`FontManifest`], aligned 1:1 with
/// `nativeview-web-pack::FontAssetSpec`.
#[derive(Debug, Clone, PartialEq)]
pub struct FontManifestEntry {
    pub family: String,
    pub source_path: String,
    pub public_url: String,
    pub format: FontFormat,
    pub css_format: String,
    pub mime: String,
    pub weight: String,
    pub style: String,
    pub display: FontDisplayPolicy,
    pub critical: bool,
    pub unicode_range: Option<String>,
    pub byte_len: ByteLen,
    pub content_hash: String,
    pub axes: Vec<FontAxis>,
}

fn css_format_and_mime(fmt: FontFormat) -> (&'static str, &'static str) {
    match fmt {
        FontFormat::Woff2 => ("woff2", "font/woff2"),
        FontFormat::Woff => ("woff", "font/woff"),
        FontFormat::OpenType => ("opentype", "font/otf"),
        FontFormat::TrueType | FontFormat::TrueTypeCollection | FontFormat::Unknown => {
            ("truetype", "font/ttf")
        }
    }
}

fn css_style_str(style: FontStyle) -> &'static str {
    match style {
        FontStyle::Normal => "normal",
        FontStyle::Italic => "italic",
        FontStyle::Oblique => "oblique",
    }
}

/// Build-time font manifest ready for `nativeview-web-pack` CSS & preload emission.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FontManifest {
    pub entries: Vec<FontManifestEntry>,
}

impl FontManifest {
    /// Inspects raw font bytes and appends an auto-enriched [`FontManifestEntry`].
    /// Variable `wght` axes automatically produce `"<min> <max>"` CSS weight descriptors.
    #[allow(clippy::too_many_arguments)]
    pub fn add_bytes(
        &mut self,
        fallback_family: &str,
        source_path: impl Into<String>,
        public_url: impl Into<String>,
        bytes: &[u8],
        critical: bool,
        display: FontDisplayPolicy,
        unicode_range: Option<String>,
    ) -> Result<&FontManifestEntry, FontInspectError> {
        let meta = inspect_font(bytes)?;
        let family = if meta.family.is_empty() {
            fallback_family.trim().to_owned()
        } else {
            meta.family
        };
        let weight = meta
            .axes
            .iter()
            .find(|a| a.tag == "wght")
            .map(|a| format!("{} {}", a.min_value.round() as u16, a.max_value.round() as u16))
            .unwrap_or_else(|| meta.weight.to_string());
        let (css_fmt, mime) = css_format_and_mime(meta.format);
        let hash = format!("{:016x}", xxh64(bytes, 0));
        self.entries.push(FontManifestEntry {
            family,
            source_path: source_path.into(),
            public_url: public_url.into(),
            format: meta.format,
            css_format: css_fmt.to_owned(),
            mime: mime.to_owned(),
            weight,
            style: css_style_str(meta.style).to_owned(),
            display,
            critical,
            unicode_range,
            byte_len: ByteLen(u32::try_from(bytes.len()).unwrap_or(u32::MAX)),
            content_hash: hash,
            axes: meta.axes,
        });
        let idx = self.entries.len() - 1;
        Ok(&self.entries[idx])
    }

    /// Reads a local font file from disk and adds it via [`Self::add_bytes`].
    pub fn add_local_file(
        &mut self,
        path: &Path,
        public_url: impl Into<String>,
        critical: bool,
        display: FontDisplayPolicy,
        unicode_range: Option<String>,
    ) -> Result<&FontManifestEntry, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("failed to read font {}: {e}", path.display()))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown");
        self.add_bytes(
            stem,
            path.to_string_lossy().into_owned(),
            public_url,
            &bytes,
            critical,
            display,
            unicode_range,
        )
        .map_err(|e| format!("failed to inspect font {}: {e:?}", path.display()))
    }

    /// Emits deterministic CSS `@font-face` declarations for every entry in the manifest.
    /// Escapes strings/URLs per CSS Syntax Level 3 and canonicalizes `unicode-range` tokens so
    /// untrusted family names, URLs, or ranges cannot inject CSS rules or break out of `<style>`.
    #[must_use]
    pub fn render_css(&self) -> String {
        use std::fmt::Write as _;
        fn escape_css_quoted(s: &str) -> String {
            let mut out = String::with_capacity(s.len());
            for ch in s.chars() {
                if ch.is_control() {
                    continue;
                }
                match ch {
                    '\\' => out.push_str("\\\\"),
                    '\'' => out.push_str("\\'"),
                    '"' => out.push_str("\\\""),
                    '{' => out.push_str("\\7b "),
                    '}' => out.push_str("\\7d "),
                    ';' => out.push_str("\\3b "),
                    '<' => out.push_str("\\3c "),
                    '>' => out.push_str("\\3e "),
                    '(' => out.push_str("\\28 "),
                    ')' => out.push_str("\\29 "),
                    c => out.push(c),
                }
            }
            out
        }
        let mut out = String::new();
        for e in &self.entries {
            let _ = writeln!(out, "@font-face {{");
            let _ = writeln!(out, "  font-family: '{}';", escape_css_quoted(&e.family));
            let _ = writeln!(
                out,
                "  src: url('{}') format('{}');",
                escape_css_quoted(&e.public_url),
                escape_css_quoted(&e.css_format)
            );
            let _ = writeln!(out, "  font-weight: {};", e.weight);
            let _ = writeln!(out, "  font-style: {};", e.style);
            let _ = writeln!(out, "  font-display: {};", e.display.as_css());
            if let Some(ur) = &e.unicode_range {
                let canonical = parse_unicode_range_list(ur)
                    .into_iter()
                    .map(UnicodeCodepointRange::to_css_token)
                    .collect::<Vec<_>>()
                    .join(", ");
                if !canonical.is_empty() {
                    let _ = writeln!(out, "  unicode-range: {canonical};");
                }
            }
            let _ = writeln!(out, "}}");
        }
        out
    }

    /// Emits `<link rel="preload" as="font" ... crossorigin>` tags for critical entries with
    /// HTML-attribute escaping on `href` and `type`.
    #[must_use]
    pub fn render_preload_links(&self) -> String {
        use std::fmt::Write as _;
        fn escape_html_attr(s: &str) -> String {
            let mut out = String::with_capacity(s.len());
            for ch in s.chars() {
                if ch.is_control() {
                    continue;
                }
                match ch {
                    '&' => out.push_str("&amp;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&#39;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    c => out.push(c),
                }
            }
            out
        }
        let mut out = String::new();
        for e in self.entries.iter().filter(|e| e.critical) {
            let _ = writeln!(
                out,
                "<link rel=\"preload\" as=\"font\" href=\"{}\" type=\"{}\" crossorigin>",
                escape_html_attr(&e.public_url),
                escape_html_attr(&e.mime)
            );
        }
        out
    }

    /// Emits a deterministic JSON manifest string without pulling in `serde`.
    #[must_use]
    pub fn to_json(&self) -> String {
        use std::fmt::Write as _;
        fn esc(s: &str) -> String {
            let mut o = String::with_capacity(s.len());
            for ch in s.chars() {
                match ch {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    '\r' => o.push_str("\\r"),
                    '\t' => o.push_str("\\t"),
                    c => o.push(c),
                }
            }
            o
        }
        let mut out = String::from("{\"fonts\":[");
        for (i, e) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"family\":\"{}\",\"source_path\":\"{}\",\"public_url\":\"{}\",\"format\":\"{}\",\"mime\":\"{}\",\"weight\":\"{}\",\"style\":\"{}\",\"display\":\"{}\",\"critical\":{},\"byte_len\":{},\"content_hash\":\"{}\"",
                esc(&e.family),
                esc(&e.source_path),
                esc(&e.public_url),
                esc(&e.css_format),
                esc(&e.mime),
                esc(&e.weight),
                esc(&e.style),
                e.display.as_css(),
                e.critical,
                e.byte_len.0,
                e.content_hash
            );
            if let Some(ur) = &e.unicode_range {
                let _ = write!(out, ",\"unicode_range\":\"{}\"", esc(ur));
            }
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}
