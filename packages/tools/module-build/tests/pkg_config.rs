use std::hint::black_box;
use std::sync::Mutex;

use nativeview_module_build::{
    apple_clang_rt_flavor, native_feature_enabled, probe_pkg_config, split_pkg_config_flags,
};

nativeview_test_support::install_counting_allocator!();

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn split_pkg_config_flags_parses_tokens_and_empty_input_is_zero_alloc() {
    let (_empty, stats) = nativeview_test_support::measure_allocs(|| {
        let out = split_pkg_config_flags(black_box("   \t\n  "));
        assert!(out.is_empty());
        out
    });
    assert_eq!(
        stats.allocs, 0,
        "empty pkg-config output must not allocate: {stats:?}"
    );

    let (_probe, probe_stats) = nativeview_test_support::measure_allocs(|| Box::new(1u64));
    assert!(probe_stats.allocs >= 1, "CountingAlloc positive control");

    let parsed = split_pkg_config_flags("-I/usr/include/glib-2.0  -pthread\n-lgio-2.0");
    assert_eq!(
        parsed,
        vec!["-I/usr/include/glib-2.0", "-pthread", "-lgio-2.0"]
    );
}

#[test]
fn apple_clang_rt_flavor_maps_every_apple_target_and_skips_others() {
    assert_eq!(apple_clang_rt_flavor("macos", ""), Some("osx"));
    assert_eq!(apple_clang_rt_flavor("ios", ""), Some("ios"));
    assert_eq!(apple_clang_rt_flavor("ios", "sim"), Some("iossim"));
    assert_eq!(apple_clang_rt_flavor("ios", "macabi"), Some("osx"));
    for os in ["linux", "windows", "android", ""] {
        assert_eq!(apple_clang_rt_flavor(os, ""), None, "{os}");
    }
}

#[test]
fn native_feature_enabled_reflects_cargo_feature_env() {
    struct FeatureGuard(Option<std::ffi::OsString>);
    impl Drop for FeatureGuard {
        fn drop(&mut self) {
            // SAFETY: Serialized by `ENV_LOCK` across every test touching process env.
            unsafe {
                match &self.0 {
                    Some(prev) => std::env::set_var("CARGO_FEATURE_NATIVE", prev),
                    None => std::env::remove_var("CARGO_FEATURE_NATIVE"),
                }
            }
        }
    }

    let _guard = ENV_LOCK.lock().expect("env lock");
    let _restore = FeatureGuard(std::env::var_os("CARGO_FEATURE_NATIVE"));
    // SAFETY: Serialized by `ENV_LOCK`.
    unsafe { std::env::remove_var("CARGO_FEATURE_NATIVE") };
    assert!(!native_feature_enabled());
    // SAFETY: Serialized by `ENV_LOCK`.
    unsafe { std::env::set_var("CARGO_FEATURE_NATIVE", "1") };
    assert!(native_feature_enabled());
}

#[test]
fn probe_pkg_config_returns_none_for_nonexistent_package() {
    let _guard = ENV_LOCK.lock().expect("env lock");
    assert!(probe_pkg_config("__nv_definitely_nonexistent_pkg_987654321__").is_none());
}

#[cfg(unix)]
#[test]
fn probe_pkg_config_returns_cflags_and_libs_and_rejects_partial_failures() {
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    struct PathGuard(Option<OsString>);
    impl Drop for PathGuard {
        fn drop(&mut self) {
            // SAFETY: Serialized by `ENV_LOCK` across every test touching `PATH`.
            unsafe {
                match &self.0 {
                    Some(prev) => std::env::set_var("PATH", prev),
                    None => std::env::remove_var("PATH"),
                }
            }
        }
    }

    let _guard = ENV_LOCK.lock().expect("env lock");
    let bin_dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stub-pkg-config-{}", std::process::id()));
    let _ = fs::remove_dir_all(&bin_dir);
    fs::create_dir_all(&bin_dir).expect("create stub bin dir");

    let stub = bin_dir.join("pkg-config");
    fs::write(
        &stub,
        r#"#!/bin/sh
flag="$1"
pkg="$2"
case "$pkg:$flag" in
  nv-stub-ok:--cflags)
    printf '%s\n' '-I/opt/nv/include -DNV_STUB=1 -DFLAG_ONLY'
    exit 0
    ;;
  nv-stub-ok:--libs)
    printf '%s\n' '-L/opt/nv/lib -lnv_stub -lgio-2.0'
    exit 0
    ;;
  nv-stub-libs-fail:--cflags)
    printf '%s\n' '-I/opt/nv/include'
    exit 0
    ;;
  nv-stub-libs-fail:--libs)
    exit 1
    ;;
  nv-stub-cflags-fail:--cflags)
    exit 1
    ;;
  nv-stub-cflags-fail:--libs)
    printf '%s\n' '-lnv_stub'
    exit 0
    ;;
  *)
    exit 1
    ;;
esac
"#,
    )
    .expect("write stub pkg-config");
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod +x");

    let prev_path = std::env::var_os("PATH");
    let _restore = PathGuard(prev_path.clone());
    let mut new_path = OsString::from(bin_dir.as_os_str());
    if let Some(prev) = prev_path {
        new_path.push(":");
        new_path.push(prev);
    }
    // SAFETY: Serialized by `ENV_LOCK` across every test touching `PATH`.
    unsafe { std::env::set_var("PATH", &new_path) };

    let (cflags, libs) = probe_pkg_config("nv-stub-ok").expect("positive stub probe");
    assert_eq!(
        cflags,
        vec!["-I/opt/nv/include", "-DNV_STUB=1", "-DFLAG_ONLY"]
    );
    assert_eq!(libs, vec!["-L/opt/nv/lib", "-lnv_stub", "-lgio-2.0"]);

    assert!(
        probe_pkg_config("nv-stub-libs-fail").is_none(),
        "--cflags ok / --libs fail must return None"
    );
    assert!(
        probe_pkg_config("nv-stub-cflags-fail").is_none(),
        "--cflags fail / --libs ok must return None"
    );
    assert!(probe_pkg_config("nv-stub-missing").is_none());

    drop(_restore);
    let _ = fs::remove_dir_all(&bin_dir);
}
