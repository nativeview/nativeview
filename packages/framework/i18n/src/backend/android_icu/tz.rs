//! C-ABI bridge for Android's `android.icu.util.TimeZone`, zoned `DateFormat`,
//! `DateTimePatternGenerator`, and `Collator` (`API 24+`).

use std::cmp::Ordering;
use std::ffi::c_void;
use std::ops::Deref;
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering as AtomicOrdering};

use crate::collate::CollationOptions;
use crate::format::{DateStyle, TimeStyle};
use crate::locale::LocaleId;
use crate::tz::ZonedDateTime;

use super::{call_utf8_into, canonical_tag_key};

const MAX_LIST_RETRY_CAP: usize = 65_536;

/// ABI version expected in [`AndroidIcuExtOps::abi_version`].
pub const ANDROID_ICU_EXT_OPS_ABI_VERSION: u32 = 1;

/// C-ABI callback writing the active system IANA timezone ID into `out_buf`.
pub type AndroidSystemTzFn =
    unsafe extern "C" fn(ctx: *mut c_void, out_buf: *mut u8, out_cap: usize) -> isize;
/// C-ABI callback writing newline-separated IANA timezone IDs into `out_buf`.
pub type AndroidListTzFn =
    unsafe extern "C" fn(ctx: *mut c_void, out_buf: *mut u8, out_cap: usize) -> isize;
/// C-ABI callback writing `offset_secs\x1fis_dst_01\x1fabbr` for `(tz_id, epoch_ms)` into `out_buf`.
pub type AndroidTzOffsetFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    tz_id: *const u8,
    tz_len: usize,
    epoch_ms: i64,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback formatting `epoch_ms` in `tz_id` with `(date_style, time_style, show_tz)`.
pub type AndroidFormatZonedFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    epoch_ms: i64,
    tz_id: *const u8,
    tz_len: usize,
    date_style: i8,
    time_style: i8,
    show_tz: u8,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback formatting `epoch_ms` in `tz_id` using a UTS #35 custom `skeleton`.
pub type AndroidFormatSkeletonFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    epoch_ms: i64,
    tz_id: *const u8,
    tz_len: usize,
    skeleton: *const u8,
    skeleton_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback comparing `a` and `b` via `android.icu.text.Collator` (`-1`, `0`, `1`, or `127` on error).
pub type AndroidCompareFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    a: *const u8,
    a_len: usize,
    b: *const u8,
    b_len: usize,
    sensitivity: u8,
) -> i32;

/// Extended C-ABI callback table populated by `packages/framework/i18n/android/jni/bridge.c`
/// for Android ICU timezones, zoned formatting, custom skeletons, and collation.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AndroidIcuExtOps {
    /// Must equal [`ANDROID_ICU_EXT_OPS_ABI_VERSION`].
    pub abi_version: u32,
    /// Opaque host context pointer passed verbatim to every callback.
    pub ctx: *mut c_void,
    /// Writes the active OS default IANA timezone ID into `out_buf`.
    pub system_time_zone: Option<AndroidSystemTzFn>,
    /// Writes `\n`-delimited available IANA timezone IDs into `out_buf`.
    pub list_time_zones: Option<AndroidListTzFn>,
    /// Writes `offset_secs\x1fis_dst\x1fabbr` for `(tz_id, epoch_ms)` into `out_buf`.
    pub time_zone_offset: Option<AndroidTzOffsetFn>,
    /// Formats a zoned date-time in `tz_id` into `out_buf`.
    pub format_zoned_date_time: Option<AndroidFormatZonedFn>,
    /// Formats a zoned date-time with a UTS #35 skeleton into `out_buf`.
    pub format_date_time_skeleton: Option<AndroidFormatSkeletonFn>,
    /// Compares two UTF-8 strings using `android.icu.text.Collator`.
    pub compare_localized: Option<AndroidCompareFn>,
}

// SAFETY: `AndroidIcuExtOps` holds only function pointers and synchronized JNI context.
unsafe impl Send for AndroidIcuExtOps {}
// SAFETY: See above.
unsafe impl Sync for AndroidIcuExtOps {}

static ANDROID_EXT_OPS: AtomicPtr<AndroidIcuExtOps> = AtomicPtr::new(ptr::null_mut());
static ACTIVE_EXT_CALLS: AtomicUsize = AtomicUsize::new(0);

struct ExtOpsGuard {
    ops: &'static AndroidIcuExtOps,
}

impl Deref for ExtOpsGuard {
    type Target = AndroidIcuExtOps;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.ops
    }
}

impl Drop for ExtOpsGuard {
    #[inline]
    fn drop(&mut self) {
        ACTIVE_EXT_CALLS.fetch_sub(1, AtomicOrdering::Release);
    }
}

fn drain_active_ext_calls() {
    while ACTIVE_EXT_CALLS.load(AtomicOrdering::SeqCst) != 0 {
        std::hint::spin_loop();
    }
}

