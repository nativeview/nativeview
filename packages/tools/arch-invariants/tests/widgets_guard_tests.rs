//! Integration guards and negative unit tests for `packages/modules/widgets/**`.

use nativeview_arch_invariants::{assert_no_violations, repo_index, widgets_guard};

/// Enforces `widgets-no-static-init-registry`: zero `inventory`, `linkme`, `ctor`, or
/// `#[used]` / `#[link_section]` link-section registration in `packages/modules/widgets/**`.
#[test]
fn widgets_no_static_init_registry() {
    let idx = repo_index();
    let violations = widgets_guard::check_widgets_no_static_init_registry(idx);
    assert_no_violations("widgets-no-static-init-registry", &violations);
}

/// Enforces `widgets-appex-lean-dag`:
/// 1. `nativeview-widgets` and `nativeview-widgets-dioxus` (default features) pull zero `skia-safe`, `taffy`,
///    `subsecond`, `memmap2`, `libloading`, `tokio`, `hyper`, or `serde_json` (and zero `web-sys` /
///    `wasm-bindgen` / `js-sys` on native targets).
/// 2. All non-widget capability modules (`svg`, `gauge`, `progress`, `date-text`, `toggle`, ...)
///    have zero dependency on `packages/modules/widgets/**`.
#[test]
fn widgets_appex_lean_dag() {
    let idx = repo_index();
    let violations = widgets_guard::check_widgets_appex_lean_dag(&idx.graph);
    assert_no_violations("widgets-appex-lean-dag", &violations);
}

#[test]
fn catches_all_manifest_dependency_forms_and_ignores_comments() {
    let manifest = r#"
[package]
name = "widgets-bad"
version = "0.1.0"

[dependencies]
# linkme = "0.3"
inventory.workspace = true
aliased_dq = { package = "linkme", version = "0.3" }
aliased_sq = { package = 'ctor', version = '0.2' }

[dependencies.ctor]
version = "0.2"

[target.'cfg(unix)'.dev-dependencies]
inv_alias = { package = "inventory", version = "0.3" }
"#;
    let v = widgets_guard::check_manifest_for_test("packages/modules/widgets/Cargo.toml", manifest);
    assert_eq!(v.len(), 5, "expected 5 manifest violations, got: {v:?}");
}

#[test]
fn catches_rust2024_unsafe_cfg_attr_renames_paths_and_extern_crate() {
    let src = r#"
/// Mentions inventory, linkme, ctor, and #[used] only in docs.
#[used]
#[link_section = ".init_array"]
static REG_A: usize = 0;

#[unsafe(link_section = ".init_array")]
static REG_B: usize = 0;

#[cfg_attr(unix, used)]
static REG_C: usize = 0;

#[cfg_attr(unix, unsafe(link_section = ".init_array"))]
static REG_D: usize = 0;

#[cfg_attr(unix, cfg_attr(target_os = "macos", ctor::ctor))]
fn init_fn() {}

use inventory as inv;
use linkme::distributed_slice;
extern crate ctor as c;

fn call_paths() {
    inventory::submit!(1);
    let _ = ::inventory::iter::<u32>();
    // Local variable named `ctor` must NOT false-positive.
    let ctor = 42u32;
    let _ = ctor;
}
"#;
    let v = widgets_guard::check_rust_source_for_test("packages/modules/widgets/src/bad.rs", src);
    assert_eq!(v.len(), 11, "expected 11 source violations, got: {v:?}");
}

#[test]
fn widgets_appex_lean_dag_banned_lists_cover_all_heavy_and_web_crates() {
    for banned in [
        "skia-safe",
        "taffy",
        "subsecond",
        "memmap2",
        "libloading",
        "tokio",
        "hyper",
        "serde_json",
    ] {
        assert!(
            widgets_guard::APPEX_BANNED_NORMAL_DEPS.contains(&banned),
            "missing `{banned}` in APPEX_BANNED_NORMAL_DEPS"
        );
    }
    for web_only in ["web-sys", "wasm-bindgen", "js-sys"] {
        assert!(
            widgets_guard::APPEX_BANNED_NATIVE_ONLY_DEPS.contains(&web_only),
            "missing `{web_only}` in APPEX_BANNED_NATIVE_ONLY_DEPS"
        );
    }
    for dioxus_or_ui in [
        "dioxus-core",
        "dioxus-signals",
        "dioxus-core-macro",
        "nativeview-dioxus",
        "nativeview-ui",
    ] {
        assert!(
            widgets_guard::APPEX_BANNED_DIOXUS_AND_UI_DEPS.contains(&dioxus_or_ui),
            "missing `{dioxus_or_ui}` in APPEX_BANNED_DIOXUS_AND_UI_DEPS"
        );
        for root in ["nativeview-widgets", "nativeview-widgets-view"] {
            assert!(
                widgets_guard::check_banned_appex_normal_dep(root, dioxus_or_ui).is_some(),
                "`{root}` must forbid `{dioxus_or_ui}`"
            );
        }
        assert!(
            widgets_guard::check_banned_appex_normal_dep("nativeview-widgets-dioxus", dioxus_or_ui)
                .is_none(),
            "`nativeview-widgets-dioxus` is allowed to depend on `{dioxus_or_ui}`"
        );
    }
}
