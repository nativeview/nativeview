//! Zero-allocation `CountingAlloc` and Direct-FFI pattern/dispatch tests for `nativeview-haptics-web`.

use std::sync::Arc;

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_haptics::{
    box_haptics_host_ops, DirectHapticsClient, HapticsBackend, ImpactStyle, NotificationHaptic,
};
use nativeview_haptics_web::{
    impact_pattern_ms, notification_pattern_ms, WebHaptics, SELECTION_PATTERN_MS,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn web_haptics_direct_ops_dispatch_is_zero_alloc_and_unsupported_on_native() {
    let h = Arc::new(WebHaptics::new());
    let owned_ops = box_haptics_host_ops(Arc::clone(&h));
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    let ((), allocs) = count_allocs(|| {
        assert_eq!(impact_pattern_ms(ImpactStyle::Light), &[10]);
        assert_eq!(impact_pattern_ms(ImpactStyle::Heavy), &[35]);
        assert_eq!(
            notification_pattern_ms(NotificationHaptic::Success),
            &[12, 40, 18]
        );
        assert_eq!(SELECTION_PATTERN_MS, &[6]);

        assert_eq!(h.impact(ImpactStyle::Medium), Err(NvModStatus::Unsupported));
        assert_eq!(
            h.notification(NotificationHaptic::Error),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(h.selection(), Err(NvModStatus::Unsupported));

        assert_eq!(
            direct.impact(ImpactStyle::Medium),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            direct.notification(NotificationHaptic::Success),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(direct.selection(), Err(NvModStatus::Unsupported));
    });
    assert_eq!(
        allocs, 0,
        "WebHaptics backend and Direct-FFI dispatch must perform zero heap allocations"
    );
}
