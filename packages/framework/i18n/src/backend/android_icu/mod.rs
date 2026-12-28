//! Zero-dependency C-ABI bridge for Android's built-in `android.icu.text.*` /
//! `android.icu.util.*` formatters (`API 24+`).
//!
//! Android NDK `libicu.so` exposes `uloc_*` / `ubrk_*` / `unorm2_*` only (not
//! `unum_*` / `udat_*` / `uplrules_*`). An Android host (via `packages/framework/i18n/android`)
//! registers a process-wide static [`AndroidIcuOps`] callback table via
//! [`register_android_icu_ops`] (or C symbol `nv_i18n_register_android_ops`).
//!
//! When registered, [`crate::NativeI18nBackend`] invokes the host's real
//! `android.icu` formatters through a stack-resident `[u8; 160]` UTF-8 buffer
//! (0 Rust heap allocations on the common path); when unregistered or on error,
//! calls degrade cleanly to [`crate::BuiltinI18nBackend`].

use std::ffi::c_void;
use std::ops::Deref;
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use crate::format::{
    CalendarDate, CalendarTime, DateStyle, LocaleMetadata, MeasurementSystem, NumberFormatOptions,
    RelativeUnit, TimeStyle, Weekday,
};
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};

use super::icu_common::{
    IcuLocaleKey, clamp_fraction_digits, parse_icu_locale_identifier,
};

#[inline]
pub(super) fn canonical_tag_key(locale: &LocaleId) -> Option<IcuLocaleKey> {
    let mut key = IcuLocaleKey::empty();
    locale.write_canonical_tag(&mut key).ok()?;
    Some(key)
}

/// ABI version expected in [`AndroidIcuOps::abi_version`].
pub const ANDROID_ICU_OPS_ABI_VERSION: u32 = 1;

const STACK_BUF_CAP: usize = 160;
const MAX_RETRY_CAP: usize = 4096;
const MILLIS_PER_DAY: i64 = 86_400_000;

const PLURAL_CATEGORIES: [PluralCategory; 6] = [
    PluralCategory::Zero,
    PluralCategory::One,
    PluralCategory::Two,
    PluralCategory::Few,
    PluralCategory::Many,
    PluralCategory::Other,
];

const MEASUREMENT_SYSTEMS: [MeasurementSystem; 3] = [
    MeasurementSystem::Metric,
    MeasurementSystem::Uk,
    MeasurementSystem::Us,
];

/// C-ABI callback writing a UTF-8 locale tag into `out_buf`.
pub type AndroidSystemLocaleFn =
    unsafe extern "C" fn(ctx: *mut c_void, out_buf: *mut u8, out_cap: usize) -> isize;
/// C-ABI callback evaluating CLDR plural category (`0..=5`, or `< 0` on error).
pub type AndroidPluralCategoryFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    kind: u8,
    value: f64,
) -> i32;
/// C-ABI callback formatting a floating-point number with `style`, `rounding`, grouping, and fraction bounds.
pub type AndroidFormatNumberFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    value: f64,
    style: u8,
    rounding: u8,
    use_grouping: u8,
    min_frac: i8,
    max_frac: i8,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback formatting a 64-bit signed integer.
pub type AndroidFormatIntegerFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    value: i64,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback formatting a currency amount with a 3-letter ISO-4217 code.
pub type AndroidFormatCurrencyFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    amount: f64,
    currency: *const u8,
    currency_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback formatting a UTC date (`epoch_ms`) with `style` (`DateStyle as u8`).
pub type AndroidFormatDateFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    epoch_ms: i64,
    style: u8,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback formatting a UTC wall-clock time (`sec_of_day` in `0..86400`) with `style` (`TimeStyle as u8`).
pub type AndroidFormatTimeFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    sec_of_day: i32,
    style: u8,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback formatting a numeric relative time offset (`unit = RelativeUnit as u8`).
pub type AndroidFormatRelativeFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    value: i64,
    unit: u8,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;
/// C-ABI callback returning first day of week (`0 = Sunday ..= 6 = Saturday`, or `< 0`).
pub type AndroidFirstDayFn =
    unsafe extern "C" fn(ctx: *mut c_void, locale: *const u8, locale_len: usize) -> i32;
/// C-ABI callback writing `\x1f`-delimited locale metadata into `out_buf`.
pub type AndroidLocaleMetadataFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    locale: *const u8,
    locale_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
) -> isize;

