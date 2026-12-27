//! Unix `/usr/share/zoneinfo` TZif v1/v2/v3 parser and POSIX TZ footer evaluator for
//! `nativeview-date-text` (cached in memory so steady-state formatting allocates nothing).

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::tz::{DstSpec, ResolvedOffset, eval_dst_spec};

#[derive(Clone, Copy)]
struct PosixFooter {
    std_off: i32,
    std_abbr: ResolvedOffset,
    dst_abbr: Option<ResolvedOffset>,
    spec: Option<DstSpec>,
}

impl PosixFooter {
    fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return None;
        }
        let (std_name, rest) = parse_abbr(s)?;
        let (std_posix_off, rest) = parse_posix_offset(rest)?;
        let std_off = -std_posix_off;
        let std_abbr = ResolvedOffset::from_static(std_off, false, std_name);
        if rest.is_empty() {
            return Some(Self { std_off, std_abbr, dst_abbr: None, spec: None });
        }
        let (dst_name, rest) = parse_abbr(rest)?;
        let (dst_off, rest) = if !rest.is_empty() && !rest.starts_with(',') {
            let (d_posix, r) = parse_posix_offset(rest)?;
            (-d_posix, r)
        } else {
            (std_off + 3_600, rest)
        };
        let dst_abbr = ResolvedOffset::from_static(dst_off, true, dst_name);
        let spec = rest.strip_prefix(',').and_then(|rules| {
            let (start_s, end_s) = rules.split_once(',')?;
            let (sm, sw, sd, ss) = parse_m_rule(start_s)?;
            let (em, ew, ed, es) = parse_m_rule(end_s)?;
            Some(DstSpec {
                start_m: sm, start_w: sw, start_d: sd, start_sec: ss,
                end_m: em, end_w: ew, end_d: ed, end_sec: es,
                utc_anchored: false,
            })
        });
        Some(Self { std_off, std_abbr, dst_abbr: Some(dst_abbr), spec })
    }

    fn evaluate(&self, epoch_s: i64) -> ResolvedOffset {
        if let (Some(spec), Some(dst)) = (self.spec, self.dst_abbr)
            && eval_dst_spec(spec, self.std_off, dst.offset_seconds, epoch_s)
        {
            return dst;
        }
        self.std_abbr
    }
}

fn parse_abbr(s: &str) -> Option<(&str, &str)> {
    if let Some(rest) = s.strip_prefix('<') {
        let end = rest.find('>')?;
        return Some((&rest[..end], &rest[end + 1..]));
    }
    let end = s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len());
    (end >= 1).then(|| (&s[..end], &s[end..]))
}

fn parse_posix_offset(s: &str) -> Option<(i32, &str)> {
    let (sign, rest) = if let Some(r) = s.strip_prefix('+') {
        (1i32, r)
    } else if let Some(r) = s.strip_prefix('-') {
        (-1i32, r)
    } else {
        (1i32, s)
    };
    let (h, rest) = take_u32(rest)?;
    let (m, rest) = if let Some(r) = rest.strip_prefix(':') { take_u32(r)? } else { (0, rest) };
    let (sec, rest) = if let Some(r) = rest.strip_prefix(':') { take_u32(r)? } else { (0, rest) };
    if h > 167 || m >= 60 || sec >= 60 {
        return None;
    }
    let h_s = i32::try_from(h).ok()?.checked_mul(3_600)?;
    let m_s = i32::try_from(m).ok()?.checked_mul(60)?;
    let s_s = i32::try_from(sec).ok()?;
    let mag = h_s.checked_add(m_s)?.checked_add(s_s)?;
    Some((mag.checked_mul(sign)?, rest))
}

fn parse_m_rule(s: &str) -> Option<(u8, u8, u8, i32)> {
    let rest = s.strip_prefix('M')?;
    let (m, rest) = take_u32(rest)?;
    let (w, rest) = take_u32(rest.strip_prefix('.')?)?;
    let (d, rest) = take_u32(rest.strip_prefix('.')?)?;
    let secs = if let Some(t) = rest.strip_prefix('/') { parse_posix_offset(t)?.0 } else { 7_200 };
    Some((u8::try_from(m).ok()?, u8::try_from(w).ok()?, u8::try_from(d).ok()?, secs))
}

fn take_u32(s: &str) -> Option<(u32, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if end == 0 {
        return None;
    }
    Some((s[..end].parse::<u32>().ok()?, &s[end..]))
}

struct TzifData {
    transitions: Vec<i64>,
    type_indices: Vec<u8>,
    types: Vec<ResolvedOffset>,
    footer: Option<PosixFooter>,
}

impl TzifData {
    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
            return None;
        }
        let version = bytes[4];
        if version == b'2' || version == b'3' {
            let v1_end = v1_body_end(bytes)?;
            if bytes.len() >= v1_end + 44
                && &bytes[v1_end..v1_end + 4] == b"TZif"
                && let Some(parsed) = parse_block(&bytes[v1_end..], true)
            {
                return Some(parsed);
            }
        }
        parse_block(bytes, false)
    }

    fn offset_at(&self, epoch_s: i64) -> Option<ResolvedOffset> {
        if self.types.is_empty() {
            return None;
        }
        if let Some(&last_t) = self.transitions.last()
            && epoch_s >= last_t
            && let Some(footer) = self.footer
        {
            return Some(footer.evaluate(epoch_s));
        }
        if self.transitions.is_empty() || epoch_s < self.transitions[0] {
            if self.transitions.is_empty()
                && let Some(footer) = self.footer
            {
                return Some(footer.evaluate(epoch_s));
            }
            let first_std = self.types.iter().find(|t| !t.is_dst).copied();
            return first_std.or_else(|| self.types.first().copied());
        }
        let idx = match self.transitions.binary_search(&epoch_s) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let ti = usize::from(*self.type_indices.get(idx)?);
        self.types.get(ti).copied()
    }
}

