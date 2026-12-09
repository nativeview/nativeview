//! Text decoding (UTF-8, UTF-16 BOM, Windows-1252/Latin-1), HTML stripping, RTF decoding,
//! and bounded UTF-8 truncation.

/// Decodes arbitrary text bytes into UTF-8, handling UTF-8 BOM, UTF-16LE/BE BOM, and
/// Windows-1252 / Latin-1 fallback while stripping embedded NUL bytes.
pub fn decode_text_bytes(bytes: &[u8], warnings: &mut Vec<String>) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return decode_utf8_or_win1252(rest, warnings);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, true, warnings);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, false, warnings);
    }
    decode_utf8_or_win1252(bytes, warnings)
}

fn decode_utf8_or_win1252(bytes: &[u8], warnings: &mut Vec<String>) -> String {
    let raw = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            warnings.push("input was not valid UTF-8; decoded using Windows-1252 fallback".into());
            bytes.iter().map(|&b| decode_win1252_byte(b)).collect()
        }
    };
    strip_nuls(raw, warnings)
}

fn decode_utf16(bytes: &[u8], little_endian: bool, warnings: &mut Vec<String>) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let (pairs, remainder) = bytes.as_chunks::<2>();
    for &pair in pairs {
        let u = if little_endian {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        };
        units.push(u);
    }
    if !remainder.is_empty() {
        warnings.push("trailing odd byte in UTF-16 stream was ignored".into());
    }
    let decoded = String::from_utf16_lossy(&units);
    strip_nuls(decoded, warnings)
}

fn strip_nuls(s: String, warnings: &mut Vec<String>) -> String {
    if s.contains('\0') {
        warnings.push("stripped embedded NUL bytes from text output".into());
        s.replace('\0', "")
    } else {
        s
    }
}

/// Decodes a single Windows-1252 byte to its Unicode scalar value (superset of ISO-8859-1).
#[must_use]
pub fn decode_win1252_byte(b: u8) -> char {
    match b {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        _ => char::from(b),
    }
}

/// Converts HTML markup into readable plain text, dropping `<script>`, `<style>`, `<head>`,
/// `<noscript>` blocks, inserting line breaks on block boundaries, and decoding HTML entities.
#[must_use]
pub fn extract_html_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut skip_tag: Option<&'static str> = None;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // HTML comment <!-- ... -->
            if html[i..].starts_with("<!--") {
                if let Some(end) = html[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                    continue;
                }
                break;
            }
            let Some(close_rel) = html[i..].find('>') else {
                break;
            };
            let tag_inner = html[i + 1..i + close_rel].trim();
            i += close_rel + 1;

            let (is_closing, name_src) = match tag_inner.strip_prefix('/') {
                Some(rest) => (true, rest.trim_start()),
                None => (false, tag_inner),
            };
            let tag_name: String = name_src
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
                .map(|c| c.to_ascii_lowercase())
                .collect();

            if let Some(active_skip) = skip_tag {
                if is_closing && tag_name == active_skip {
                    skip_tag = None;
                }
                continue;
            }

            if !is_closing {
                match tag_name.as_str() {
                    "script" => {
                        skip_tag = Some("script");
                        continue;
                    }
                    "style" => {
                        skip_tag = Some("style");
                        continue;
                    }
                    "noscript" => {
                        skip_tag = Some("noscript");
                        continue;
                    }
                    "head" => {
                        skip_tag = Some("head");
                        continue;
                    }
                    "br" => {
                        out.push('\n');
                        continue;
                    }
                    "li" => {
                        push_newline(&mut out);
                        out.push_str("- ");
                        continue;
                    }
                    _ => {}
                }
            }

            if is_html_block_tag(&tag_name) {
                push_newline(&mut out);
            } else if (tag_name == "td" || tag_name == "th") && is_closing {
                out.push('\t');
            }
            continue;
        }

        if skip_tag.is_some() {
            i += 1;
            continue;
        }

        if bytes[i] == b'&'
            && let Some((decoded, consumed)) = decode_html_entity(&html[i..])
        {
            out.push_str(&decoded);
            i += consumed;
            continue;
        }

        let Some(ch) = html[i..].chars().next() else {
            break;
        };
        if ch == '\r' {
            i += 1;
            continue;
        }
        if ch == '\n' || ch == '\t' {
            if !out.ends_with([' ', '\n', '\t']) {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
        i += ch.len_utf8();
    }

    normalize_whitespace(&out)
}

fn is_html_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "aside"
            | "nav"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "tr"
            | "table"
            | "blockquote"
            | "pre"
            | "hr"
    )
}

fn decode_html_entity(s: &str) -> Option<(String, usize)> {
    let semi = s[1..s.len().min(16)].find(';')?;
    let entity = &s[1..1 + semi];
    let consumed = semi + 2;
    if let Some(num) = entity.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        let ch = char::from_u32(code)?;
        return Some((ch.to_string(), consumed));
    }
    let mapped = match entity {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "sect" => "§",
        "euro" => "€",
        "ndash" => "–",
        "mdash" => "—",
        "hellip" => "…",
        "laquo" => "«",
        "raquo" => "»",
        "bdquo" => "„",
        "ldquo" => "“",
        "rdquo" => "”",
        "auml" => "ä",
        "ouml" => "ö",
        "uuml" => "ü",
        "Auml" => "Ä",
        "Ouml" => "Ö",
        "Uuml" => "Ü",
        "szlig" => "ß",
        "copy" => "©",
        "reg" => "®",
        _ => return None,
    };
    Some((mapped.to_owned(), consumed))
}

