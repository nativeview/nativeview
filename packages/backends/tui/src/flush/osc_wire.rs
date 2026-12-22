//! Zero-allocation ANSI/OSC wire encoders for [`super::chrome`] (`OSC 0`, `OSC 9;4`, `OSC 7501`,
//! and `OSC 7577`).
//!
//! Wire formats match upstream `charmbracelet/x/ansi` and Rex specifications byte-for-byte:
//! - `OSC 0`: `ESC ] 0 ; <sanitized-title> ESC \` (control chars stripped, UTF-8 capped at 256 B).
//! - `OSC 9;4`: `ESC ] 9 ; 4 ; <state>[;<0..=100>] ESC \`.
//! - `OSC 7501`: `ESC ] 7501 ; state=<state>[:id=<id>][:kind=<kind>][:progress=<0..=100>][:app=<app>][:title=<b64>][:msg=<b64>] BEL`.
//! - `OSC 7577`: `ESC ] 7577 ; pid=<pid>:time=<unix>:(argv=<b64,...>[:cwd=<b64>]|clear=1):mac=<sha256-hex> BEL`
//!   where `mac = sha256(body + ":" + OSC7577_TOKEN)` (plain SHA-256 per spec, not HMAC).

use std::path::Path;

use base64::engine::general_purpose::STANDARD as BASE64_STD;
use base64::Engine as _;
use sha2::{Digest, Sha256};

use super::chrome::{Osc94Indicator, ProgramResume, ProgramStatus, ProgramStatusState};
use super::cursor::push_u8_ascii;
use crate::cell::CellAttrs;
use crate::color::TermColor;

const MAX_TITLE_BYTES: usize = 256;
const PROGRAM_STATUS_MAX_TITLE: usize = 192;
const PROGRAM_STATUS_MAX_MESSAGE: usize = 2048;
/// Base64 length of 2048 bytes: `ceil(2048 / 3) * 4 = 2732`.
const PROGRAM_STATUS_MAX_B64: usize = 2732;
const PROGRAM_RESUME_MAX_LEN: usize = 2048;
const PROGRAM_RESUME_MAX_ARGS: usize = 64;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// Writes `OSC 0;<sanitized>\x1b\\` (stripping control characters `0x00..=0x1F`, `0x7F..=0x9F`,
/// capped at 256 UTF-8 bytes without splitting characters) with zero heap allocations.
pub fn write_osc0_title(out: &mut Vec<u8>, title: Option<&str>) {
    out.extend_from_slice(b"\x1b]0;");
    if let Some(raw) = title {
        let mut written = 0usize;
        let mut utf8 = [0u8; 4];
        for ch in raw.chars() {
            if ch.is_control() {
                continue;
            }
            let len = ch.len_utf8();
            if written + len > MAX_TITLE_BYTES {
                break;
            }
            out.extend_from_slice(ch.encode_utf8(&mut utf8).as_bytes());
            written += len;
        }
    }
    out.extend_from_slice(b"\x1b\\");
}

/// Writes `OSC 9;4;<state>[;<pct>]\x1b\\` with zero heap allocations.
pub fn write_osc94_indicator(out: &mut Vec<u8>, indicator: Option<Osc94Indicator>) {
    match indicator.map(Osc94Indicator::clamped) {
        None => out.extend_from_slice(b"\x1b]9;4;0\x1b\\"),
        Some(Osc94Indicator::Normal(pct)) => {
            out.extend_from_slice(b"\x1b]9;4;1;");
            push_u8_ascii(out, pct);
            out.extend_from_slice(b"\x1b\\");
        }
        Some(Osc94Indicator::Error(pct)) => {
            out.extend_from_slice(b"\x1b]9;4;2;");
            push_u8_ascii(out, pct);
            out.extend_from_slice(b"\x1b\\");
        }
        Some(Osc94Indicator::Indeterminate) => out.extend_from_slice(b"\x1b]9;4;3\x1b\\"),
        Some(Osc94Indicator::Warning(pct)) => {
            out.extend_from_slice(b"\x1b]9;4;4;");
            push_u8_ascii(out, pct);
            out.extend_from_slice(b"\x1b\\");
        }
    }
}

