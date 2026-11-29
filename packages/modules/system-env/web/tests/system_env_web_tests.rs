//! Zero-allocation `CountingAlloc` and Direct-FFI `WebThemeWatcher` event-sink tests for
//! `nve-system-env-web`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use nve_abi::{
    ColorScheme, ContrastLevel, HostServiceId, NveDirectEventSink, NveModStatus, SurfaceToken,
    NVE_DIRECT_EVENT_FLAG_RETAINED,
};
use nve_system_env::generated::SystemEnvBackend as GeneratedSystemEnvBackend;
use nve_system_env::{
    box_system_env_backend_host_ops, decode_locale_changed_event, DirectSystemEnvClient,
    SystemEnvBackend, ThemeSnapshot, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED,
    NVE_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nve_system_env_web::{
    locale_from_browser_fields, theme_from_media_flag_bits, theme_from_media_flags, WebSystemEnv,
    WebThemeWatcher, MEDIA_FLAG_CONTRAST_MORE, MEDIA_FLAG_DARK, MEDIA_FLAG_FORCED_COLORS,
};

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static THREAD_ALLOCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// SAFETY: Delegates directly to `System` while counting allocations on the tracked test thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwarded unchanged to the global `System` allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` came from `System::alloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_thread_allocs<F: FnOnce() -> R, R>(f: F) -> (R, usize) {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|flag| flag.set(true));
    let out = f();
    TRACK_THREAD.with(|flag| flag.set(false));
    (out, THREAD_ALLOCS.with(|c| c.get()))
}