/// C-ABI callback table populated by an Android JNI host (`packages/framework/i18n/android`)
/// backed by `android.icu.text.*` and `android.icu.util.*`.
///
/// Every UTF-8 writing callback writes up to `out_cap` bytes into `out_buf` and returns:
/// - `< 0` on error / unsupported (caller falls back cleanly to built-in CLDR),
/// - `0..=out_cap` as the exact byte length written,
/// - `> out_cap` as the required byte length so the caller can retry once with a larger buffer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AndroidIcuOps {
    /// Must equal [`ANDROID_ICU_OPS_ABI_VERSION`].
    pub abi_version: u32,
    /// Opaque host context pointer passed verbatim to every callback.
    pub ctx: *mut c_void,
    /// Writes the active OS default BCP-47 locale tag into `out_buf`.
    pub system_locale: Option<AndroidSystemLocaleFn>,
    /// Evaluates CLDR plural category (`kind`: `0 = Cardinal`, `1 = Ordinal`) returning `0..=5` or `< 0`.
    pub plural_category: Option<AndroidPluralCategoryFn>,
    /// Formats a double using `style` (`NumberStyle as u8`), `rounding` (`RoundingMode as u8`),
    /// `use_grouping` (`0`/`1`), and `min_frac`/`max_frac` (`-1` = unset).
    pub format_number: Option<AndroidFormatNumberFn>,
    /// Formats a signed 64-bit integer with full 64-bit precision.
    pub format_integer: Option<AndroidFormatIntegerFn>,
    /// Formats a currency amount using an uppercase 3-letter ISO-4217 code.
    pub format_currency: Option<AndroidFormatCurrencyFn>,
    /// Formats a UTC date (`epoch_ms`) using `style` (`DateStyle as u8`).
    pub format_date: Option<AndroidFormatDateFn>,
    /// Formats a UTC wall-clock time (`sec_of_day` in `0..86400`) using `style` (`TimeStyle as u8`).
    pub format_time: Option<AndroidFormatTimeFn>,
    /// Formats a relative time offset (`value` signed, `unit = RelativeUnit as u8`).
    pub format_relative_time: Option<AndroidFormatRelativeFn>,
    /// Returns first day of week (`0 = Sunday ..= 6 = Saturday`), or `< 0` on failure.
    pub first_day_of_week: Option<AndroidFirstDayFn>,
    /// Writes `\x1f`-delimited `decimal\x1fgrouping\x1fcurrency_symbol\x1fcurrency_code\x1fmeasurement_u8`.
    pub locale_metadata: Option<AndroidLocaleMetadataFn>,
}

// SAFETY: `AndroidIcuOps` holds only function pointers and an opaque host context
// that Android JNI implementations synchronize internally (cached `JavaVM*` + global `jclass`).
unsafe impl Send for AndroidIcuOps {}
// SAFETY: See above.
unsafe impl Sync for AndroidIcuOps {}

static ANDROID_OPS: AtomicPtr<AndroidIcuOps> = AtomicPtr::new(ptr::null_mut());
static ACTIVE_BASE_CALLS: AtomicUsize = AtomicUsize::new(0);

struct BaseOpsGuard {
    ops: &'static AndroidIcuOps,
}

impl Deref for BaseOpsGuard {
    type Target = AndroidIcuOps;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.ops
    }
}

impl Drop for BaseOpsGuard {
    #[inline]
    fn drop(&mut self) {
        ACTIVE_BASE_CALLS.fetch_sub(1, Ordering::Release);
    }
}

fn drain_active_base_calls() {
    while ACTIVE_BASE_CALLS.load(Ordering::SeqCst) != 0 {
        std::hint::spin_loop();
    }
}

/// Registers (or clears when `None`) the process-wide Android `android.icu` bridge ops table.
///
/// Rejects tables whose [`AndroidIcuOps::abi_version`] does not match
/// [`ANDROID_ICU_OPS_ABI_VERSION`], returning `false`. Clearing drains in-flight calls before returning.
pub fn register_android_icu_ops(ops: Option<&'static AndroidIcuOps>) -> bool {
    match ops {
        Some(table) => {
            if table.abi_version != ANDROID_ICU_OPS_ABI_VERSION {
                return false;
            }
            ANDROID_OPS.store(ptr::from_ref(table).cast_mut(), Ordering::SeqCst);
            true
        }
        None => {
            ANDROID_OPS.store(ptr::null_mut(), Ordering::SeqCst);
            drain_active_base_calls();
            true
        }
    }
}

/// C-ABI registration entrypoint callable directly from `packages/framework/i18n/android/jni/bridge.c`.
///
/// # Safety
/// When non-null, `ops` must remain valid and immutable until unregistered with `NULL`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_i18n_register_android_ops(ops: *const AndroidIcuOps) -> i32 {
    if ops.is_null() {
        ANDROID_OPS.store(ptr::null_mut(), Ordering::SeqCst);
        drain_active_base_calls();
        return 0;
    }
    // SAFETY: Caller upholds lifetime and alignment contract of `ops`.
    let table = unsafe { &*ops };
    if table.abi_version != ANDROID_ICU_OPS_ABI_VERSION {
        return -1;
    }
    ANDROID_OPS.store(ops.cast_mut(), Ordering::SeqCst);
    0
}