/// Writes `OSC 7501` (`ProgramStatus` or `None` -> `state=clear`) with zero heap allocations using
/// stack buffers for text sanitization and standard Base64 encoding.
pub fn write_osc7501_status(out: &mut Vec<u8>, status: Option<&ProgramStatus>) {
    let Some(s) = status else {
        out.extend_from_slice(b"\x1b]7501;state=clear\x07");
        return;
    };
    if let Some(id) = s.id.as_deref()
        && !id.is_empty()
        && !valid_status_id(id)
    {
        return;
    }

    out.extend_from_slice(b"\x1b]7501;state=");
    out.extend_from_slice(s.state.as_str().as_bytes());

    if let Some(id) = s.id.as_deref()
        && !id.is_empty()
    {
        out.extend_from_slice(b":id=");
        out.extend_from_slice(id.as_bytes());
    }

    if s.state == ProgramStatusState::Clear {
        out.push(0x07);
        return;
    }

    if let ProgramStatusState::Blocked(Some(kind)) = s.state {
        out.extend_from_slice(b":kind=");
        out.extend_from_slice(kind.as_str().as_bytes());
    }

    if let Some(pct) = s.percent
        && matches!(
            s.state,
            ProgramStatusState::Working | ProgramStatusState::Blocked(_)
        )
    {
        out.extend_from_slice(b":progress=");
        push_u8_ascii(out, pct.min(100));
    }

    if let Some(app) = s.app.as_deref()
        && valid_status_segment(app)
    {
        out.extend_from_slice(b":app=");
        out.extend_from_slice(app.as_bytes());
    }

    if let Some(title) = s.title.as_deref() {
        write_status_b64_field(out, b":title=", title, PROGRAM_STATUS_MAX_TITLE);
    }

    if let Some(msg) = s.message.as_deref() {
        write_status_b64_field(out, b":msg=", msg, PROGRAM_STATUS_MAX_MESSAGE);
    }

    out.push(0x07);
}

/// Writes `OSC 7501` `state=clear` (with optional `:id=<id>` when valid) with zero allocations.
pub(super) fn write_osc7501_clear_id(out: &mut Vec<u8>, id: Option<&str>) {
    if let Some(id) = id
        && !id.is_empty()
    {
        if !valid_status_id(id) {
            return;
        }
        out.extend_from_slice(b"\x1b]7501;state=clear:id=");
        out.extend_from_slice(id.as_bytes());
        out.push(0x07);
    } else {
        out.extend_from_slice(b"\x1b]7501;state=clear\x07");
    }
}

fn write_status_b64_field(out: &mut Vec<u8>, key: &[u8], raw: &str, limit: usize) {
    let mut sanitized = [0u8; PROGRAM_STATUS_MAX_MESSAGE];
    let cap = limit.min(sanitized.len());
    let mut len = 0usize;
    let mut prev_ctrl = false;
    let mut utf8 = [0u8; 4];

    for ch in raw.chars() {
        if len == 0 && (ch.is_control() || ch.is_whitespace()) {
            continue;
        }
        if ch.is_control() {
            if !prev_ctrl {
                if len + 1 > cap {
                    break;
                }
                sanitized[len] = b' ';
                len += 1;
                prev_ctrl = true;
            }
            continue;
        }
        prev_ctrl = false;
        let clen = ch.len_utf8();
        if len + clen > cap {
            break;
        }
        let encoded = ch.encode_utf8(&mut utf8).as_bytes();
        sanitized[len..len + clen].copy_from_slice(encoded);
        len += clen;
    }

    let trimmed = core::str::from_utf8(&sanitized[..len])
        .unwrap_or("")
        .trim_end();
    if trimmed.is_empty() {
        return;
    }

    let mut b64 = [0u8; PROGRAM_STATUS_MAX_B64];
    if let Ok(n) = BASE64_STD.encode_slice(trimmed.as_bytes(), &mut b64) {
        out.extend_from_slice(key);
        out.extend_from_slice(&b64[..n]);
    }
}

fn valid_status_id(id: &str) -> bool {
    if id.len() > 128 {
        return false;
    }
    let mut segs = 0usize;
    for seg in id.split('/') {
        segs += 1;
        if segs > 8 || !valid_status_segment(seg) {
            return false;
        }
    }
    segs > 0
}

fn valid_status_segment(s: &str) -> bool {
    if s.is_empty() || s.len() > 32 {
        return false;
    }
    s.bytes().all(|c| {
        c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c == b'+' || c == b'-'
    })
}