fn read_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(off..off + 4)?.try_into().ok()?))
}
fn read_i32(b: &[u8], off: usize) -> Option<i32> {
    Some(i32::from_be_bytes(b.get(off..off + 4)?.try_into().ok()?))
}
fn read_i64(b: &[u8], off: usize) -> Option<i64> {
    Some(i64::from_be_bytes(b.get(off..off + 8)?.try_into().ok()?))
}

fn v1_body_end(b: &[u8]) -> Option<usize> {
    let isut = read_u32(b, 20)? as usize;
    let isstd = read_u32(b, 24)? as usize;
    let leap = read_u32(b, 28)? as usize;
    let timecnt = read_u32(b, 32)? as usize;
    let typecnt = read_u32(b, 36)? as usize;
    let charcnt = read_u32(b, 40)? as usize;
    44usize
        .checked_add(timecnt.checked_mul(5)?)?
        .checked_add(typecnt.checked_mul(6)?)?
        .checked_add(charcnt)?
        .checked_add(leap.checked_mul(8)?)?
        .checked_add(isstd)?
        .checked_add(isut)
}

fn parse_block(b: &[u8], wide: bool) -> Option<TzifData> {
    if b.len() < 44 || &b[0..4] != b"TZif" {
        return None;
    }
    let isut = read_u32(b, 20)? as usize;
    let isstd = read_u32(b, 24)? as usize;
    let leap = read_u32(b, 28)? as usize;
    let timecnt = read_u32(b, 32)? as usize;
    let typecnt = read_u32(b, 36)? as usize;
    let charcnt = read_u32(b, 40)? as usize;
    if typecnt == 0 || timecnt > 16_384 || typecnt > 256 || charcnt > 16_384 {
        return None;
    }
    let ts_size = if wide { 8usize } else { 4usize };
    let leap_size = if wide { 12usize } else { 8usize };
    let mut pos = 44usize;
    let mut transitions = Vec::with_capacity(timecnt);
    for _ in 0..timecnt {
        let t = if wide { read_i64(b, pos)? } else { i64::from(read_i32(b, pos)?) };
        transitions.push(t);
        pos += ts_size;
    }
    let type_indices = b.get(pos..pos + timecnt)?.to_vec();
    pos += timecnt;
    let raw_types_pos = pos;
    pos = pos.checked_add(typecnt.checked_mul(6)?)?;
    let chars = b.get(pos..pos + charcnt)?;
    pos += charcnt;
    let footer_start = pos
        .checked_add(leap.checked_mul(leap_size)?)?
        .checked_add(isstd)?
        .checked_add(isut)?;
    let footer = if wide && footer_start < b.len() {
        let tail = core::str::from_utf8(&b[footer_start..]).ok()?;
        PosixFooter::parse(tail)
    } else {
        None
    };

    let mut types = Vec::with_capacity(typecnt);
    for i in 0..typecnt {
        let base = raw_types_pos + i * 6;
        let utoff = read_i32(b, base)?;
        let is_dst = *b.get(base + 4)? != 0;
        let desig_idx = usize::from(*b.get(base + 5)?);
        let abbr = chars
            .get(desig_idx..)
            .and_then(|tail| {
                let end = tail.iter().position(|&c| c == 0).unwrap_or(tail.len());
                core::str::from_utf8(&tail[..end]).ok()
            })
            .unwrap_or("");
        types.push(ResolvedOffset::from_static(utoff, is_dst, abbr));
    }
    Some(TzifData { transitions, type_indices, types, footer })
}

static LOCAL_TZ: OnceLock<Option<TzifData>> = OnceLock::new();
type IanaCache = Mutex<Vec<(String, Option<TzifData>)>>;
static IANA_CACHE: OnceLock<IanaCache> = OnceLock::new();

pub(crate) fn resolve_local(epoch_s: i64) -> Option<ResolvedOffset> {
    let data = LOCAL_TZ.get_or_init(|| {
        if let Ok(tz_env) = std::env::var("TZ") {
            let trimmed = tz_env.trim().trim_start_matches(':');
            if !trimmed.is_empty() && !trimmed.contains("..") {
                let path = if trimmed.starts_with('/') {
                    PathBuf::from(trimmed)
                } else {
                    PathBuf::from("/usr/share/zoneinfo").join(trimmed)
                };
                if let Ok(bytes) = std::fs::read(&path)
                    && let Some(parsed) = TzifData::parse(&bytes)
                {
                    return Some(parsed);
                }
            }
        }
        let bytes = std::fs::read("/etc/localtime").ok()?;
        TzifData::parse(&bytes)
    });
    data.as_ref()?.offset_at(epoch_s)
}

pub(crate) fn resolve_iana(id: &str, epoch_s: i64) -> Option<ResolvedOffset> {
    if id.is_empty()
        || id.starts_with('/')
        || id.contains("..")
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
    {
        return None;
    }
    let cache = IANA_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let mut guard = cache.lock().ok()?;
    if let Some((_, entry)) = guard.iter().find(|(k, _)| k == id) {
        return entry.as_ref()?.offset_at(epoch_s);
    }
    let path = PathBuf::from("/usr/share/zoneinfo").join(id);
    let parsed = std::fs::read(&path).ok().and_then(|b| TzifData::parse(&b));
    let result = parsed.as_ref().and_then(|d| d.offset_at(epoch_s));
    if guard.len() >= 64 {
        guard.remove(0);
    }
    guard.push((id.to_owned(), parsed));
    result
}
