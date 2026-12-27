//! Zero-dependency RFC 8536 TZif (v1 / v2 / v3) binary parser and Unix zoneinfo
//! discovery (`/usr/share/zoneinfo`, `$TZDIR`, `/etc/localtime`, `/etc/timezone`, `$TZ`).

#[cfg(unix)]
use std::cell::RefCell;
#[cfg(unix)]
use std::collections::BTreeSet;
#[cfg(unix)]
use std::io::Read as _;
#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::posix::PosixTzRule;

/// Maximum TZif file size read from disk (256 KiB guards against hostile/corrupt files).
#[cfg(unix)]
const MAX_TZIF_BYTES: usize = 256 * 1024;
#[cfg(unix)]
const TZIF_CACHE_CAPACITY: usize = 32;

/// One local-time type record from a TZif file (`ttinfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TzifLocalType {
    pub(crate) utoff: i32,
    pub(crate) is_dst: bool,
    pub(crate) abbr: Arc<str>,
}

/// Parsed RFC 8536 TZif timezone data block (transition times + local types + optional POSIX footer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TzifData {
    transitions: Vec<i64>,
    type_indices: Vec<u8>,
    types: Vec<TzifLocalType>,
    footer: Option<PosixTzRule>,
}

impl TzifData {
    /// Parses raw RFC 8536 TZif v1 / v2 / v3 bytes.
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
            return None;
        }
        let version = bytes[4];
        match version {
            0 => parse_block(bytes, 0, false).map(|(data, _)| data),
            b'2'..=b'4' => {
                // Skip v1 header + 32-bit block to reach the 64-bit v2/v3 block.
                let (_, v2_offset) = parse_block(bytes, 0, false)?;
                if bytes.get(v2_offset..v2_offset + 4) != Some(b"TZif") {
                    return None;
                }
                let (mut data, after_v2) = parse_block(bytes, v2_offset, true)?;
                // Optional POSIX TZ footer enclosed by `\n...\n`.
                if let Some(tail) = bytes.get(after_v2..)
                    && let Some(first_nl) = tail.iter().position(|&b| b == b'\n')
                {
                    let rest = &tail[first_nl + 1..];
                    let end_nl = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
                    if let Ok(footer_str) = std::str::from_utf8(&rest[..end_nl]) {
                        let trimmed = footer_str.trim();
                        if !trimmed.is_empty() {
                            data.footer = PosixTzRule::parse(trimmed);
                        }
                    }
                }
                Some(data)
            }
            _ => None,
        }
    }

    /// Zero-allocation offset-seconds evaluation at Unix `epoch_s` (both transitions & POSIX footer).
    pub(crate) fn evaluate_seconds(&self, epoch_s: i64) -> i32 {
        if let Some(footer) = &self.footer
            && (self.transitions.is_empty()
                || self.transitions.last().is_some_and(|&last| epoch_s >= last))
        {
            return footer.evaluate(epoch_s).0;
        }
        let idx = match self.transitions.binary_search(&epoch_s) {
            Ok(exact) => exact,
            Err(0) => {
                return self
                    .types
                    .iter()
                    .find(|t| !t.is_dst)
                    .or_else(|| self.types.first())
                    .map_or(0, |t| t.utoff);
            }
            Err(insert_pos) => insert_pos - 1,
        };
        let type_idx = usize::from(*self.type_indices.get(idx).unwrap_or(&0));
        self.types
            .get(type_idx)
            .or_else(|| self.types.first())
            .map_or(0, |t| t.utoff)
    }

    /// Evaluates `(utc_offset_seconds, is_dst, abbreviation)` at Unix `epoch_s`.
    pub(crate) fn evaluate(&self, epoch_s: i64) -> (i32, bool, Arc<str>) {
        if let Some(&last_tr) = self.transitions.last()
            && epoch_s >= last_tr
            && let Some(footer) = &self.footer
        {
            let (off, dst, abbr) = footer.evaluate(epoch_s);
            return (off, dst, Arc::from(abbr));
        }

        if self.transitions.is_empty() {
            if let Some(footer) = &self.footer {
                let (off, dst, abbr) = footer.evaluate(epoch_s);
                return (off, dst, Arc::from(abbr));
            }
            return self
                .types
                .first()
                .map_or((0, false, Arc::from("UTC")), |t| {
                    (t.utoff, t.is_dst, Arc::clone(&t.abbr))
                });
        }

        // Find the greatest transition <= epoch_s.
        let idx = match self.transitions.binary_search(&epoch_s) {
            Ok(exact) => exact,
            Err(0) => {
                // Before the first transition: RFC 8536 §3.2 uses the first non-DST type (or type 0).
                let first_std = self
                    .types
                    .iter()
                    .find(|t| !t.is_dst)
                    .or_else(|| self.types.first());
                return first_std.map_or_else(
                    || (0, false, Arc::from("UTC")),
                    |t| (t.utoff, t.is_dst, Arc::clone(&t.abbr)),
                );
            }
            Err(insert_pos) => insert_pos - 1,
        };

        let type_idx = usize::from(*self.type_indices.get(idx).unwrap_or(&0));
        let local = self.types.get(type_idx).or_else(|| self.types.first());
        local.map_or_else(
            || (0, false, Arc::from("UTC")),
            |t| (t.utoff, t.is_dst, Arc::clone(&t.abbr)),
        )
    }
}

fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(slice))
}

fn read_be_i32(bytes: &[u8], off: usize) -> Option<i32> {
    let slice: [u8; 4] = bytes.get(off..off + 4)?.try_into().ok()?;
    Some(i32::from_be_bytes(slice))
}

fn read_be_i64(bytes: &[u8], off: usize) -> Option<i64> {
    let slice: [u8; 8] = bytes.get(off..off + 8)?.try_into().ok()?;
    Some(i64::from_be_bytes(slice))
}

fn parse_block(bytes: &[u8], base: usize, is_64bit: bool) -> Option<(TzifData, usize)> {
    if bytes.len() < base.checked_add(44)? {
        return None;
    }
    let isutcnt = usize::try_from(read_be_u32(bytes, base + 20)?).ok()?;
    let isstdcnt = usize::try_from(read_be_u32(bytes, base + 24)?).ok()?;
    let leapcnt = usize::try_from(read_be_u32(bytes, base + 28)?).ok()?;
    let timecnt = usize::try_from(read_be_u32(bytes, base + 32)?).ok()?;
    let typecnt = usize::try_from(read_be_u32(bytes, base + 36)?).ok()?;
    let charcnt = usize::try_from(read_be_u32(bytes, base + 40)?).ok()?;

    if typecnt == 0 || timecnt > 65_536 || typecnt > 256 || charcnt > 16_384 {
        return None;
    }

    let time_size = if is_64bit { 8usize } else { 4usize };
    let leap_size = if is_64bit { 12usize } else { 8usize };

    let mut off = base + 44;
    let transitions_end = off.checked_add(timecnt.checked_mul(time_size)?)?;
    let indices_end = transitions_end.checked_add(timecnt)?;
    let types_end = indices_end.checked_add(typecnt.checked_mul(6)?)?;
    let chars_end = types_end.checked_add(charcnt)?;
    let leaps_end = chars_end.checked_add(leapcnt.checked_mul(leap_size)?)?;
    let std_end = leaps_end.checked_add(isstdcnt)?;
    let block_end = std_end.checked_add(isutcnt)?;

    if block_end > bytes.len() {
        return None;
    }

    let mut transitions = Vec::with_capacity(timecnt);
    for _ in 0..timecnt {
        let t = if is_64bit {
            read_be_i64(bytes, off)?
        } else {
            i64::from(read_be_i32(bytes, off)?)
        };
        transitions.push(t);
        off += time_size;
    }

    let type_indices = bytes[transitions_end..indices_end].to_vec();
    let abbr_bytes = &bytes[types_end..chars_end];

    let mut types = Vec::with_capacity(typecnt);
    let mut t_off = indices_end;
    for _ in 0..typecnt {
        let utoff = read_be_i32(bytes, t_off)?;
        let is_dst = bytes[t_off + 4] != 0;
        let abbr_idx = usize::from(bytes[t_off + 5]);
        let abbr = if abbr_idx < abbr_bytes.len() {
            let tail = &abbr_bytes[abbr_idx..];
            let nul = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
            String::from_utf8_lossy(&tail[..nul]).into_owned()
        } else {
            String::new()
        };
        types.push(TzifLocalType {
            utoff,
            is_dst,
            abbr: Arc::from(abbr),
        });
        t_off += 6;
    }

    Some((
        TzifData {
            transitions,
            type_indices,
            types,
            footer: None,
        },
        block_end,
    ))
}

#[cfg(unix)]
fn zoneinfo_root() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("TZDIR")
        && !dir.is_empty()
    {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    for candidate in ["/usr/share/zoneinfo", "/var/db/timezone/zoneinfo", "/etc/zoneinfo"] {
        let p = Path::new(candidate);
        if p.is_dir() {
            return Some(p.to_path_buf());
        }
    }
    None
}

#[cfg(unix)]
fn is_safe_zone_relpath(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 || id.starts_with('/') || id.ends_with('/') {
        return false;
    }
    for comp in id.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return false;
        }
        if !comp
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.'))
        {
            return false;
        }
    }
    true
}