/// Converts Rich Text Format (RTF) into readable plain text, skipping metadata/font/color
/// destinations and decoding control words, `\'hh` Windows-1252 escapes, and `\uN` Unicode escapes.
#[must_use]
pub fn extract_rtf_text(rtf: &str) -> String {
    #[derive(Clone, Copy)]
    struct RtfState {
        uc: usize,
        skip: bool,
    }

    let bytes = rtf.as_bytes();
    let mut stack: Vec<RtfState> = Vec::new();
    let mut state = RtfState { uc: 1, skip: false };
    let mut out = String::with_capacity(rtf.len() / 2);
    let mut i = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                stack.push(state);
                i += 1;
            }
            b'}' => {
                state = stack.pop().unwrap_or(RtfState { uc: 1, skip: false });
                i += 1;
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                let next = bytes[i];
                match next {
                    b'\\' | b'{' | b'}' => {
                        if !state.skip {
                            out.push(char::from(next));
                        }
                        i += 1;
                    }
                    b'*' => {
                        // Ignorable destination group `{\*\...}`.
                        state.skip = true;
                        i += 1;
                    }
                    b'~' => {
                        if !state.skip {
                            out.push(' ');
                        }
                        i += 1;
                    }
                    b'-' | b'_' => {
                        if !state.skip && next == b'_' {
                            out.push('-');
                        }
                        i += 1;
                    }
                    b'\'' => {
                        // Hex byte escape \'hh
                        if i + 2 < bytes.len() {
                            let hex = &rtf[i + 1..i + 3];
                            if let Ok(val) = u8::from_str_radix(hex, 16)
                                && !state.skip
                            {
                                out.push(decode_win1252_byte(val));
                            }
                            i += 3;
                        } else {
                            i += 1;
                        }
                    }
                    b'\r' | b'\n' => {
                        if !state.skip {
                            out.push('\n');
                        }
                        i += 1;
                    }
                    b if b.is_ascii_alphabetic() => {
                        let start = i;
                        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let word = &rtf[start..i];
                        let num_start = i;
                        if i < bytes.len() && (bytes[i] == b'-' || bytes[i].is_ascii_digit()) {
                            i += 1;
                            while i < bytes.len() && bytes[i].is_ascii_digit() {
                                i += 1;
                            }
                        }
                        let param: Option<i32> = if i > num_start {
                            rtf[num_start..i].parse::<i32>().ok()
                        } else {
                            None
                        };
                        if i < bytes.len() && bytes[i] == b' ' {
                            i += 1;
                        }

                        if matches!(
                            word,
                            "fonttbl"
                                | "colortbl"
                                | "stylesheet"
                                | "info"
                                | "pict"
                                | "object"
                                | "header"
                                | "footer"
                                | "listtable"
                                | "listoverridetable"
                                | "revtbl"
                                | "rsidtbl"
                                | "generator"
                                | "mmathPr"
                        ) {
                            state.skip = true;
                            continue;
                        }
                        if word == "uc" {
                            if let Some(n) = param
                                && n >= 0
                            {
                                state.uc = (n as usize).min(16);
                            }
                            continue;
                        }
                        if state.skip {
                            continue;
                        }
                        match word {
                            "par" | "line" => out.push('\n'),
                            "tab" => out.push('\t'),
                            "emdash" => out.push('—'),
                            "endash" => out.push('–'),
                            "lquote" => out.push('‘'),
                            "rquote" => out.push('’'),
                            "ldblquote" => out.push('“'),
                            "rdblquote" => out.push('”'),
                            "bullet" => out.push('•'),
                            "u" => {
                                if let Some(raw) = param {
                                    let code = if raw < 0 {
                                        (raw + 65536) as u32
                                    } else {
                                        raw as u32
                                    };
                                    if let Some(ch) = char::from_u32(code) {
                                        out.push(ch);
                                    }
                                    // Skip `state.uc` fallback replacement tokens.
                                    for _ in 0..state.uc {
                                        if i >= bytes.len() || bytes[i] == b'{' || bytes[i] == b'}' {
                                            break;
                                        }
                                        if bytes[i] == b'\\'
                                            && i + 3 < bytes.len()
                                            && bytes[i + 1] == b'\''
                                        {
                                            i += 4;
                                        } else {
                                            i += 1;
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
            _ => {
                let Some(ch) = rtf[i..].chars().next() else {
                    break;
                };
                if !state.skip {
                    out.push(ch);
                }
                i += ch.len_utf8();
            }
        }
    }

    normalize_whitespace(&out)
}

fn push_newline(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

/// Normalizes CRLF/CR line endings, collapses excess blank lines, and trims outer whitespace.
#[must_use]
pub fn normalize_whitespace(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut consecutive_blank = 0u32;
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            if !out.is_empty() && consecutive_blank == 0 {
                out.push('\n');
                consecutive_blank += 1;
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
            consecutive_blank = 0;
        }
    }
    out.trim().to_owned()
}

/// Truncates `text` to at most `max_chars` Unicode scalar values. Returns `(text, truncated)`.
#[must_use]
pub fn truncate_chars(text: String, max_chars: usize) -> (String, bool) {
    if max_chars == 0 {
        return (text, false);
    }
    for (count, (byte_idx, _)) in text.char_indices().enumerate() {
        if count == max_chars {
            return (text[..byte_idx].to_owned(), true);
        }
    }
    (text, false)
}
