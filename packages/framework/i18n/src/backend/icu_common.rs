//! Shared zero-allocation ICU locale-key formatting, bounded FIFO caching,
//! fraction-digit normalization, UTF-16 decoding, and ICU identifier parsing
//! shared across native OS backends (`apple_cf`, `icu_capi`, and `android_icu`).

use std::fmt::{self, Write as _};

use crate::format::{NumberFormatOptions, Weekday};
use crate::locale::{LocaleId, UnicodeHourCycle};

/// Default per-thread FIFO cache capacity for native OS locale/formatter handles.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
pub(super) const CACHE_CAPACITY: usize = 32;

/// Fixed-capacity stack buffer implementing `fmt::Write` for zero-alloc ICU
/// locale-identifier keys (`lang[_Script][_REGION][@calendar=...;fw=...;hours=...;numbers=...]`).
///
/// Always reserves a trailing NUL byte (`buf[len] == 0`) so C APIs accepting
/// `const char*` can read [`Self::as_cstr_ptr`] directly with zero allocation.
#[derive(Clone, Copy, Eq)]
pub(super) struct InlineKey<const N: usize> {
    buf: [u8; N],
    pub(super) len: u8,
}

impl<const N: usize> InlineKey<N> {
    pub(super) const fn empty() -> Self {
        const { assert!(N >= 2 && N <= u8::MAX as usize) };
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    #[inline]
    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.buf[..usize::from(self.len)]
    }

    /// Returns a NUL-terminated C string pointer valid for the lifetime of `&self`.
    #[cfg(any(target_os = "windows", all(test, target_os = "macos")))]
    #[inline]
    pub(super) fn as_cstr_ptr(&self) -> *const std::ffi::c_char {
        self.buf.as_ptr().cast::<std::ffi::c_char>()
    }

    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
    pub(super) fn from_bytes_upper(src: &[u8]) -> Option<Self> {
        const { assert!(N >= 2 && N <= u8::MAX as usize) };
        if src.len() >= N || src.contains(&0) {
            return None;
        }
        let mut buf = [0u8; N];
        for (i, &b) in src.iter().enumerate() {
            buf[i] = b.to_ascii_uppercase();
        }
        Some(Self {
            buf,
            len: src.len() as u8,
        })
    }
}

impl<const N: usize> PartialEq for InlineKey<N> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.as_bytes() == other.as_bytes()
    }
}

impl<const N: usize> fmt::Write for InlineKey<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        const { assert!(N >= 2 && N <= u8::MAX as usize) };
        let cur = usize::from(self.len);
        let bytes = s.as_bytes();
        // Reserve 1 trailing byte for the NUL terminator.
        if cur + bytes.len() >= N || bytes.contains(&0) {
            return Err(fmt::Error);
        }
        self.buf[cur..cur + bytes.len()].copy_from_slice(bytes);
        let new_len = cur + bytes.len();
        self.buf[new_len] = 0;
        self.len = new_len as u8;
        Ok(())
    }
}

/// Stack-resident NUL-terminated ICU locale identifier key (`<= 95` bytes + NUL).
pub(super) type IcuLocaleKey = InlineKey<96>;

/// Formats `locale` as an ICU identifier (`@calendar=...;fw=...;hours=...;numbers=...`)
/// into a stack buffer. Using ICU `@key=value` syntax avoids a macOS CoreFoundation
/// quirk where BCP-47 `-u-nu-arab` on `ar-EG` strips the default value and causes
/// `CFNumberFormatterCreate` to return `NULL`, and works uniformly across ICU4C.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
pub(super) fn icu_locale_key(locale: &LocaleId) -> Option<IcuLocaleKey> {
    let mut key = IcuLocaleKey::empty();
    locale.write_icu_identifier(&mut key).ok()?;
    Some(key)
}

/// Fixed-capacity FIFO cache with zero heap allocations after warmup.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
pub(super) struct BoundedCache<K, V> {
    entries: Vec<(K, V)>,
    next_evict: usize,
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
impl<K: Eq, V> BoundedCache<K, V> {
    pub(super) fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_evict: 0,
        }
    }

    #[inline]
    pub(super) fn position(&self, key: &K) -> Option<usize> {
        self.entries.iter().position(|(k, _)| k == key)
    }

    #[inline]
    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.position(key).map(|idx| &self.entries[idx].1)
    }

    #[inline]
    pub(super) fn get_at(&self, index: usize) -> &V {
        &self.entries[index].1
    }

    pub(super) fn insert(&mut self, key: K, value: V) -> &V {
        if let Some(pos) = self.position(&key) {
            self.entries[pos].1 = value;
            return &self.entries[pos].1;
        }
        if self.entries.len() < CACHE_CAPACITY {
            if self.entries.capacity() == 0 {
                self.entries.reserve_exact(CACHE_CAPACITY);
            }
            self.entries.push((key, value));
            let last = self.entries.len() - 1;
            return &self.entries[last].1;
        }
        let slot = self.next_evict % CACHE_CAPACITY;
        self.next_evict = self.next_evict.wrapping_add(1);
        self.entries[slot] = (key, value);
        &self.entries[slot].1
    }
}