/// Writes a signed `OSC 7577` resume report into `out` with zero heap allocations.
///
/// Returns `false` (and writes nothing) if any validation rule fails (empty token, `pid == 0`,
/// `unix_secs == 0`, empty `args`, invalid `args[0]`, relative `dir`, or control characters).
/// Prepends a signed `clear=1` report when the sequence exceeds 2048 bytes or `args.len() > 64`.
pub fn write_osc7577_resume(
    out: &mut Vec<u8>,
    token: &str,
    pid: u32,
    unix_secs: u64,
    resume: &ProgramResume,
) -> bool {
    if token.is_empty() || pid == 0 || unix_secs == 0 || resume.args.is_empty() {
        return false;
    }
    if !valid_resume_name(&resume.args[0]) {
        return false;
    }
    for arg in &resume.args {
        if !valid_resume_text(arg) {
            return false;
        }
    }
    let dir = resume.dir.as_deref().filter(|d| !d.is_empty());
    if let Some(d) = dir
        && (!is_abs_resume_path(d) || !valid_resume_text(d))
    {
        return false;
    }

    let predicted_len = predict_osc7577_len(pid, unix_secs, &resume.args, dir);
    if predicted_len > PROGRAM_RESUME_MAX_LEN || resume.args.len() > PROGRAM_RESUME_MAX_ARGS {
        write_osc7577_clear(out, token, pid, unix_secs);
    }

    out.extend_from_slice(b"\x1b]7577;");
    let body_start = out.len();
    out.extend_from_slice(b"pid=");
    push_u64_ascii(out, u64::from(pid));
    out.extend_from_slice(b":time=");
    push_u64_ascii(out, unix_secs);
    out.extend_from_slice(b":argv=");
    for (i, arg) in resume.args.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        write_base64_streaming(out, arg.as_bytes());
    }
    if let Some(d) = dir {
        out.extend_from_slice(b":cwd=");
        write_base64_streaming(out, d.as_bytes());
    }
    let body_end = out.len();
    finish_osc7577_mac(out, body_start, body_end, token);
    true
}

/// Writes a signed `OSC 7577` `clear=1` report into `out` with zero heap allocations.
pub fn write_osc7577_clear(out: &mut Vec<u8>, token: &str, pid: u32, unix_secs: u64) -> bool {
    if token.is_empty() || pid == 0 || unix_secs == 0 {
        return false;
    }
    out.extend_from_slice(b"\x1b]7577;");
    let body_start = out.len();
    out.extend_from_slice(b"pid=");
    push_u64_ascii(out, u64::from(pid));
    out.extend_from_slice(b":time=");
    push_u64_ascii(out, unix_secs);
    out.extend_from_slice(b":clear=1");
    let body_end = out.len();
    finish_osc7577_mac(out, body_start, body_end, token);
    true
}

fn finish_osc7577_mac(out: &mut Vec<u8>, body_start: usize, body_end: usize, token: &str) {
    let mut hasher = Sha256::new();
    hasher.update(&out[body_start..body_end]);
    hasher.update(b":");
    hasher.update(token.as_bytes());
    let digest = hasher.finalize();

    out.extend_from_slice(b":mac=");
    let mut hex_buf = [0u8; 64];
    for (i, &byte) in digest.as_slice().iter().enumerate() {
        hex_buf[i * 2] = HEX_LOWER[(byte >> 4) as usize];
        hex_buf[i * 2 + 1] = HEX_LOWER[(byte & 0x0f) as usize];
    }
    out.extend_from_slice(&hex_buf);
    out.push(0x07);
}

#[inline]
const fn base64_encoded_len(raw_len: usize) -> usize {
    raw_len.div_ceil(3) * 4
}

fn predict_osc7577_len(pid: u32, unix_secs: u64, args: &[String], dir: Option<&str>) -> usize {
    let mut len = 7 // `\x1b]7577;`
        + 4 + ascii_digits_u64(u64::from(pid)) // `pid=<pid>`
        + 6 + ascii_digits_u64(unix_secs) // `:time=<t>`
        + 6; // `:argv=`
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            len += 1;
        }
        len += base64_encoded_len(arg.len());
    }
    if let Some(d) = dir {
        len += 5 + base64_encoded_len(d.len()); // `:cwd=<b64>`
    }
    len + 5 + 64 + 1 // `:mac=<64-hex>\x07`
}

fn write_base64_streaming(out: &mut Vec<u8>, mut bytes: &[u8]) {
    // 3072 is a multiple of 3, so intermediate chunks never emit `=` padding.
    const IN_CHUNK: usize = 3072;
    let mut buf = [0u8; 4096];
    while !bytes.is_empty() {
        let take = bytes.len().min(IN_CHUNK);
        let (head, tail) = bytes.split_at(take);
        if let Ok(n) = BASE64_STD.encode_slice(head, &mut buf) {
            out.extend_from_slice(&buf[..n]);
        }
        bytes = tail;
    }
}

fn valid_resume_name(name: &str) -> bool {
    if is_abs_resume_path(name) {
        return true;
    }
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains('/')
        && !name.contains('\\')
        && name != "."
        && name != ".."
}

fn is_abs_resume_path(p: &str) -> bool {
    p.starts_with('/') || Path::new(p).is_absolute()
}

