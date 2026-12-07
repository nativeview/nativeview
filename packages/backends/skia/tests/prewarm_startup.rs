//! Cold-start integration test for [`CosmicTextEngine::prewarm_shared`].
//!
//! Runs in its own integration test binary so `SHARED_ENGINE` and `SYSTEM_FONTDB` start genuinely
//! uninitialized, proving background warmup + concurrent `shared()` / `new()` / `new_with_locale()`
//! join cleanly with zero deadlocks, zero data races, and strictly one OS `fontdb` scan.

use std::sync::{Arc, Barrier};
use std::thread;

use nativeview_backend_skia::CosmicTextEngine;

#[test]
fn cold_start_prewarm_shared_is_idempotent_concurrent_safe_and_scans_once() {
    assert_eq!(
        CosmicTextEngine::system_font_scan_count(),
        0,
        "fresh process must start with zero OS fontdb scans before prewarm"
    );

    // Kick off non-blocking background warmup before any UI-thread text call.
    CosmicTextEngine::prewarm_shared();
    CosmicTextEngine::prewarm_shared();

    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::with_capacity(8);
    for idx in 0..8usize {
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            b.wait();
            CosmicTextEngine::prewarm_shared();
            let shared = CosmicTextEngine::shared();
            let private = match idx % 4 {
                0 => CosmicTextEngine::new(),
                1 => CosmicTextEngine::new_with_locale("ja-JP"),
                2 => CosmicTextEngine::new_with_locale("zh-TW"),
                _ => CosmicTextEngine::new_with_locale("ko-KR"),
            };
            assert_eq!(shared.loaded_font_count(), private.loaded_font_count());
            assert!(shared.is_hub_registered());
            assert!(!private.is_hub_registered());
            shared.loaded_font_count()
        }));
    }

    let counts: Vec<usize> = handles
        .into_iter()
        .map(|h| h.join().expect("worker thread must not panic or deadlock"))
        .collect();
    assert!(counts.windows(2).all(|w| w[0] == w[1]));
    assert_eq!(
        CosmicTextEngine::system_font_scan_count(),
        1,
        "concurrent prewarm_shared + shared + new + new_with_locale must scan OS fontdb strictly once"
    );

    // Post-init prewarm_shared() calls remain idempotent no-ops.
    for _ in 0..16 {
        CosmicTextEngine::prewarm_shared();
    }
    assert_eq!(CosmicTextEngine::system_font_scan_count(), 1);
}
