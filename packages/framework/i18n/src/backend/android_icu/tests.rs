use super::*;
use std::sync::Mutex;

static TEST_GUARD: Mutex<()> = Mutex::new(());

unsafe fn write_bytes(src: &[u8], out_buf: *mut u8, out_cap: usize) -> isize {
    if src.len() <= out_cap {
        // SAFETY: Caller guarantees `out_buf` has `out_cap >= src.len()` writable bytes.
        unsafe { ptr::copy_nonoverlapping(src.as_ptr(), out_buf, src.len()) };
    }
    src.len() as isize
}

unsafe extern "C" fn mock_sys_locale(_: *mut c_void, out: *mut u8, cap: usize) -> isize {
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(b"de_DE@fw=mon;hours=h23", out, cap) }
}

unsafe extern "C" fn mock_plural(_: *mut c_void, _: *const u8, _: usize, kind: u8, v: f64) -> i32 {
    if kind == PluralKind::Ordinal as u8 && (v - 2.0).abs() < f64::EPSILON {
        PluralCategory::Two as i32
    } else if (v - 1.0).abs() < f64::EPSILON {
        PluralCategory::One as i32
    } else {
        PluralCategory::Other as i32
    }
}

unsafe extern "C" fn mock_number(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    v: f64,
    _: u8,
    _: u8,
    _: u8,
    _: i8,
    _: i8,
    out: *mut u8,
    cap: usize,
) -> isize {
    if v == 0.0 {
        // SAFETY: Test harness passes writable `out[..cap]`.
        return unsafe { write_bytes(b"android:0.00", out, cap) };
    }
    let s = format!("android:{v:.2}");
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(s.as_bytes(), out, cap) }
}

unsafe extern "C" fn mock_integer(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    v: i64,
    out: *mut u8,
    cap: usize,
) -> isize {
    if v == i64::MAX {
        let long = "9".repeat(STACK_BUF_CAP + 12);
        // SAFETY: Test harness passes writable `out[..cap]`.
        return unsafe { write_bytes(long.as_bytes(), out, cap) };
    }
    if v == 42 {
        // SAFETY: Test harness passes writable `out[..cap]`.
        return unsafe { write_bytes(b"int:42", out, cap) };
    }
    let s = format!("int:{v}");
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(s.as_bytes(), out, cap) }
}

unsafe extern "C" fn mock_currency(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    amount: f64,
    cur: *const u8,
    cur_len: usize,
    out: *mut u8,
    cap: usize,
) -> isize {
    // SAFETY: Caller passes valid 3-letter ASCII ISO-4217 currency bytes.
    let code = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(cur, cur_len)) };
    let s = format!("{code} {amount:.2}");
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(s.as_bytes(), out, cap) }
}

unsafe extern "C" fn mock_date(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    epoch_ms: i64,
    style: u8,
    out: *mut u8,
    cap: usize,
) -> isize {
    let s = format!("date:{epoch_ms}:{style}");
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(s.as_bytes(), out, cap) }
}

unsafe extern "C" fn mock_time(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    sec: i32,
    style: u8,
    out: *mut u8,
    cap: usize,
) -> isize {
    let s = format!("time:{sec}:{style}");
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(s.as_bytes(), out, cap) }
}

unsafe extern "C" fn mock_rel(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    val: i64,
    unit: u8,
    out: *mut u8,
    cap: usize,
) -> isize {
    let s = format!("rel:{val}:{unit}");
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(s.as_bytes(), out, cap) }
}

unsafe extern "C" fn mock_first_day(_: *mut c_void, _: *const u8, _: usize) -> i32 {
    Weekday::Monday as i32
}

unsafe extern "C" fn mock_meta(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    out: *mut u8,
    cap: usize,
) -> isize {
    // SAFETY: Test harness passes writable `out[..cap]`.
    unsafe { write_bytes(",\x1f.\x1f€\x1fEUR\x1f0".as_bytes(), out, cap) }
}

static MOCK_OPS: AndroidIcuOps = AndroidIcuOps {
    abi_version: ANDROID_ICU_OPS_ABI_VERSION,
    ctx: ptr::null_mut(),
    system_locale: Some(mock_sys_locale),
    plural_category: Some(mock_plural),
    format_number: Some(mock_number),
    format_integer: Some(mock_integer),
    format_currency: Some(mock_currency),
    format_date: Some(mock_date),
    format_time: Some(mock_time),
    format_relative_time: Some(mock_rel),
    first_day_of_week: Some(mock_first_day),
    locale_metadata: Some(mock_meta),
};

static BAD_VERSION_OPS: AndroidIcuOps = AndroidIcuOps {
    abi_version: 99,
    ..MOCK_OPS
};

#[test]
fn registers_dispatches_retries_and_unregisters_cleanly() {
    let _lock = TEST_GUARD.lock().unwrap();
    register_android_icu_ops(None);
    assert!(!register_android_icu_ops(Some(&BAD_VERSION_OPS)));
    assert!(system_locale().is_none());

    assert!(register_android_icu_ops(Some(&MOCK_OPS)));
    let en = LocaleId::parse("en-US").unwrap();

    assert_eq!(
        system_locale().unwrap().canonical_tag(),
        "de-DE-u-fw-mon-hc-h23"
    );
    assert_eq!(
        plural_category(&en, PluralKind::Ordinal, PluralOperands::from_int(2)),
        Some(PluralCategory::Two)
    );
    assert_eq!(
        plural_category(&en, PluralKind::Cardinal, PluralOperands::parse("1.0").unwrap()),
        None
    );

    let mut out = String::with_capacity(STACK_BUF_CAP);
    assert!(format_number_into(&en, -0.0, NumberFormatOptions::default(), &mut out));
    assert_eq!(out, "android:0.00");

    out.clear();
    assert!(format_integer_into(&en, 42, &mut out));
    assert_eq!(out, "int:42");

    // Oversized output triggers bounded single heap retry.
    out.clear();
    assert!(format_integer_into(&en, i64::MAX, &mut out));
    assert_eq!(out.len(), STACK_BUF_CAP + 12);

    out.clear();
    assert!(format_currency_into(&en, 19.5, "EUR", &mut out));
    assert_eq!(out, "EUR 19.50");
    assert!(!format_currency_into(&en, 19.5, "INVALID", &mut out));

    out.clear();
    let d = CalendarDate::new(1970, 1, 2).unwrap();
    assert!(format_date_into(&en, d, DateStyle::Medium, &mut out));
    assert_eq!(out, "date:86400000:1");

    out.clear();
    let t = CalendarTime::new(1, 2, 3).unwrap();
    assert!(format_time_into(&en, t, TimeStyle::Short, &mut out));
    assert_eq!(out, "time:3723:0");

    out.clear();
    assert!(format_relative_time_into(&en, -3, RelativeUnit::Day, &mut out));
    assert_eq!(out, "rel:-3:3");

    assert_eq!(first_day_of_week(&en), Some(Weekday::Monday));
    let meta = locale_metadata(&en).unwrap();
    assert_eq!(meta.decimal_separator, ",");
    assert_eq!(meta.grouping_separator, ".");
    assert_eq!(meta.currency_symbol.as_deref(), Some("€"));
    assert_eq!(meta.currency_code.as_deref(), Some("EUR"));
    assert_eq!(meta.measurement_system, MeasurementSystem::Metric);

    register_android_icu_ops(None);
    assert!(system_locale().is_none());
}