/// Registers (or clears when `None`) the extended Android ICU timezone/collation bridge table.
/// Clearing drains all in-flight calls before returning so the caller may safely release JNI state.
#[allow(dead_code)]
pub fn register_android_icu_ext_ops(ops: Option<&'static AndroidIcuExtOps>) -> bool {
    match ops {
        Some(table) => {
            if table.abi_version != ANDROID_ICU_EXT_OPS_ABI_VERSION {
                return false;
            }
            ANDROID_EXT_OPS.store(ptr::from_ref(table).cast_mut(), AtomicOrdering::SeqCst);
            true
        }
        None => {
            ANDROID_EXT_OPS.store(ptr::null_mut(), AtomicOrdering::SeqCst);
            drain_active_ext_calls();
            true
        }
    }
}

/// C-ABI registration entrypoint callable from `packages/framework/i18n/android/jni/bridge.c`.
///
/// # Safety
/// When non-null, `ops` must remain valid and immutable until unregistered with `NULL`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_i18n_register_android_ext_ops(ops: *const AndroidIcuExtOps) -> i32 {
    if ops.is_null() {
        ANDROID_EXT_OPS.store(ptr::null_mut(), AtomicOrdering::SeqCst);
        drain_active_ext_calls();
        return 0;
    }
    // SAFETY: Caller guarantees `ops` points to a valid static `AndroidIcuExtOps`.
    let table = unsafe { &*ops };
    if table.abi_version != ANDROID_ICU_EXT_OPS_ABI_VERSION {
        return -1;
    }
    ANDROID_EXT_OPS.store(ops.cast_mut(), AtomicOrdering::SeqCst);
    0
}

#[inline]
fn active_ext_ops() -> Option<ExtOpsGuard> {
    ACTIVE_EXT_CALLS.fetch_add(1, AtomicOrdering::SeqCst);
    let ptr = ANDROID_EXT_OPS.load(AtomicOrdering::SeqCst);
    if ptr.is_null() {
        ACTIVE_EXT_CALLS.fetch_sub(1, AtomicOrdering::Release);
        return None;
    }
    // SAFETY: Non-null pointer remains valid while `ACTIVE_EXT_CALLS > 0` because unregister drains.
    Some(ExtOpsGuard { ops: unsafe { &*ptr } })
}

fn call_utf8_large_into(out: &mut String, mut f: impl FnMut(*mut u8, usize) -> isize) -> bool {
    let mut stack = [0u8; 256];
    let n = f(stack.as_mut_ptr(), stack.len());
    if n < 0 {
        return false;
    }
    let len = n as usize;
    if len <= stack.len() {
        let Ok(s) = std::str::from_utf8(&stack[..len]) else {
            return false;
        };
        out.push_str(s);
        return true;
    }
    if len > MAX_LIST_RETRY_CAP {
        return false;
    }
    let mut heap = vec![0u8; len];
    let n2 = f(heap.as_mut_ptr(), heap.len());
    if n2 < 0 || (n2 as usize) > heap.len() {
        return false;
    }
    let Ok(s) = std::str::from_utf8(&heap[..n2 as usize]) else {
        return false;
    };
    out.push_str(s);
    true
}

/// Queries the active Android system timezone ID via `AndroidIcuExtOps`.
#[allow(dead_code)]
pub(crate) fn system_time_zone() -> Option<String> {
    let ops = active_ext_ops()?;
    let func = ops.system_time_zone?;
    let mut out = String::with_capacity(32);
    call_utf8_into(&mut out, |ptr, cap| {
        // SAFETY: `ptr[..cap]` is valid writable memory.
        unsafe { func(ops.ctx, ptr, cap) }
    })
    .then_some(out)
    .filter(|s| !s.is_empty())
}

/// Lists available Android IANA timezone IDs via `AndroidIcuExtOps`.
#[allow(dead_code)]
pub(crate) fn list_time_zones() -> Option<Vec<String>> {
    let ops = active_ext_ops()?;
    let func = ops.list_time_zones?;
    let mut raw = String::new();
    if !call_utf8_large_into(&mut raw, |ptr, cap| {
        // SAFETY: `ptr[..cap]` is valid writable memory.
        unsafe { func(ops.ctx, ptr, cap) }
    }) {
        return None;
    }
    let list: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    (!list.is_empty()).then_some(list)
}

/// Zero-allocation UTC offset lookup in seconds via Android `android.icu.util.TimeZone` using a
/// stack UTF-8 scratch buffer (zero Rust heap allocations).
#[allow(dead_code)]
pub(crate) fn time_zone_offset_seconds_at(id: &str, epoch_s: i64) -> Option<i32> {
    let ops = active_ext_ops()?;
    let func = ops.time_zone_offset?;
    let epoch_ms = epoch_s.checked_mul(1_000)?;
    let tz_bytes = id.as_bytes();
    let mut buf = [0u8; 64];
    // SAFETY: `tz_bytes` and `buf` are valid for the duration of the call.
    let n = unsafe { func(ops.ctx, tz_bytes.as_ptr(), tz_bytes.len(), epoch_ms, buf.as_mut_ptr(), buf.len()) };
    if n <= 0 || (n as usize) > buf.len() {
        return None;
    }
    let text = std::str::from_utf8(&buf[..n as usize]).ok()?;
    let (off_s, _) = text.split_once('\x1f')?;
    off_s.parse::<i32>().ok()
}

