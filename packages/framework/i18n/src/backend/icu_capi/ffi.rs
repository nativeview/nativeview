//! Zero-dependency dynamic loader for the unversioned ICU4C C ABI
//! (`icu.dll` on Windows 10 1903+/11, and `/usr/lib/libicucore.dylib` under
//! macOS `#[cfg(test)]` so every symbol & marshaling path is live-verified).

use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;
use std::sync::OnceLock;

use super::super::icu_common::append_utf16_into;

pub(super) type UErrorCode = i32;
pub(super) type UChar = u16;
pub(super) type UDate = f64;
pub(super) type UNumberFormat = c_void;
pub(super) type UDateFormat = c_void;
pub(super) type UDateTimePatternGenerator = c_void;
pub(super) type UCalendar = c_void;
pub(super) type UEnumeration = c_void;
pub(super) type UCollator = c_void;
pub(super) type UPluralRules = c_void;
pub(super) type URelativeDateTimeFormatter = c_void;
pub(super) type UParseError = c_void;
pub(super) type UFieldPosition = c_void;

pub(super) const U_ZERO_ERROR: UErrorCode = 0;
pub(super) const U_BUFFER_OVERFLOW_ERROR: UErrorCode = 15;

#[inline]
pub(super) const fn u_success(code: UErrorCode) -> bool {
    code <= U_ZERO_ERROR
}

// `UNumberFormatStyle` (`<unicode/unum.h>`)
pub(super) const UNUM_DECIMAL: i32 = 1;
pub(super) const UNUM_CURRENCY: i32 = 2;
pub(super) const UNUM_PERCENT: i32 = 3;
pub(super) const UNUM_SCIENTIFIC: i32 = 4;

// `UNumberFormatAttribute` (`<unicode/unum.h>`)
pub(super) const UNUM_GROUPING_USED: i32 = 1;
pub(super) const UNUM_MAX_FRACTION_DIGITS: i32 = 6;
pub(super) const UNUM_MIN_FRACTION_DIGITS: i32 = 7;
pub(super) const UNUM_ROUNDING_MODE: i32 = 11;

// `UNumberFormatTextAttribute` (`<unicode/unum.h>`)
pub(super) const UNUM_CURRENCY_CODE: i32 = 5;

// `UNumberFormatRoundingMode` (`<unicode/unumberoptions.h>`)
pub(super) const UNUM_ROUND_CEILING: i32 = 0;
pub(super) const UNUM_ROUND_FLOOR: i32 = 1;
pub(super) const UNUM_ROUND_DOWN: i32 = 2;
pub(super) const UNUM_ROUND_HALFEVEN: i32 = 4;
pub(super) const UNUM_ROUND_HALFUP: i32 = 6;

// `UNumberFormatSymbol` (`<unicode/unum.h>`)
pub(super) const UNUM_DECIMAL_SEPARATOR_SYMBOL: i32 = 0;
pub(super) const UNUM_GROUPING_SEPARATOR_SYMBOL: i32 = 1;
pub(super) const UNUM_CURRENCY_SYMBOL: i32 = 8;
pub(super) const UNUM_INTL_CURRENCY_SYMBOL: i32 = 9;

// `UDateFormatStyle` (`<unicode/udat.h>`)
pub(super) const UDAT_LONG: i32 = 1;
pub(super) const UDAT_MEDIUM: i32 = 2;
pub(super) const UDAT_SHORT: i32 = 3;
pub(super) const UDAT_NONE: i32 = -1;
pub(super) const UDAT_PATTERN: i32 = -2;

// `UCalendarType` / `UCalendarAttribute` / `UCalendarDateFields` (`<unicode/ucal.h>`)
pub(super) const UCAL_GREGORIAN: i32 = 1;
pub(super) const UCAL_FIRST_DAY_OF_WEEK: i32 = 1;
#[cfg(target_os = "windows")]
pub(super) const UCAL_ZONE_OFFSET: i32 = 15;
#[cfg(target_os = "windows")]
pub(super) const UCAL_DST_OFFSET: i32 = 16;