#[cfg(unix)]
thread_local! {
    static TZIF_CACHE: RefCell<Vec<(String, TzifData)>> = const { RefCell::new(Vec::new()) };
}

/// Zero-allocation offset-seconds evaluation for a cached Unix zoneinfo zone.
#[cfg(unix)]
pub(crate) fn evaluate_zoneinfo_seconds(id: &str, epoch_s: i64) -> Option<i32> {
    if !is_safe_zone_relpath(id) {
        return None;
    }
    let cached = TZIF_CACHE
        .try_with(|cell| {
            let cache = cell.borrow();
            cache
                .iter()
                .find(|(k, _)| k == id)
                .map(|(_, data)| data.evaluate_seconds(epoch_s))
        })
        .ok()
        .flatten();
    if cached.is_some() {
        return cached;
    }
    evaluate_zoneinfo(id, epoch_s).map(|(s, _, _)| s)
}

/// Evaluates an IANA timezone using the Unix zoneinfo TZif file (cached per thread;
/// returns a refcounted `Arc<str>` abbreviation with zero string clone on cache hits).
#[cfg(unix)]
pub(crate) fn evaluate_zoneinfo(id: &str, epoch_s: i64) -> Option<(i32, bool, Arc<str>)> {
    if !is_safe_zone_relpath(id) {
        return None;
    }
    let cached = TZIF_CACHE
        .try_with(|cell| {
            let cache = cell.borrow();
            cache
                .iter()
                .find(|(k, _)| k == id)
                .map(|(_, data)| data.evaluate(epoch_s))
        })
        .ok()
        .flatten();
    if cached.is_some() {
        return cached;
    }

    let root = zoneinfo_root()?;
    let path = root.join(id);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() as usize > MAX_TZIF_BYTES {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let data = TzifData::parse(&bytes)?;
    let result = data.evaluate(epoch_s);

    let _ = TZIF_CACHE.try_with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.len() >= TZIF_CACHE_CAPACITY {
            cache.remove(0);
        }
        cache.push((id.to_owned(), data));
    });

    Some(result)
}

/// Returns `true` if a valid TZif binary file (verified by `"TZif"` header magic) exists
/// for `id` in the Unix zoneinfo database, rejecting metadata files such as `zone.tab`.
#[cfg(unix)]
pub(crate) fn zoneinfo_exists(id: &str) -> bool {
    if !is_safe_zone_relpath(id) {
        return false;
    }
    let Some(root) = zoneinfo_root() else {
        return false;
    };
    let path = root.join(id);
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).is_ok() && &magic == b"TZif"
}

/// Queries the active Unix system IANA timezone (`$TZ`, `/etc/localtime` symlink, `/etc/timezone`).
#[cfg(unix)]
pub(crate) fn unix_system_time_zone() -> Option<String> {
    if let Ok(tz_env) = std::env::var("TZ") {
        let trimmed = tz_env.trim().trim_start_matches(':');
        if !trimmed.is_empty() && is_safe_zone_relpath(trimmed) {
            return Some(trimmed.to_owned());
        }
    }
    if let Ok(link) = std::fs::read_link("/etc/localtime") {
        let s = link.to_string_lossy();
        if let Some((_, after)) = s.rsplit_once("zoneinfo/") {
            let trimmed = after.trim_start_matches('/');
            if is_safe_zone_relpath(trimmed) {
                return Some(trimmed.to_owned());
            }
        }
    }
    if let Ok(contents) = std::fs::read_to_string("/etc/timezone") {
        let trimmed = contents.trim();
        if is_safe_zone_relpath(trimmed) {
            return Some(trimmed.to_owned());
        }
    }
    None
}

/// Lists available IANA timezone names from `/usr/share/zoneinfo` (`zone1970.tab` / `zone.tab`).
#[cfg(unix)]
#[cfg_attr(any(target_os = "macos", target_os = "ios"), allow(dead_code))]
pub(crate) fn unix_list_time_zones() -> Option<Vec<String>> {
    let root = zoneinfo_root()?;
    let tab_path = if root.join("zone1970.tab").is_file() {
        root.join("zone1970.tab")
    } else if root.join("zone.tab").is_file() {
        root.join("zone.tab")
    } else {
        return None;
    };
    let text = std::fs::read_to_string(tab_path).ok()?;
    let mut set = BTreeSet::new();
    set.insert("UTC".to_owned());
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut cols = line.split('\t');
        let _cc = cols.next();
        let _coords = cols.next();
        if let Some(tz) = cols.next()
            && is_safe_zone_relpath(tz)
        {
            set.insert(tz.to_owned());
        }
    }
    (!set.is_empty()).then(|| set.into_iter().collect())
}
