//! UTF-16 length-prefixed `NV_WEB_SNAPSHOT` and zero-dependency RFC 4648 base64 `NV_WEB_STATE`
//! envelope codecs.

use core::fmt::Write as _;

use crate::snapshot::{WebSnapshotPayload, SNAPSHOT_ENVELOPE_MAGIC, STATE_ENVELOPE_MAGIC};

const B64_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

impl WebSnapshotPayload {
    /// Encodes the payload into a compact, UTF-16 length-prefixed `NV_WEB_SNAPSHOT` envelope:
    /// `NV_WEB_SNAPSHOT|<ver>|<hash16>|<scrolls>|<hashes_u16>|<base_u16>|<style_u16>|<html_u16>\n<payload>`.
    pub fn encode_envelope(&self) -> String {
        let hashes_csv = self.rule_hashes.join(",");
        let mut scrolls = String::new();
        for &(sv_idx, top) in &self.scroll_offsets {
            if top == 0 {
                continue;
            }
            if !scrolls.is_empty() {
                scrolls.push(';');
            }
            let _ = write!(&mut scrolls, "{sv_idx}:{top}");
        }
        let hl = utf16_len(&hashes_csv);
        let bl = utf16_len(&self.base_css);
        let sl = utf16_len(&self.style_css);
        let ml = utf16_len(&self.html);

        let mut out = String::with_capacity(
            SNAPSHOT_ENVELOPE_MAGIC.len()
                + scrolls.len()
                + 80
                + hashes_csv.len()
                + self.base_css.len()
                + self.style_css.len()
                + self.html.len(),
        );
        let _ = writeln!(
            &mut out,
            "{SNAPSHOT_ENVELOPE_MAGIC}|{}|{:016x}|{scrolls}|{hl}|{bl}|{sl}|{ml}",
            self.schema_version, self.root_hash
        );
        out.push_str(&hashes_csv);
        out.push_str(&self.base_css);
        out.push_str(&self.style_css);
        out.push_str(&self.html);
        out
    }

    /// Strictly decodes an `NV_WEB_SNAPSHOT` envelope, rejecting schema mismatches, corruption, or truncation.
    pub fn decode_envelope(raw: &str, expected_schema_version: u32) -> Option<Self> {
        let rest = raw.strip_prefix(SNAPSHOT_ENVELOPE_MAGIC)?.strip_prefix('|')?;
        let nl = rest.find('\n')?;
        let header = &rest[..nl];
        let body = &rest[nl + 1..];

        let mut parts = header.split('|');
        let ver: u32 = parts.next()?.parse().ok()?;
        if ver != expected_schema_version {
            return None;
        }
        let root_hash = u64::from_str_radix(parts.next()?, 16).ok()?;
        let scrolls_raw = parts.next()?;
        let hl: usize = parts.next()?.parse().ok()?;
        let bl: usize = parts.next()?.parse().ok()?;
        let sl: usize = parts.next()?.parse().ok()?;
        let ml: usize = parts.next()?.parse().ok()?;
        if parts.next().is_some() || ml == 0 {
            return None;
        }

        let (hashes_csv, rem) = split_utf16_prefix(body, hl)?;
        let (base_css, rem) = split_utf16_prefix(rem, bl)?;
        let (style_css, rem) = split_utf16_prefix(rem, sl)?;
        let (html, trailing) = split_utf16_prefix(rem, ml)?;
        if !trailing.is_empty() || html.is_empty() {
            return None;
        }

        let mut scroll_offsets = Vec::new();
        if !scrolls_raw.is_empty() {
            for item in scrolls_raw.split(';') {
                let (idx_s, top_s) = item.split_once(':')?;
                let idx: u32 = idx_s.parse().ok()?;
                let top: u32 = top_s.parse().ok()?;
                scroll_offsets.push((idx, top));
            }
        }

        let rule_hashes = if hashes_csv.is_empty() {
            Vec::new()
        } else {
            hashes_csv
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };

        Some(Self {
            schema_version: ver,
            root_hash,
            base_css: base_css.to_owned(),
            style_css: style_css.to_owned(),
            rule_hashes,
            html: html.to_owned(),
            scroll_offsets,
        })
    }
}