// `UColAttribute` / `UColAttributeValue` (`<unicode/ucol.h>`)
#[cfg(target_os = "windows")]
pub(super) const UCOL_CASE_FIRST: i32 = 2;
#[cfg(target_os = "windows")]
pub(super) const UCOL_STRENGTH: i32 = 5;
#[cfg(target_os = "windows")]
pub(super) const UCOL_NUMERIC_COLLATION: i32 = 7;
#[cfg(target_os = "windows")]
pub(super) const UCOL_ALTERNATE_HANDLING: i32 = 1;
#[cfg(target_os = "windows")]
pub(super) const UCOL_PRIMARY: i32 = 0;
#[cfg(target_os = "windows")]
pub(super) const UCOL_SECONDARY: i32 = 1;
#[cfg(target_os = "windows")]
pub(super) const UCOL_TERTIARY: i32 = 2;
#[cfg(target_os = "windows")]
pub(super) const UCOL_OFF: i32 = 16;
#[cfg(target_os = "windows")]
pub(super) const UCOL_ON: i32 = 17;
#[cfg(target_os = "windows")]
pub(super) const UCOL_SHIFTED: i32 = 20;
#[cfg(target_os = "windows")]
pub(super) const UCOL_LOWER_FIRST: i32 = 24;
#[cfg(target_os = "windows")]
pub(super) const UCOL_UPPER_FIRST: i32 = 25;

// `UPluralType` (`<unicode/upluralrules.h>`)
pub(super) const UPLURAL_TYPE_CARDINAL: i32 = 0;
pub(super) const UPLURAL_TYPE_ORDINAL: i32 = 1;

// `UDateRelativeDateTimeFormatterStyle` / `URelativeDateTimeUnit` / `UDisplayContext`
pub(super) const UDAT_STYLE_LONG: i32 = 0;
pub(super) const UDISPCTX_CAPITALIZATION_NONE: i32 = 1 << 8;
pub(super) const UDAT_REL_UNIT_YEAR: i32 = 0;
pub(super) const UDAT_REL_UNIT_MONTH: i32 = 2;
pub(super) const UDAT_REL_UNIT_WEEK: i32 = 3;
pub(super) const UDAT_REL_UNIT_DAY: i32 = 4;
pub(super) const UDAT_REL_UNIT_HOUR: i32 = 5;
pub(super) const UDAT_REL_UNIT_MINUTE: i32 = 6;
pub(super) const UDAT_REL_UNIT_SECOND: i32 = 7;

// `UMeasurementSystem` (`<unicode/ulocdata.h>`)
pub(super) const UMS_SI: i32 = 0;
pub(super) const UMS_US: i32 = 1;
pub(super) const UMS_UK: i32 = 2;