fn valid_resume_text(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

#[inline]
const fn ascii_digits_u64(mut n: u64) -> usize {
    let mut count = 1usize;
    while n >= 10 {
        n /= 10;
        count += 1;
    }
    count
}

#[inline]
fn push_u64_ascii(out: &mut Vec<u8>, mut n: u64) {
    let mut tmp = [0u8; 20];
    let mut len = 0usize;
    loop {
        tmp[len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    while len > 0 {
        len -= 1;
        out.push(tmp[len]);
    }
}

#[inline]
pub(super) fn write_osc8(out: &mut Vec<u8>, uri: Option<&str>) {
    out.extend_from_slice(b"\x1b]8;;");
    if let Some(u) = uri {
        if u.chars().any(char::is_control) {
            let mut tmp = [0u8; 4];
            for ch in u.chars() {
                if !ch.is_control() {
                    out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                }
            }
        } else {
            out.extend_from_slice(u.as_bytes());
        }
    }
    out.extend_from_slice(b"\x1b\\");
}

pub(super) fn write_sgr_transition(
    out: &mut Vec<u8>,
    prev_fg: TermColor,
    prev_bg: TermColor,
    prev_attrs: CellAttrs,
    fg: TermColor,
    bg: TermColor,
    attrs: CellAttrs,
) {
    // If any attribute bit was cleared, emit a clean SGR reset and reapply active attributes +
    // colors so every terminal resets bold/dim/italic/underline consistently.
    let cleared_attr = (prev_attrs.0 & !attrs.0) != 0;
    out.extend_from_slice(b"\x1b[");
    let mut first = true;

    let mut sep = |out: &mut Vec<u8>| {
        if !first {
            out.push(b';');
        }
        first = false;
    };

    let (eff_prev_fg, eff_prev_bg, eff_prev_attrs) = if cleared_attr {
        sep(out);
        out.push(b'0');
        (TermColor::Reset, TermColor::Reset, CellAttrs::NONE)
    } else {
        (prev_fg, prev_bg, prev_attrs)
    };

    let added = attrs.0 & !eff_prev_attrs.0;
    let underline_style_changed = attrs.contains(CellAttrs::UNDERLINE)
        && (!eff_prev_attrs.contains(CellAttrs::UNDERLINE)
            || attrs.underline_style_raw() != eff_prev_attrs.underline_style_raw());
    if added != 0 || underline_style_changed {
        const ATTR_CODES: [(CellAttrs, u8); 7] = [
            (CellAttrs::BOLD, 1),
            (CellAttrs::DIM, 2),
            (CellAttrs::ITALIC, 3),
            (CellAttrs::BLINK, 5),
            (CellAttrs::REVERSE, 7),
            (CellAttrs::HIDDEN, 8),
            (CellAttrs::STRIKE, 9),
        ];
        for &(bit, code) in &ATTR_CODES {
            if (added & bit.0) != 0 {
                sep(out);
                push_u8_ascii(out, code);
            }
        }
        if underline_style_changed {
            sep(out);
            match attrs.underline_style_raw() {
                0 => out.push(b'4'),
                1 => out.extend_from_slice(b"4:2"), // Double
                2 => out.extend_from_slice(b"4:4"), // Dotted
                3 => out.extend_from_slice(b"4:5"), // Dashed
                4 => out.extend_from_slice(b"4:3"), // Curly / Wavy
                _ => out.push(b'4'),
            }
        }
    }

    if fg != eff_prev_fg {
        sep(out);
        write_sgr_color(out, fg, false);
    }

    if bg != eff_prev_bg {
        sep(out);
        write_sgr_color(out, bg, true);
    }

    out.push(b'm');
}

fn write_sgr_color(out: &mut Vec<u8>, color: TermColor, is_bg: bool) {
    match color {
        TermColor::Reset => {
            out.extend_from_slice(if is_bg { b"49" } else { b"39" });
        }
        TermColor::Rgb(r, g, b) => {
            out.extend_from_slice(if is_bg { b"48;2;" } else { b"38;2;" });
            push_u8_ascii(out, r);
            out.push(b';');
            push_u8_ascii(out, g);
            out.push(b';');
            push_u8_ascii(out, b);
        }
        TermColor::Indexed(idx) => {
            out.extend_from_slice(if is_bg { b"48;5;" } else { b"38;5;" });
            push_u8_ascii(out, idx);
        }
        TermColor::Ansi(idx) => {
            let i = idx & 0x0F;
            let code = match (is_bg, i < 8) {
                (false, true) => 30 + i,
                (false, false) => 90 + (i - 8),
                (true, true) => 40 + i,
                (true, false) => 100 + (i - 8),
            };
            push_u8_ascii(out, code);
        }
    }
}