#[test]
fn web_system_env_get_theme_is_zero_alloc_and_watcher_emits_retained_direct_events() {
    let (_, probe) = count_thread_allocs(|| std::hint::black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let initial = theme_from_media_flags(true, true, true, false, 2.0, 1.5);
    assert_eq!(initial.color_scheme, Some(ColorScheme::Dark));
    assert_eq!(initial.contrast, ContrastLevel::High);
    assert!(initial.reduced_motion);
    assert_eq!(initial.font_scale_x1000, 1500);
    assert_eq!(initial.scale_factor_x100, 200);

    // Sanitize invalid/extreme browser font scales.
    assert_eq!(theme_from_media_flags(false, false, false, false, 1.0, f32::NAN).font_scale_x1000, 1000);
    assert_eq!(theme_from_media_flags(false, false, false, false, 1.0, -2.0).font_scale_x1000, 1000);
    assert_eq!(theme_from_media_flags(false, false, false, false, 1.0, 0.1).font_scale_x1000, 500);
    assert_eq!(theme_from_media_flags(false, false, false, false, 1.0, 8.0).font_scale_x1000, 3500);

    let locale = locale_from_browser_fields("ar-EG", Some("Africa/Cairo"), true);
    assert_eq!(locale.tag, "ar-EG");
    assert_eq!(locale.timezone, "Africa/Cairo");

    let env = Arc::new(WebSystemEnv::with_initial(initial, locale));
    let ops = box_system_env_backend_host_ops(Arc::clone(&env));
    let direct =
        DirectSystemEnvClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("valid host ops");

    let (raw_theme, allocs) = count_thread_allocs(|| direct.get_theme().unwrap());
    assert_eq!(allocs, 0, "DirectSystemEnvClient::get_theme must do zero heap allocs");
    assert_eq!(ThemeSnapshot::from(raw_theme), initial);

    type RecordedEvent = (u32, u32, u32, Vec<u8>);

    #[derive(Default)]
    struct RecordedSink {
        events: Mutex<Vec<RecordedEvent>>,
    }

    unsafe extern "C" fn record_emit(
        ctx: *mut c_void,
        _target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` points to `recorded` live for the entire test scope.
        let rec = unsafe { &*(ctx as *const RecordedSink) };
        let payload = if len == 0 || ptr.is_null() {
            Vec::new()
        } else {
            // SAFETY: Emitter guarantees `ptr[..len]` is valid for the duration of the call.
            unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
        };
        rec.events
            .lock()
            .unwrap()
            .push((service_id.0, event_id, flags, payload));
        NveModStatus::Ok.as_i32()
    }

    let recorded = Box::new(RecordedSink::default());
    let sink = NveDirectEventSink {
        sink_ctx: (&*recorded as *const RecordedSink).cast_mut().cast(),
        emit_fn: Some(record_emit),
    };

    let watcher = WebThemeWatcher::install(Arc::clone(&env), sink);
    let next = theme_from_media_flags(false, false, false, true, 1.5, 2.0);
    watcher.notify_theme_change(next);
    assert_eq!(env.current_theme(), next);
    assert_eq!(env.current_theme().font_scale_x1000, 2000);

    let dpr3 = theme_from_media_flags(false, false, false, true, 3.0, 1.0);
    watcher.notify_theme_change(dpr3);
    let de_locale = locale_from_browser_fields("de-DE", Some("Europe/Berlin"), true);
    watcher.notify_locale_change(de_locale.clone());
    assert_eq!(env.get_locale().unwrap(), de_locale);
    assert_eq!(env.get_theme().unwrap().scale_factor_x100, 300);

    let evs = recorded.events.lock().unwrap();
    assert_eq!(evs.len(), 3);
    assert_eq!(evs[0].0, NVE_MOD_SYSTEM_ENV_SERVICE_ID.0);
    assert_eq!(evs[0].1, EVENT_THEME_CHANGED);
    assert_ne!(evs[0].2 & NVE_DIRECT_EVENT_FLAG_RETAINED, 0);
    assert_eq!(ThemeSnapshot::from_repr_c_bytes(&evs[0].3).unwrap(), next);

    assert_eq!(evs[1].1, EVENT_THEME_CHANGED);
    assert_eq!(
        ThemeSnapshot::from_repr_c_bytes(&evs[1].3)
            .unwrap()
            .scale_factor_x100,
        300
    );

    assert_eq!(evs[2].0, NVE_MOD_SYSTEM_ENV_SERVICE_ID.0);
    assert_eq!(evs[2].1, EVENT_LOCALE_CHANGED);
    assert_ne!(evs[2].2 & NVE_DIRECT_EVENT_FLAG_RETAINED, 0);
    assert_eq!(decode_locale_changed_event(&evs[2].3).unwrap(), de_locale);
}

#[test]
fn forced_colors_bit_alone_enables_high_contrast_with_zero_allocs() {
    let (forced_only, allocs) =
        count_thread_allocs(|| theme_from_media_flag_bits(MEDIA_FLAG_FORCED_COLORS, 1.5, 1.0));
    assert_eq!(allocs, 0, "theme_from_media_flag_bits must allocate 0 bytes");
    assert_eq!(forced_only.contrast, ContrastLevel::High);
    assert_eq!(forced_only.color_scheme, Some(ColorScheme::Light));
    assert_eq!(forced_only.scale_factor_x100, 150);

    let dark_forced = theme_from_media_flag_bits(MEDIA_FLAG_DARK | MEDIA_FLAG_FORCED_COLORS, 2.0, 1.25);
    assert_eq!(dark_forced.contrast, ContrastLevel::High);
    assert_eq!(dark_forced.color_scheme, Some(ColorScheme::Dark));
    assert_eq!(dark_forced.scale_factor_x100, 200);
    assert_eq!(dark_forced.font_scale_x1000, 1250);

    let contrast_more = theme_from_media_flag_bits(MEDIA_FLAG_CONTRAST_MORE, 1.0, 1.0);
    assert_eq!(contrast_more.contrast, ContrastLevel::High);

    let standard = theme_from_media_flag_bits(0, 1.0, 1.0);
    assert_eq!(standard.contrast, ContrastLevel::Standard);
}