/// Normalizes `(min_fraction_digits, max_fraction_digits)` into `(i8, i8)` with `-1` meaning unset.
#[inline]
pub(super) fn clamp_fraction_digits(opts: NumberFormatOptions) -> (i8, i8) {
    let min_frac = opts
        .min_fraction_digits
        .map(|v| v.min(20) as i8)
        .unwrap_or(-1);
    let max_frac = opts
        .max_fraction_digits
        .map(|v| {
            let clamped = v.min(20) as i8;
            if min_frac >= 0 {
                clamped.max(min_frac)
            } else {
                clamped
            }
        })
        .unwrap_or(-1);
    (min_frac, max_frac)
}

/// Resolves the effective max fraction digits to set before `min_frac` so `min <= max` always holds.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
#[inline]
pub(super) fn effective_max_fraction_digits(
    min_frac: i8,
    max_frac: i8,
    is_percent: bool,
) -> Option<i8> {
    let default_max: i8 = if is_percent { 0 } else { 3 };
    if max_frac >= 0 {
        let clamped = if min_frac >= 0 {
            max_frac.max(min_frac)
        } else {
            max_frac
        };
        Some(clamped)
    } else if min_frac > default_max {
        Some(min_frac)
    } else {
        None
    }
}

/// Returns `true` when `locale` uses the Gregorian calendar (default or explicit `-u-ca-gregory`/`iso8601`).
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
#[inline]
pub(super) fn is_proleptic_gregorian(locale: &LocaleId) -> bool {
    locale
        .calendar()
        .is_none_or(|c| matches!(c, "gregory" | "gregorian" | "iso8601"))
}