#[inline]
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn split_utf16_prefix(s: &str, count: usize) -> Option<(&str, &str)> {
    if count == 0 {
        return Some(("", s));
    }
    let mut seen = 0usize;
    for (byte_idx, ch) in s.char_indices() {
        seen += ch.len_utf16();
        if seen == count {
            let split = byte_idx + ch.len_utf8();
            return Some((&s[..split], &s[split..]));
        }
        if seen > count {
            return None;
        }
    }
    None
}

fn encode_base64_standard(input: &[u8], out: &mut String) {
    let mut chunks = input.chunks_exact(3);
    for chunk in &mut chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(B64_TABLE[(n & 0x3f) as usize] as char);
    }
    match chunks.remainder() {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push_str("==");
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
}

#[inline]
const fn decode_b64_char(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64_standard(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let pad = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let out_len = (bytes.len() / 4) * 3 - pad;
    let mut out = Vec::with_capacity(out_len);
    let full_chunks = if pad == 0 { bytes.len() } else { bytes.len() - 4 };
    for chunk in bytes[..full_chunks].chunks_exact(4) {
        let v0 = decode_b64_char(chunk[0])?;
        let v1 = decode_b64_char(chunk[1])?;
        let v2 = decode_b64_char(chunk[2])?;
        let v3 = decode_b64_char(chunk[3])?;
        out.push((v0 << 2) | (v1 >> 4));
        out.push((v1 << 4) | (v2 >> 2));
        out.push((v2 << 6) | v3);
    }
    if pad > 0 {
        let last = &bytes[full_chunks..];
        let v0 = decode_b64_char(last[0])?;
        let v1 = decode_b64_char(last[1])?;
        if pad == 2 {
            if (v1 & 0x0f) != 0 {
                return None;
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else {
            let v2 = decode_b64_char(last[2])?;
            if (v2 & 0x03) != 0 {
                return None;
            }
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
        }
    }
    Some(out)
}

/// Encodes binary application state bytes into a versioned `NV_WEB_STATE`
/// base64 envelope suitable for UTF-16 `localStorage`.
pub fn encode_state_envelope(schema_version: u32, bytes: &[u8]) -> String {
    let mut out = String::with_capacity(
        STATE_ENVELOPE_MAGIC.len() + 12 + (bytes.len().div_ceil(3) * 4),
    );
    let _ = write!(&mut out, "{STATE_ENVELOPE_MAGIC}|{schema_version}|");
    encode_base64_standard(bytes, &mut out);
    out
}

/// Decodes and validates a versioned `NV_WEB_STATE` binary state envelope.
pub fn decode_state_envelope(raw: &str, expected_schema_version: u32) -> Option<Vec<u8>> {
    let rest = raw.strip_prefix(STATE_ENVELOPE_MAGIC)?.strip_prefix('|')?;
    let (ver_s, b64) = rest.split_once('|')?;
    let ver: u32 = ver_s.parse().ok()?;
    if ver != expected_schema_version {
        return None;
    }
    decode_base64_standard(b64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_standard_matches_rfc4648_vectors_and_rejects_malformed() {
        for (plain, encoded) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
            (&[0x00, 0xff, 0xfb, 0x3e, 0x7f, 0x80], "AP/7Pn+A"),
        ] {
            let mut buf = String::new();
            encode_base64_standard(plain, &mut buf);
            assert_eq!(buf, encoded);
            assert_eq!(decode_base64_standard(encoded).as_deref(), Some(plain));
        }
        // Round-trip all byte values across all mod-3 lengths.
        let all_bytes: Vec<u8> = (0u8..=255).collect();
        for len in 0..=32 {
            let slice = &all_bytes[..len];
            let env = encode_state_envelope(7, slice);
            assert_eq!(decode_state_envelope(&env, 7).as_deref(), Some(slice));
        }
        for bad in [
            "Z",
            "Zg",
            "Zg=",
            "====",
            "A===",
            "AA=A",
            "AA==AAAA",
            "AB==",   // non-zero trailing 4 bits
            "AAB=",   // non-zero trailing 2 bits
            "Zm9!",   // invalid alphabet
            "Zm9\n",  // whitespace rejected
        ] {
            assert_eq!(decode_base64_standard(bad), None, "expected reject for {bad:?}");
        }
    }
}