#[inline]
fn active_ops() -> Option<BaseOpsGuard> {
    ACTIVE_BASE_CALLS.fetch_add(1, Ordering::SeqCst);
    let ptr = ANDROID_OPS.load(Ordering::SeqCst);
    if ptr.is_null() {
        ACTIVE_BASE_CALLS.fetch_sub(1, Ordering::Release);
        return None;
    }
    // SAFETY: Non-null pointer remains valid while `ACTIVE_BASE_CALLS > 0` because unregister drains.
    Some(BaseOpsGuard { ops: unsafe { &*ptr } })
}

#[inline]
pub(super) fn call_utf8_capped_into<const STACK: usize>(
    out: &mut String,
    max_retry_cap: usize,
    mut f: impl FnMut(*mut u8, usize) -> isize,
) -> bool {
    let mut stack = [0u8; STACK];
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
    if len > max_retry_cap {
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

#[inline]
pub(super) fn call_utf8_into(out: &mut String, f: impl FnMut(*mut u8, usize) -> isize) -> bool {
    call_utf8_capped_into::<STACK_BUF_CAP>(out, MAX_RETRY_CAP, f)
}

/// Queries the active OS default locale via Android `ULocale.getDefault()`.
pub(crate) fn system_locale() -> Option<LocaleId> {
    let ops = active_ops()?;
    let func = ops.system_locale?;
    let mut buf = String::new();
    if !call_utf8_into(&mut buf, |ptr, cap| {
        // SAFETY: `ptr` points to a writable buffer of `cap` bytes.
        unsafe { func(ops.ctx, ptr, cap) }
    }) {
        return None;
    }
    parse_icu_locale_identifier(buf.trim())
}

/// Evaluates CLDR plural category via Android `PluralRules` for exact integer operands (`v == 0`).
pub(crate) fn plural_category(
    locale: &LocaleId,
    kind: PluralKind,
    operands: PluralOperands,
) -> Option<PluralCategory> {
    if operands.v != 0 {
        return None;
    }
    let ops = active_ops()?;
    let func = ops.plural_category?;
    let key = canonical_tag_key(locale)?;
    let tag = key.as_bytes();
    // SAFETY: `tag` is a valid UTF-8 byte slice for the duration of the call.
    let raw = unsafe { func(ops.ctx, tag.as_ptr(), tag.len(), kind as u8, operands.n) };
    usize::try_from(raw)
        .ok()
        .and_then(|idx| PLURAL_CATEGORIES.get(idx).copied())
}

/// Formats `value` into `out` via Android `android.icu.text.NumberFormat`.
pub(crate) fn format_number_into(
    locale: &LocaleId,
    value: f64,
    opts: NumberFormatOptions,
    out: &mut String,
) -> bool {
    let Some(ops) = active_ops() else {
        return false;
    };
    let Some(func) = ops.format_number else {
        return false;
    };
    let (min_frac, max_frac) = clamp_fraction_digits(opts);
    let normalized = if value == 0.0 { 0.0 } else { value };
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag` and `ptr[..cap]` are valid for the duration of the call.
        unsafe {
            func(
                ops.ctx,
                tag.as_ptr(),
                tag.len(),
                normalized,
                opts.style as u8,
                opts.rounding_mode as u8,
                u8::from(opts.use_grouping),
                min_frac,
                max_frac,
                ptr,
                cap,
            )
        }
    })
}

/// Formats a 64-bit signed integer with full precision via Android `NumberFormat`.
pub(crate) fn format_integer_into(locale: &LocaleId, value: i64, out: &mut String) -> bool {
    let Some(ops) = active_ops() else {
        return false;
    };
    let Some(func) = ops.format_integer else {
        return false;
    };
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag` and `ptr[..cap]` are valid for the duration of the call.
        unsafe { func(ops.ctx, tag.as_ptr(), tag.len(), value, ptr, cap) }
    })
}

/// Formats a monetary amount via Android `NumberFormat.getCurrencyInstance`.
pub(crate) fn format_currency_into(
    locale: &LocaleId,
    amount: f64,
    currency: &str,
    out: &mut String,
) -> bool {
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    let Some(ops) = active_ops() else {
        return false;
    };
    let Some(func) = ops.format_currency else {
        return false;
    };
    let normalized = if amount == 0.0 { 0.0 } else { amount };
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    let cur = currency.as_bytes();
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag`, `cur`, and `ptr[..cap]` are valid for the duration of the call.
        unsafe {
            func(
                ops.ctx,
                tag.as_ptr(),
                tag.len(),
                normalized,
                cur.as_ptr(),
                cur.len(),
                ptr,
                cap,
            )
        }
    })
}

/// Formats `date` in UTC via Android `DateFormat`.
pub(crate) fn format_date_into(
    locale: &LocaleId,
    date: CalendarDate,
    style: DateStyle,
    out: &mut String,
) -> bool {
    let Some(ops) = active_ops() else {
        return false;
    };
    let Some(func) = ops.format_date else {
        return false;
    };
    let Some(epoch_ms) = date.days_since_unix_epoch().checked_mul(MILLIS_PER_DAY) else {
        return false;
    };
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag` and `ptr[..cap]` are valid for the duration of the call.
        unsafe { func(ops.ctx, tag.as_ptr(), tag.len(), epoch_ms, style as u8, ptr, cap) }
    })
}

