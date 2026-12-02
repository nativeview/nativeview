use std::hint::black_box;

use nve_module_build::{probe_pkg_config, split_pkg_config_flags};

nve_test_support::install_counting_allocator!();

#[test]
fn split_pkg_config_flags_parses_tokens_and_empty_input_is_zero_alloc() {
    let (_empty, stats) = nve_test_support::measure_allocs(|| {
        let out = split_pkg_config_flags(black_box("   \t\n  "));
        assert!(out.is_empty());
        out
    });
    assert_eq!(stats.allocs, 0, "empty pkg-config output must not allocate: {stats:?}");

    let (_probe, probe_stats) = nve_test_support::measure_allocs(|| Box::new(1u64));
    assert!(probe_stats.allocs >= 1, "CountingAlloc positive control");

    let parsed = split_pkg_config_flags("-I/usr/include/glib-2.0  -pthread\n-lgio-2.0");
    assert_eq!(
        parsed,
        vec!["-I/usr/include/glib-2.0", "-pthread", "-lgio-2.0"]
    );
}

#[test]
fn probe_pkg_config_returns_none_for_nonexistent_package() {
    assert!(probe_pkg_config("__nve_definitely_nonexistent_pkg_987654321__").is_none());
}
