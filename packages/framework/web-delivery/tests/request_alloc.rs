//! Per-request lookups a server runs for every page/asset response must not allocate.

mod common;

use nativeview_web_delivery::manifest::contains_header_control_chars;

nativeview_test_support::install_counting_allocator!();

#[test]
fn per_request_lookups_do_not_allocate() {
    let manifest = common::bundle();
    let wanted = "3".repeat(64).to_ascii_uppercase();
    let ((dict, missing, budget, over, header_ok, header_bad), allocs) =
        nativeview_test_support::count_allocs(|| {
            (
                manifest.find_dictionary(&wanted).map(|d| d.dcb_bytes),
                manifest.find_dictionary("not-a-digest").is_none(),
                manifest.check_brotli_budget(600_000),
                manifest.check_brotli_budget(100).is_err(),
                contains_header_control_chars("</assets/app.js>; rel=modulepreload"),
                contains_header_control_chars("a\r\nSet-Cookie: x"),
            )
        });
    assert_eq!(allocs, 0);
    assert_eq!(dict, Some(40_000));
    assert!(missing);
    assert_eq!(budget, Ok(12_000 + 2_800 + 4_100 + 520_000));
    assert!(over);
    assert!(!header_ok);
    assert!(header_bad);
}