/// Decodes a UTF-16 slice directly into `out` with zero intermediate heap allocations.
#[cfg(any(target_os = "windows", all(test, target_os = "macos")))]
pub(super) fn append_utf16_into(units: &[u16], out: &mut String) {
    for decoded in char::decode_utf16(units.iter().copied()) {
        out.push(decoded.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
}

fn normalize_icu_calendar_value(raw: &str) -> Option<&str> {
    if raw.eq_ignore_ascii_case("gregorian") {
        return Some("gregory");
    }
    if raw.eq_ignore_ascii_case("ethiopic-amete-alem") {
        return Some("ethioaa");
    }
    if raw.len() > 24 {
        return None;
    }
    let mut seg_count = 0usize;
    for seg in raw.split('-') {
        seg_count += 1;
        if seg_count > 3 || !crate::locale::is_valid_u_type_segment(seg) {
            return None;
        }
    }
    (seg_count > 0).then_some(raw)
}

/// Parses an ICU locale identifier string (e.g.
/// `"en_US@calendar=japanese;fw=mon;hours=h23;numbers=latn;rg=uszzzz"` or
/// `"en_US_POSIX"`) into a canonical [`LocaleId`], preserving known ICU `@`
/// keywords (`calendar`, `fw`, `hours`, `numbers`) as BCP-47 `-u-` extensions
/// while ignoring unsupported ICU keywords (such as `rg` or `currency`).
pub(super) fn parse_icu_locale_identifier(raw: &str) -> Option<LocaleId> {
    if !raw.contains('@') {
        let trimmed = raw
            .strip_suffix("_POSIX")
            .or_else(|| raw.strip_suffix("-POSIX"))
            .unwrap_or(raw);
        return LocaleId::parse(trimmed).ok();
    }

    let (base_raw, kw_str) = raw.split_once('@')?;
    let base_trimmed = base_raw
        .strip_suffix("_POSIX")
        .or_else(|| raw.strip_suffix("-POSIX"))
        .unwrap_or(base_raw);
    let base_loc = LocaleId::parse(base_trimmed).ok()?;

    let mut calendar: Option<&str> = None;
    let mut first_weekday: Option<Weekday> = None;
    let mut hour_cycle: Option<UnicodeHourCycle> = None;
    let mut numbering_system: Option<&str> = None;

    for entry in kw_str.split(';') {
        let Some((k, v)) = entry.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k.eq_ignore_ascii_case("calendar") || k.eq_ignore_ascii_case("ca") {
            if calendar.is_none() {
                calendar = normalize_icu_calendar_value(v);
            }
        } else if k.eq_ignore_ascii_case("fw") {
            if first_weekday.is_none() {
                first_weekday = Weekday::parse_bcp47(v);
            }
        } else if k.eq_ignore_ascii_case("hours") || k.eq_ignore_ascii_case("hc") {
            if hour_cycle.is_none() {
                hour_cycle = UnicodeHourCycle::parse_bcp47(v);
            }
        } else if (k.eq_ignore_ascii_case("numbers") || k.eq_ignore_ascii_case("nu"))
            && numbering_system.is_none()
            && crate::locale::is_valid_u_type_segment(v)
        {
            numbering_system = Some(v);
        }
    }

    if calendar.is_none()
        && first_weekday.is_none()
        && hour_cycle.is_none()
        && numbering_system.is_none()
    {
        return Some(base_loc);
    }

    let mut tag = String::with_capacity(base_trimmed.len() + 32);
    let _ = base_loc.write_canonical_tag(&mut tag);
    if base_loc.has_extensions() {
        return Some(base_loc);
    }
    tag.push_str("-u");
    if let Some(ca) = calendar {
        let _ = write!(&mut tag, "-ca-{ca}");
    }
    if let Some(fw) = first_weekday {
        let _ = write!(&mut tag, "-fw-{}", fw.as_bcp47_str());
    }
    if let Some(hc) = hour_cycle {
        let _ = write!(&mut tag, "-hc-{}", hc.as_bcp47_str());
    }
    if let Some(nu) = numbering_system {
        let _ = write!(&mut tag, "-nu-{nu}");
    }
    LocaleId::parse(&tag).ok().or(Some(base_loc))
}

#[cfg(target_os = "android")]
pub(super) fn android_system_locale() -> Option<LocaleId> {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::sync::OnceLock;

    const RTLD_LAZY: c_int = 0x1;
    const RTLD_LOCAL: c_int = 0x0;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    type UlocGetDefault = unsafe extern "C" fn() -> *const c_char;
    static FN: OnceLock<Option<UlocGetDefault>> = OnceLock::new();
    let get_default = (*FN.get_or_init(|| {
        // SAFETY: `libicu.so` is Android NDK API 31+'s stable unversioned ICU C library.
        let handle = unsafe { dlopen(c"libicu.so".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: `handle` is valid; `uloc_getDefault` matches `unsafe extern "C" fn() -> *const c_char`.
        let sym = unsafe { dlsym(handle, c"uloc_getDefault".as_ptr()) };
        if sym.is_null() {
            return None;
        }
        // SAFETY: Non-null symbol pointer has the exact ABI signature of `uloc_getDefault`.
        Some(unsafe { std::mem::transmute_copy::<*mut c_void, UlocGetDefault>(&sym) })
    }))?;
    // SAFETY: `uloc_getDefault` returns a process-owned NUL-terminated C string.
    let ptr = unsafe { get_default() };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `ptr` is non-null and NUL-terminated per ICU4C contract.
    let raw = unsafe { CStr::from_ptr(ptr) }.to_str().ok()?;
    parse_icu_locale_identifier(raw)
}

#[cfg(test)]
mod tests {
    use super::parse_icu_locale_identifier;
    use crate::format::Weekday;
    use crate::locale::UnicodeHourCycle;

    #[test]
    fn parse_icu_identifier_extracts_known_keywords_and_ignores_unknown() {
        let loc = parse_icu_locale_identifier(
            "en_US@calendar=japanese;fw=mon;hours=h23;numbers=latn;rg=uszzzz",
        )
        .expect("parses ICU identifier with mixed keywords");
        assert_eq!(loc.canonical_tag(), "en-US-u-ca-japanese-fw-mon-hc-h23-nu-latn");
        assert_eq!(loc.calendar(), Some("japanese"));
        assert_eq!(loc.first_day_of_week_override(), Some(Weekday::Monday));
        assert_eq!(loc.hour_cycle(), Some(UnicodeHourCycle::H23));
        assert_eq!(loc.numbering_system(), Some("latn"));

        let greg = parse_icu_locale_identifier("de_DE@calendar=gregorian;currency=EUR;hours=h12")
            .expect("maps ICU gregorian -> BCP-47 gregory");
        assert_eq!(greg.canonical_tag(), "de-DE-u-ca-gregory-hc-h12");

        let posix = parse_icu_locale_identifier("en_US_POSIX@fw=sun;numbers=arab")
            .expect("strips _POSIX and keeps ICU keywords");
        assert_eq!(posix.canonical_tag(), "en-US-u-fw-sun-nu-arab");

        let only_unknown = parse_icu_locale_identifier("en_GB@rg=gbzzzz;measure=uksystem")
            .expect("keeps base locale when only unsupported ICU keywords exist");
        assert_eq!(only_unknown.canonical_tag(), "en-GB");

        let compound_cal =
            parse_icu_locale_identifier("ar_SA@calendar=islamic-umalqura;numbers=arab")
                .expect("supports hyphenated ICU calendars");
        assert_eq!(compound_cal.canonical_tag(), "ar-SA-u-ca-islamic-umalqura-nu-arab");

        let partial_invalid =
            parse_icu_locale_identifier("fr_FR@calendar=bad_cal_value;hours=invalid;fw=fri;fw=mon")
                .expect("skips invalid keyword values and keeps first valid value");
        assert_eq!(partial_invalid.canonical_tag(), "fr-FR-u-fw-fri");

        assert_eq!(
            parse_icu_locale_identifier("en_US_POSIX")
                .expect("plain POSIX locale")
                .canonical_tag(),
            "en-US"
        );
        assert!(parse_icu_locale_identifier("").is_none());
        assert!(parse_icu_locale_identifier("12345@hours=h23").is_none());
    }
}
