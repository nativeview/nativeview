//! Zero-allocation `CountingAlloc` and Direct-FFI pattern/dispatch tests for `nve-haptics-web`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;

use nve_abi::{NveModStatus, SurfaceToken};
use nve_haptics::generated::HapticsBackend as GeneratedHapticsBackend;
use nve_haptics::{
    box_haptics_backend_host_ops, DirectHapticsClient, HapticsBackend, ImpactStyle,
    NotificationHaptic,
};
use nve_haptics_web::{
    impact_pattern_ms, notification_pattern_ms, WebHaptics, SELECTION_PATTERN_MS,
};
use nve_host_services::ServiceError;

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static THREAD_ALLOCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// SAFETY: Delegates directly to `System` while counting heap allocations on the tracked thread.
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

fn count_thread_allocs<F: FnOnce()>(f: F) -> usize {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|flag| flag.set(true));
    f();
    TRACK_THREAD.with(|flag| flag.set(false));
    THREAD_ALLOCS.with(|c| c.get())
}

#[test]
fn web_haptics_direct_ops_dispatch_is_zero_alloc_and_unsupported_on_native() {
    let h = Arc::new(WebHaptics::new());
    let owned_ops = box_haptics_backend_host_ops(Arc::clone(&h));
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    let allocs = count_thread_allocs(|| {
        assert_eq!(impact_pattern_ms(ImpactStyle::Light), &[10]);
        assert_eq!(impact_pattern_ms(ImpactStyle::Heavy), &[35]);
        assert_eq!(
            notification_pattern_ms(NotificationHaptic::Success),
            &[12, 40, 18]
        );
        assert_eq!(SELECTION_PATTERN_MS, &[6]);

        assert_eq!(h.impact(ImpactStyle::Medium), Err(ServiceError::Unsupported));
        assert_eq!(
            h.notification(NotificationHaptic::Error),
            Err(ServiceError::Unsupported)
        );
        assert_eq!(h.selection(), Err(ServiceError::Unsupported));

        assert_eq!(
            direct.impact(ImpactStyle::Medium),
            Err(NveModStatus::Unsupported)
        );
        assert_eq!(
            direct.notification(NotificationHaptic::Success),
            Err(NveModStatus::Unsupported)
        );
        assert_eq!(direct.selection(), Err(NveModStatus::Unsupported));
    });
    assert_eq!(
        allocs, 0,
        "WebHaptics backend and Direct-FFI dispatch must perform zero heap allocations"
    );
}