/// Evaluates `(utc_offset_seconds, is_dst, abbreviation)` via Android `android.icu.util.TimeZone`.
#[allow(dead_code)]
pub(crate) fn time_zone_offset_at(id: &str, epoch_s: i64) -> Option<(i32, bool, String)> {
    let ops = active_ext_ops()?;
    let func = ops.time_zone_offset?;
    let epoch_ms = epoch_s.checked_mul(1_000)?;
    let tz_bytes = id.as_bytes();
    let mut buf = [0u8; 64];
    // SAFETY: `tz_bytes` and `buf` are valid for the duration of the call.
    let n = unsafe { func(ops.ctx, tz_bytes.as_ptr(), tz_bytes.len(), epoch_ms, buf.as_mut_ptr(), buf.len()) };
    let owned: String;
    let text = if n > 0 && (n as usize) <= buf.len() {
        std::str::from_utf8(&buf[..n as usize]).ok()?
    } else {
        let mut raw = String::with_capacity(64);
        if !call_utf8_into(&mut raw, |ptr, cap| {
            // SAFETY: `tz_bytes` and `ptr[..cap]` are valid for the duration of the call.
            unsafe { func(ops.ctx, tz_bytes.as_ptr(), tz_bytes.len(), epoch_ms, ptr, cap) }
        }) {
            return None;
        }
        owned = raw;
        &owned
    };
    let mut parts = text.split('\x1f');
    let off = parts.next()?.parse::<i32>().ok()?;
    let is_dst = parts.next()? == "1";
    let abbr = parts.next()?.to_owned();
    if parts.next().is_some() {
        return None;
    }
    Some((off, is_dst, abbr))
}

/// Formats `zdt` in its associated timezone via Android `android.icu.text.DateFormat`.
#[allow(dead_code)]
pub(crate) fn format_zoned_date_time_into(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    date_style: Option<DateStyle>,
    time_style: Option<TimeStyle>,
    show_time_zone: bool,
    out: &mut String,
) -> bool {
    let Some(ops) = active_ext_ops() else {
        return false;
    };
    let Some(func) = ops.format_zoned_date_time else {
        return false;
    };
    let Some(epoch_ms) = zdt.epoch_seconds().checked_mul(1_000) else {
        return false;
    };
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    let tz = zdt.time_zone().as_str().as_bytes();
    let ds = date_style.map_or(-1i8, |d| d as i8);
    let ts = time_style.map_or(-1i8, |t| t as i8);
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag`, `tz`, and `ptr[..cap]` are valid for the duration of the call.
        unsafe {
            func(
                ops.ctx,
                tag.as_ptr(),
                tag.len(),
                epoch_ms,
                tz.as_ptr(),
                tz.len(),
                ds,
                ts,
                u8::from(show_time_zone),
                ptr,
                cap,
            )
        }
    })
}

/// Formats `zdt` using a UTS #35 skeleton via Android `DateTimePatternGenerator`.
#[allow(dead_code)]
pub(crate) fn format_date_time_skeleton_into(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    skeleton: &str,
    out: &mut String,
) -> bool {
    let Some(ops) = active_ext_ops() else {
        return false;
    };
    let Some(func) = ops.format_date_time_skeleton else {
        return false;
    };
    let Some(epoch_ms) = zdt.epoch_seconds().checked_mul(1_000) else {
        return false;
    };
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    let tz = zdt.time_zone().as_str().as_bytes();
    let sk = skeleton.as_bytes();
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag`, `tz`, `sk`, and `ptr[..cap]` are valid for the duration of the call.
        unsafe {
            func(
                ops.ctx,
                tag.as_ptr(),
                tag.len(),
                epoch_ms,
                tz.as_ptr(),
                tz.len(),
                sk.as_ptr(),
                sk.len(),
                ptr,
                cap,
            )
        }
    })
}

/// Compares `a` and `b` via Android ICU `Collator` when options match native `Collator` strength.
#[allow(dead_code)]
pub(crate) fn compare_localized(
    locale: &LocaleId,
    a: &str,
    b: &str,
    opts: CollationOptions,
) -> Option<Ordering> {
    if opts.numeric
        || opts.ignore_punctuation
        || opts.case_first != crate::collate::CaseFirst::Default
        || opts.sensitivity == crate::collate::CollationSensitivity::Case
    {
        return None;
    }
    let ops = active_ext_ops()?;
    let func = ops.compare_localized?;
    let key = canonical_tag_key(locale)?;
    let tag = key.as_bytes();
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    // SAFETY: `tag`, `ab`, and `bb` are valid UTF-8 slices for the duration of the call.
    let rc = unsafe {
        func(
            ops.ctx,
            tag.as_ptr(),
            tag.len(),
            ab.as_ptr(),
            ab.len(),
            bb.as_ptr(),
            bb.len(),
            opts.sensitivity as u8,
        )
    };
    match rc {
        -1 => Some(Ordering::Less),
        0 => Some(Ordering::Equal),
        1 => Some(Ordering::Greater),
        _ => None,
    }
}
