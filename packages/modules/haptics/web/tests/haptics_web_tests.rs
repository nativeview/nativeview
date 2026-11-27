//! Zero-allocation `CountingAlloc` and pattern tests for `nve-haptics-web`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_haptics::{HapticsBackend, ImpactStyle, NotificationHaptic};
use nve_haptics_web::{impact_pattern_ms, notification_pattern_ms, WebHaptics, SELECTION_PATTERN_MS};
use nve_host_services::ServiceError;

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
fn web_haptics_pattern_lookup_is_zero_alloc_and_unsupported_on_native() {
    let before = ALLOC_COUNT.load(Ordering::SeqCst);
    assert_eq!(impact_pattern_ms(ImpactStyle::Light), &[10]);
    assert_eq!(impact_pattern_ms(ImpactStyle::Heavy), &[35]);
    assert_eq!(
        notification_pattern_ms(NotificationHaptic::Success),
        &[12, 40, 18]
    );
    assert_eq!(SELECTION_PATTERN_MS, &[6]);
    let after = ALLOC_COUNT.load(Ordering::SeqCst);
    assert_eq!(after - before, 0, "pattern lookup must do zero heap allocs");

    let h = WebHaptics::new();
    assert_eq!(h.impact(ImpactStyle::Medium), Err(ServiceError::Unsupported));
    assert_eq!(
        h.notification(NotificationHaptic::Error),
        Err(ServiceError::Unsupported)
    );
    assert_eq!(h.selection(), Err(ServiceError::Unsupported));
}
