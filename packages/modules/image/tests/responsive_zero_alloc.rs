//! `CountingAlloc` zero-allocation guards for `nativeview-image` responsive validation & selection:
//! - Positive control (validating `CountingAlloc` observes real heap allocations)
//! - `validate_placeholder_uri` & `is_safe_image_uri` allocate 0 bytes on BOTH valid AND malformed
//!   / non-base64 `data:` URIs
//! - `PreparedSrcset::select` allocates 0 bytes across repeated viewport/DPR updates

#[cfg(not(target_arch = "wasm32"))]
use nativeview_test_support::assert_counts_only_this_thread;
use nativeview_test_support::count_allocs;
use nativeview_image::{is_safe_image_uri, validate_placeholder_uri, PreparedSrcset};

nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_allocator_positive_control() {
    #[cfg(not(target_arch = "wasm32"))]
    assert_counts_only_this_thread();
    let (len, allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![7u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(allocs > 0, "positive control must observe heap allocation");
}

#[test]
fn placeholder_uri_validation_allocates_zero_bytes_for_valid_and_malformed_data_uris() {
    let inputs = [
        ("data:image/webp;base64,UklGRg==", true),
        ("data:image/png;base64,iVBORw0KGgo=", true),
        ("asset://lqip/hero.webp", true),
        ("https://cdn.nv.dev/tiny.jpg", true),
        ("data:image/png,not-base64-missing-flag", false),
        ("data:image/png;base64", false),
        ("data:image/png;base64,!!!invalid!!!", false),
        ("data:image/svg+xml;base64,PHN2Zz4=", false),
        ("javascript:alert(1)", false),
        ("//evil.example/a.png", false),
    ];

    let ((), allocs) = count_allocs(|| {
        for _ in 0..32 {
            for &(uri, expected_ok) in &inputs {
                assert_eq!(validate_placeholder_uri(uri).is_some(), expected_ok, "uri={uri}");
                assert_eq!(is_safe_image_uri(uri), expected_ok, "uri={uri}");
            }
        }
    });

    assert_eq!(
        allocs, 0,
        "placeholder URI validation must allocate 0 bytes on valid and malformed URIs, got {allocs}"
    );
}

#[test]
fn prepared_srcset_select_allocates_zero_bytes_across_viewport_and_dpr_updates() {
    let prepared = PreparedSrcset::parse(
        "/hero-fallback.webp",
        "/hero-400.avif 400w, /hero-800.avif 800w, /hero-1600.avif 1600w",
        Some("(max-width: 600px) 100vw, (max-width: 1200px) 50vw, 400px"),
    );

    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert_eq!(prepared.select(390.0, 1.0), Some("/hero-400.avif"));
            assert_eq!(prepared.select(1440.0, 2.0), Some("/hero-800.avif"));
            assert_eq!(prepared.select(1000.0, 2.0), Some("/hero-1600.avif"));
        }
    });

    assert_eq!(
        allocs, 0,
        "PreparedSrcset::select must allocate 0 bytes on layout/DPR changes, got {allocs}"
    );
}