/// Resolved ICU4C C-ABI function pointer table loaded once per process.
#[allow(dead_code)]
pub(super) struct IcuApi {
    pub uloc_get_default: unsafe extern "C" fn() -> *const c_char,
    pub unum_open: unsafe extern "C" fn(
        style: i32,
        pattern: *const UChar,
        pattern_len: i32,
        locale: *const c_char,
        parse_err: *mut UParseError,
        status: *mut UErrorCode,
    ) -> *mut UNumberFormat,
    pub unum_close: unsafe extern "C" fn(*mut UNumberFormat),
    pub unum_set_attribute: unsafe extern "C" fn(*mut UNumberFormat, i32, i32),
    pub unum_set_text_attribute: unsafe extern "C" fn(
        *mut UNumberFormat,
        i32,
        *const UChar,
        i32,
        *mut UErrorCode,
    ),
    pub unum_format_double: unsafe extern "C" fn(
        *const UNumberFormat,
        f64,
        *mut UChar,
        i32,
        *mut UFieldPosition,
        *mut UErrorCode,
    ) -> i32,
    pub unum_format_int64: unsafe extern "C" fn(
        *const UNumberFormat,
        i64,
        *mut UChar,
        i32,
        *mut UFieldPosition,
        *mut UErrorCode,
    ) -> i32,
    pub unum_format_double_currency: unsafe extern "C" fn(
        *const UNumberFormat,
        f64,
        *mut UChar,
        *mut UChar,
        i32,
        *mut UFieldPosition,
        *mut UErrorCode,
    ) -> i32,
    pub unum_get_symbol: unsafe extern "C" fn(
        *const UNumberFormat,
        i32,
        *mut UChar,
        i32,
        *mut UErrorCode,
    ) -> i32,
    pub udat_open: unsafe extern "C" fn(
        time_style: i32,
        date_style: i32,
        locale: *const c_char,
        tz_id: *const UChar,
        tz_id_len: i32,
        pattern: *const UChar,
        pattern_len: i32,
        status: *mut UErrorCode,
    ) -> *mut UDateFormat,
    pub udat_close: unsafe extern "C" fn(*mut UDateFormat),
    pub udat_format: unsafe extern "C" fn(
        *const UDateFormat,
        UDate,
        *mut UChar,
        i32,
        *mut UFieldPosition,
        *mut UErrorCode,
    ) -> i32,
    pub udat_get_calendar: unsafe extern "C" fn(*const UDateFormat) -> *const UCalendar,
    pub udatpg_open:
        Option<unsafe extern "C" fn(*const c_char, *mut UErrorCode) -> *mut UDateTimePatternGenerator>,
    pub udatpg_close: Option<unsafe extern "C" fn(*mut UDateTimePatternGenerator)>,
    pub udatpg_get_best_pattern: Option<
        unsafe extern "C" fn(
            *mut UDateTimePatternGenerator,
            *const UChar,
            i32,
            *mut UChar,
            i32,
            *mut UErrorCode,
        ) -> i32,
    >,
    pub ucal_open: unsafe extern "C" fn(
        zone_id: *const UChar,
        zone_id_len: i32,
        locale: *const c_char,
        cal_type: i32,
        status: *mut UErrorCode,
    ) -> *mut UCalendar,
    pub ucal_close: unsafe extern "C" fn(*mut UCalendar),
    pub ucal_get_attribute: unsafe extern "C" fn(*const UCalendar, i32) -> i32,
    pub ucal_set_gregorian_change: unsafe extern "C" fn(*mut UCalendar, UDate, *mut UErrorCode),
    pub ucal_get_default_time_zone:
        Option<unsafe extern "C" fn(*mut UChar, i32, *mut UErrorCode) -> i32>,
    pub ucal_open_time_zones: Option<unsafe extern "C" fn(*mut UErrorCode) -> *mut UEnumeration>,
    pub ucal_set_millis: Option<unsafe extern "C" fn(*mut UCalendar, UDate, *mut UErrorCode)>,
    pub ucal_get: Option<unsafe extern "C" fn(*const UCalendar, i32, *mut UErrorCode) -> i32>,
    pub uenum_unext:
        Option<unsafe extern "C" fn(*mut UEnumeration, *mut i32, *mut UErrorCode) -> *const UChar>,
    pub uenum_close: Option<unsafe extern "C" fn(*mut UEnumeration)>,
    pub ucol_open: Option<unsafe extern "C" fn(*const c_char, *mut UErrorCode) -> *mut UCollator>,
    pub ucol_close: Option<unsafe extern "C" fn(*mut UCollator)>,
    pub ucol_set_attribute:
        Option<unsafe extern "C" fn(*mut UCollator, i32, i32, *mut UErrorCode)>,
    pub ucol_strcoll: Option<
        unsafe extern "C" fn(*const UCollator, *const UChar, i32, *const UChar, i32) -> i32,
    >,
    pub uplrules_open_for_type:
        unsafe extern "C" fn(*const c_char, i32, *mut UErrorCode) -> *mut UPluralRules,
    pub uplrules_close: unsafe extern "C" fn(*mut UPluralRules),
    pub uplrules_select:
        unsafe extern "C" fn(*const UPluralRules, f64, *mut UChar, i32, *mut UErrorCode) -> i32,
    pub ureldatefmt_open: unsafe extern "C" fn(
        *const c_char,
        *mut UNumberFormat,
        i32,
        i32,
        *mut UErrorCode,
    ) -> *mut URelativeDateTimeFormatter,
    pub ureldatefmt_close: unsafe extern "C" fn(*mut URelativeDateTimeFormatter),
    pub ureldatefmt_format_numeric: unsafe extern "C" fn(
        *const URelativeDateTimeFormatter,
        f64,
        i32,
        *mut UChar,
        i32,
        *mut UErrorCode,
    ) -> i32,
    pub ulocdata_get_measurement_system:
        Option<unsafe extern "C" fn(*const c_char, *mut UErrorCode) -> i32>,
}

