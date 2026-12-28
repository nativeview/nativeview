//! Zero-allocation steady-state guards for `nativeview-share`:
//! - `validate_share_payload` and `validate_share_url` perform 0 heap allocations on both valid
//!   and error paths.
//! - `can_share` across `ServiceSlots` and `DirectShareClient` performs 0 heap allocations.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::SurfaceToken;
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_share::{
    box_share_host_ops, validate_share_payload, validate_share_url, DirectShareClient, MemoryShare,
    SharePayload, ShareService,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn validation_and_can_share_hot_paths_are_zero_alloc() {
    let valid = SharePayload::text("Release notes for v1.0")
        .with_title("Share")
        .with_subject("Release 1.0")
        .with_url("https://nativeview.org/releases/1.0")
        .with_file_path("/tmp/notes.txt");
    let attachment = SharePayload::bytes(vec![0, 0xff], "a.bin", "application/octet-stream");
    let bad_url = SharePayload::url("javascript:alert(1)");
    let empty = SharePayload::empty();

    let ((), val_allocs) = count_allocs(|| {
        for _ in 0..1_000 {
            assert!(black_box(validate_share_payload(black_box(&attachment))).is_ok());
            assert!(black_box(validate_share_payload(black_box(&valid))).is_ok());
            assert!(black_box(validate_share_payload(black_box(&bad_url))).is_err());
            assert!(black_box(validate_share_payload(black_box(&empty))).is_err());
            assert!(black_box(validate_share_url(black_box("mailto:hi@nativeview.org"))).is_ok());
        }
    });
    assert_eq!(
        val_allocs, 0,
        "share payload & URL validation must perform 0 heap allocations"
    );

    let mem = Arc::new(MemoryShare::new());
    let slots = ServiceSlotsBuilder::new()
        .set::<ShareService>(Arc::new(ShareService::new(Arc::clone(&mem))))
        .build();
    let svc = slots.get::<ShareService>().expect("SLOT_SHARE");
    let owned = box_share_host_ops(Arc::clone(&mem));
    let direct =
        DirectShareClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid host ops");

    // Warm up once outside counting window.
    assert!(svc.can_share().unwrap());
    assert!(direct.can_share().unwrap());

    let ((), dispatch_allocs) = count_allocs(|| {
        for _ in 0..1_000 {
            assert!(black_box(svc.can_share().unwrap()));
            assert!(black_box(direct.can_share().unwrap()));
        }
    });
    assert_eq!(
        dispatch_allocs, 0,
        "steady-state ServiceSlots/Direct can_share dispatch must perform 0 heap allocations"
    );
}
