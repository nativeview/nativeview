//! Zero-allocation `CountingAlloc` and `WebThemeWatcher` batch tests for `nve-system-env-web`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nve_abi::{
    ColorScheme, ContrastLevel, NveHostEventBatchRef, NveHostEventKind, SERVICE_SYSTEM_ENV,
};
use nve_host_services::{CompletionSink, HandlerReply, HostServiceHandler};
use nve_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, METHOD_GET_THEME};
use nve_system_env_web::{
    locale_from_browser_fields, theme_from_media_flags, WebSystemEnv, WebThemeWatcher,
};

struct CountingAlloc;

static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Delegates directly to `System` while incrementing an atomic allocation counter.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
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

#[test]
fn web_system_env_get_theme_is_zero_alloc_and_watcher_emits_batch_push() {
    let initial = theme_from_media_flags(true, true, true, false, 2.0);
    assert_eq!(initial.color_scheme, Some(ColorScheme::Dark));
    assert_eq!(initial.contrast, ContrastLevel::High);
    assert!(initial.reduced_motion);
    assert_eq!(initial.scale_factor_x100, 200);

    let locale = locale_from_browser_fields("ar-EG", Some("Africa/Cairo"), true);
    assert_eq!(locale.tag, "ar-EG");
    assert_eq!(locale.timezone, "Africa/Cairo");

    let env = Arc::new(WebSystemEnv::with_initial(initial, locale));
    let sink = CompletionSink::new();

    let before = ALLOC_COUNT.load(Ordering::SeqCst);
    let reply = env.handle(METHOD_GET_THEME, 1, &[], &sink).unwrap();
    let after = ALLOC_COUNT.load(Ordering::SeqCst);
    assert_eq!(after - before, 0, "METHOD_GET_THEME must do zero heap allocs");

    let HandlerReply::Ready(buf) = reply else {
        panic!("expected Ready");
    };
    assert!(buf.is_inline());
    assert_eq!(ThemeSnapshot::from_repr_c_bytes(&buf).unwrap(), initial);

    let watcher = WebThemeWatcher::install(Arc::clone(&env), sink.clone());
    let next = theme_from_media_flags(false, false, false, true, 1.5);
    watcher.notify_theme_change(next);
    assert_eq!(env.current_theme(), next);

    let batch_bytes = sink.drain_batch().expect("theme push batch");
    let parsed = NveHostEventBatchRef::parse(&batch_bytes).unwrap();
    assert_eq!(parsed.count(), 1);
    let rec = parsed.iter().next().unwrap();
    assert_eq!(rec.kind, NveHostEventKind::Push);
    assert_eq!(rec.service_id, SERVICE_SYSTEM_ENV);
    assert_eq!(rec.method_or_event_or_channel, EVENT_THEME_CHANGED);
    assert_eq!(ThemeSnapshot::from_repr_c_bytes(rec.payload).unwrap(), next);
}