// SAFETY: `IcuApi` holds only read-only C function pointers from a permanently loaded OS library.
unsafe impl Send for IcuApi {}
// SAFETY: `IcuApi` holds only read-only C function pointers from a permanently loaded OS library.
unsafe impl Sync for IcuApi {}

#[cfg(target_os = "windows")]
mod dynlib {
    use std::ffi::{CStr, c_char, c_void};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *const c_void;
    }

    pub(super) fn open_icu() -> Option<*mut c_void> {
        // UTF-16 NUL-terminated `"icu.dll"` (Windows 10 1903+ / Windows 11 system DLL).
        const ICU_DLL_W: [u16; 8] = [
            b'i' as u16,
            b'c' as u16,
            b'u' as u16,
            b'.' as u16,
            b'd' as u16,
            b'l' as u16,
            b'l' as u16,
            0,
        ];
        // SAFETY: `ICU_DLL_W` is a valid NUL-terminated UTF-16 string; handle stays loaded for process life.
        let h = unsafe { LoadLibraryW(ICU_DLL_W.as_ptr()) };
        (!h.is_null()).then_some(h)
    }

    pub(super) unsafe fn sym(handle: *mut c_void, name: &CStr) -> *const c_void {
        // SAFETY: Caller guarantees `handle` is a valid module handle from `open_icu()`.
        unsafe { GetProcAddress(handle, name.as_ptr()) }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod dynlib {
    use std::ffi::{CStr, c_char, c_int, c_void};

    const RTLD_LAZY: c_int = 0x1;
    const RTLD_LOCAL: c_int = 0x4;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    pub(super) fn open_icu() -> Option<*mut c_void> {
        const PATH: &CStr = c"/usr/lib/libicucore.dylib";
        // SAFETY: `PATH` is a static NUL-terminated C string; handle stays loaded for test process life.
        let h = unsafe { dlopen(PATH.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        (!h.is_null()).then_some(h)
    }

    pub(super) unsafe fn sym(handle: *mut c_void, name: &CStr) -> *const c_void {
        // SAFETY: Caller guarantees `handle` is a valid `dlopen` handle.
        unsafe { dlsym(handle, name.as_ptr()).cast_const() }
    }
}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: Caller guarantees `handle` is valid and `T` matches the exact C ABI signature of `name`.
    let ptr = unsafe { dynlib::sym(handle, name) };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: Non-null function pointer loaded from ICU4C library has the exact size of `T` (extern "C" fn).
    Some(unsafe { std::mem::transmute_copy::<*const c_void, T>(&ptr) })
}

fn load_icu_api() -> Option<IcuApi> {
    let handle = dynlib::open_icu()?;
    // SAFETY: Each symbol name is paired with its exact ICU4C C-ABI function signature from `<unicode/*.h>`.
    unsafe {
        Some(IcuApi {
            uloc_get_default: load_sym(handle, c"uloc_getDefault")?,
            unum_open: load_sym(handle, c"unum_open")?,
            unum_close: load_sym(handle, c"unum_close")?,
            unum_set_attribute: load_sym(handle, c"unum_setAttribute")?,
            unum_set_text_attribute: load_sym(handle, c"unum_setTextAttribute")?,
            unum_format_double: load_sym(handle, c"unum_formatDouble")?,
            unum_format_int64: load_sym(handle, c"unum_formatInt64")?,
            unum_format_double_currency: load_sym(handle, c"unum_formatDoubleCurrency")?,
            unum_get_symbol: load_sym(handle, c"unum_getSymbol")?,
            udat_open: load_sym(handle, c"udat_open")?,
            udat_close: load_sym(handle, c"udat_close")?,
            udat_format: load_sym(handle, c"udat_format")?,
            udat_get_calendar: load_sym(handle, c"udat_getCalendar")?,
            udatpg_open: load_sym(handle, c"udatpg_open"),
            udatpg_close: load_sym(handle, c"udatpg_close"),
            udatpg_get_best_pattern: load_sym(handle, c"udatpg_getBestPattern"),
            ucal_open: load_sym(handle, c"ucal_open")?,
            ucal_close: load_sym(handle, c"ucal_close")?,
            ucal_get_attribute: load_sym(handle, c"ucal_getAttribute")?,
            ucal_set_gregorian_change: load_sym(handle, c"ucal_setGregorianChange")?,
            ucal_get_default_time_zone: load_sym(handle, c"ucal_getDefaultTimeZone"),
            ucal_open_time_zones: load_sym(handle, c"ucal_openTimeZones"),
            ucal_set_millis: load_sym(handle, c"ucal_setMillis"),
            ucal_get: load_sym(handle, c"ucal_get"),
            uenum_unext: load_sym(handle, c"uenum_unext"),
            uenum_close: load_sym(handle, c"uenum_close"),
            ucol_open: load_sym(handle, c"ucol_open"),
            ucol_close: load_sym(handle, c"ucol_close"),
            ucol_set_attribute: load_sym(handle, c"ucol_setAttribute"),
            ucol_strcoll: load_sym(handle, c"ucol_strcoll"),
            uplrules_open_for_type: load_sym(handle, c"uplrules_openForType")?,
            uplrules_close: load_sym(handle, c"uplrules_close")?,
            uplrules_select: load_sym(handle, c"uplrules_select")?,
            ureldatefmt_open: load_sym(handle, c"ureldatefmt_open")?,
            ureldatefmt_close: load_sym(handle, c"ureldatefmt_close")?,
            ureldatefmt_format_numeric: load_sym(handle, c"ureldatefmt_formatNumeric")?,
            ulocdata_get_measurement_system: load_sym(handle, c"ulocdata_getMeasurementSystem"),
        })
    }
}

static ICU_API: OnceLock<Option<IcuApi>> = OnceLock::new();

#[inline]
pub(super) fn api() -> Option<&'static IcuApi> {
    ICU_API.get_or_init(load_icu_api).as_ref()
}

/// Owned RAII guard for an ICU4C opaque handle, closing via `close_fn` on `Drop`.
pub(super) struct IcuHandle<T> {
    ptr: NonNull<T>,
    close_fn: unsafe extern "C" fn(*mut T),
}

impl<T> IcuHandle<T> {
    #[inline]
    pub(super) fn new(ptr: *mut T, close_fn: unsafe extern "C" fn(*mut T)) -> Option<Self> {
        NonNull::new(ptr).map(|ptr| Self { ptr, close_fn })
    }

    #[inline]
    pub(super) fn as_ptr(&self) -> *mut T {
        self.ptr.as_ptr()
    }

    #[inline]
    pub(super) fn as_const_ptr(&self) -> *const T {
        self.ptr.as_ptr().cast_const()
    }
}

impl<T> Drop for IcuHandle<T> {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` was created by the matching ICU `*_open` call and is owned exclusively.
        unsafe { (self.close_fn)(self.ptr.as_ptr()) };
    }
}

/// Calls an ICU4C UTF-16 formatting function using a 128-unit stack buffer first
/// (zero heap allocations on steady-state paths), retrying with a heap buffer only
/// if ICU reports `U_BUFFER_OVERFLOW_ERROR`.
pub(super) fn format_u16_into(
    out: &mut String,
    mut call: impl FnMut(*mut UChar, i32, *mut UErrorCode) -> i32,
) -> bool {
    const STACK_CAP: usize = 128;
    let mut stack = [0u16; STACK_CAP];
    let mut status = U_ZERO_ERROR;
    let len = call(stack.as_mut_ptr(), STACK_CAP as i32, &mut status);
    if u_success(status) && len >= 0 && (len as usize) <= STACK_CAP {
        append_utf16_into(&stack[..len as usize], out);
        return true;
    }
    if status != U_BUFFER_OVERFLOW_ERROR || len <= 0 || len > 16_384 {
        return false;
    }
    let needed = len as usize;
    let mut heap = vec![0u16; needed + 1];
    status = U_ZERO_ERROR;
    let len2 = call(heap.as_mut_ptr(), heap.len() as i32, &mut status);
    if u_success(status) && len2 >= 0 && (len2 as usize) <= heap.len() {
        append_utf16_into(&heap[..len2 as usize], out);
        return true;
    }
    false
}