/// Formats wall-clock `time` in UTC via Android `DateFormat` / `DateTimePatternGenerator`.
pub(crate) fn format_time_into(
    locale: &LocaleId,
    time: CalendarTime,
    style: TimeStyle,
    out: &mut String,
) -> bool {
    let Some(ops) = active_ops() else {
        return false;
    };
    let Some(func) = ops.format_time else {
        return false;
    };
    let sec_of_day = i32::from(time.hour) * 3600 + i32::from(time.minute) * 60 + i32::from(time.second);
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag` and `ptr[..cap]` are valid for the duration of the call.
        unsafe { func(ops.ctx, tag.as_ptr(), tag.len(), sec_of_day, style as u8, ptr, cap) }
    })
}

/// Formats a numeric relative time offset via Android `RelativeDateTimeFormatter`.
pub(crate) fn format_relative_time_into(
    locale: &LocaleId,
    value: i64,
    unit: RelativeUnit,
    out: &mut String,
) -> bool {
    let Some(ops) = active_ops() else {
        return false;
    };
    let Some(func) = ops.format_relative_time else {
        return false;
    };
    let Some(key) = canonical_tag_key(locale) else {
        return false;
    };
    let tag = key.as_bytes();
    call_utf8_into(out, |ptr, cap| {
        // SAFETY: `tag` and `ptr[..cap]` are valid for the duration of the call.
        unsafe { func(ops.ctx, tag.as_ptr(), tag.len(), value, unit as u8, ptr, cap) }
    })
}

/// Queries the locale's conventional first day of the week via Android `Calendar`.
pub(crate) fn first_day_of_week(locale: &LocaleId) -> Option<Weekday> {
    let ops = active_ops()?;
    let func = ops.first_day_of_week?;
    let key = canonical_tag_key(locale)?;
    let tag = key.as_bytes();
    // SAFETY: `tag` is valid for the duration of the call.
    let raw = unsafe { func(ops.ctx, tag.as_ptr(), tag.len()) };
    usize::try_from(raw)
        .ok()
        .and_then(|idx| Weekday::ALL_FROM_SUNDAY.get(idx).copied())
}

/// Queries OS locale metadata (`\x1f`-delimited) via Android `DecimalFormatSymbols` / `LocaleData`.
pub(crate) fn locale_metadata(locale: &LocaleId) -> Option<LocaleMetadata> {
    let ops = active_ops()?;
    let func = ops.locale_metadata?;
    let key = canonical_tag_key(locale)?;
    let tag = key.as_bytes();
    let mut raw = String::new();
    if !call_utf8_into(&mut raw, |ptr, cap| {
        // SAFETY: `tag` and `ptr[..cap]` are valid for the duration of the call.
        unsafe { func(ops.ctx, tag.as_ptr(), tag.len(), ptr, cap) }
    }) {
        return None;
    }
    let mut parts = raw.split('\x1f');
    let decimal_separator = parts.next().filter(|s| !s.is_empty())?.to_owned();
    let grouping_separator = parts.next()?.to_owned();
    let currency_symbol = parts.next().filter(|s| !s.is_empty()).map(str::to_owned);
    let currency_code = parts
        .next()
        .filter(|s| s.len() == 3 && *s != "XXX")
        .map(str::to_owned);
    let ms_idx = parts.next()?.parse::<usize>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let measurement_system = *MEASUREMENT_SYSTEMS.get(ms_idx)?;
    Some(LocaleMetadata {
        decimal_separator,
        grouping_separator,
        currency_symbol,
        currency_code,
        measurement_system,
    })
}

#[cfg(test)]
mod tests;
mod tz;

#[allow(unused_imports)]
pub use tz::{
    ANDROID_ICU_EXT_OPS_ABI_VERSION, AndroidIcuExtOps, register_android_icu_ext_ops,
};
#[allow(unused_imports)]
pub(crate) use tz::{
    compare_localized, format_date_time_skeleton_into, format_zoned_date_time_into,
    list_time_zones, system_time_zone, time_zone_offset_at, time_zone_offset_seconds_at,
};
