//! Mechanical architectural invariant guards for multi-surface `app-scene`, single-source
//! `WindowManager`, and `desktop-menu` v2 (ADR-015):
//! - `[INV:multi-surface-shared-dylib]`
//! - `[INV:window-manager-single-source]`
//! - `[INV:tray-popover-coord-contract]`
//! - `[INV:accessory-zero-window-lifecycle]`
//! - `[INV:flyout-hibernation-drop-order]`
//! - `[INV:popover-dismiss-deterministic]`
//! - `[INV:cross-surface-reactive-wake]`

use nativeview_arch_invariants::{assert_no_violations, repo_index, RepoIndex, Violation};

struct GuardCheck<'a> {
    idx: &'a RepoIndex,
    inv: &'a str,
    violations: Vec<Violation>,
}

impl<'a> GuardCheck<'a> {
    fn new(idx: &'a RepoIndex, inv: &'a str) -> Self {
        Self {
            idx,
            inv,
            violations: Vec::new(),
        }
    }

    fn require_tokens(&mut self, rel: &str, tokens: &[&str], context: &str) {
        let Some(text) = self.idx.read_text(rel) else {
            self.violations.push(Violation::new(
                rel,
                0,
                "",
                format!("[INV:{}] missing required file: {context}", self.inv),
            ));
            return;
        };
        for &tok in tokens {
            if !text.contains(tok) {
                self.violations.push(Violation::new(
                    rel,
                    0,
                    tok,
                    format!("[INV:{}] {context} (missing `{tok}`)", self.inv),
                ));
            }
        }
    }

    fn forbid_tokens(&mut self, rel: &str, tokens: &[&str], context: &str) {
        let Some(text) = self.idx.read_text(rel) else {
            return;
        };
        for &tok in tokens {
            if let Some((line_idx, line)) =
                text.lines().enumerate().find(|(_, l)| l.contains(tok))
            {
                self.violations.push(Violation::new(
                    rel,
                    line_idx + 1,
                    line,
                    format!("[INV:{}] {context} (forbidden `{tok}`)", self.inv),
                ));
            }
        }
    }

}

/// Enforces [INV:multi-surface-shared-dylib]: one `NvAppModule` (`Arc<StagedDylib>`) per reload
/// generation shared across surfaces via `rt_module_load`/`rt_attach_module`/`rt_module_reload`,
/// unified `nv::host::AppModule` in `host-cxx`, and `HotAppSlot::from_module` in `skia-shell`,
/// with zero redundant `StagedDylib` loader in `packages/modules/app-scene`.
#[test]
fn multi_surface_shares_one_staged_dylib_module() {
    let idx = repo_index();
    let mut check = GuardCheck::new(idx, "multi-surface-shared-dylib");

    check.require_tokens(
        "packages/core/engine/src/app/module.rs",
        &[
            "pub struct NvAppModule",
            "Arc<StagedDylib>",
            "pub fn from_staged_dylib(",
        ],
        "nativeview-engine must define ref-counted NvAppModule wrapping Arc<StagedDylib>",
    );
    check.require_tokens(
        "packages/core/runtime/src/c_api/module.rs",
        &[
            "fn rt_module_load(",
            "fn rt_attach_module(",
            "fn rt_module_reload(",
        ],
        "nativeview-runtime C ABI must expose module-level load, attach, and atomic reload",
    );
    check.require_tokens(
        "packages/core/runtime/src/c_api/mod.rs",
        &[
            "module_load: module::rt_module_load",
            "attach_module: module::rt_attach_module",
            "module_reload: module::rt_module_reload",
        ],
        "nativeview-runtime vtable must wire module_load, attach_module, and module_reload",
    );
    check.require_tokens(
        "packages/core/host-cxx/include/nv/host/detail/app_module.hpp",
        &["class AppModule"],
        "host-cxx must provide one unified AppModule RAII wrapper",
    );
    check.require_tokens(
        "packages/core/runtime/src/retained/hot_app.rs",
        &["pub fn from_module(", "HotAppInstance::from_module("],
        "nv-runtime ManagedHotApp must instantiate surfaces from shared NvAppModule",
    );
    check.require_tokens(
        "packages/backends/skia-desktop/src/app/hot_slot.rs",
        &["pub fn from_module(", "ManagedHotApp::from_module("],
        "skia-desktop HotAppSlot must delegate shared NvAppModule surface instantiation to ManagedHotApp",
    );
    check.require_tokens(
        "packages/backends/skia-desktop/src/host/window.rs",
        &["HotAppSlot::from_module("],
        "skia-desktop DesktopWindowHost must mount surfaces via HotAppSlot::from_module",
    );

    let app_scene_rs = idx.rs_files_under("packages/modules/app-scene/src");
    assert!(
        !app_scene_rs.is_empty(),
        "packages/modules/app-scene/src must contain Rust sources"
    );
    for rel in app_scene_rs {
        check.forbid_tokens(
            &rel,
            &["StagedDylib"],
            "app-scene must never own a per-window StagedDylib loader",
        );
    }

    assert_no_violations(
        "Multi-surface apps share one NvAppModule (Arc<StagedDylib>) per reload generation ([INV:multi-surface-shared-dylib])",
        &check.violations,
    );
}

/// Enforces [INV:window-manager-single-source]: zero `Nv*WindowManager` duplicate rows in
/// `dup_functions/baseline.rs`, one `SurfaceId`-keyed `WindowManager` in
/// `packages/core/interop/src/window/`, `nv_wm_*` C ABI exported by `packages/core/runtime`,
/// and native shells delegating via `WindowManagerHost` / `ManagedWindowManagerBase` (with zero
/// standalone `WindowServiceBackend` in `skia-shell`).
#[test]
fn window_manager_is_single_sourced_across_core_and_hosts() {
    let idx = repo_index();
    let mut check = GuardCheck::new(idx, "window-manager-single-source");

    check.forbid_tokens(
        "packages/tools/arch-invariants/src/dup_functions/baseline.rs",
        &[
            "NvMacWindowManager",
            "NvWinWindowManager",
            "NvGtkWindowManager",
            "NvQtWindowManager",
        ],
        "all duplicated host WindowManager baseline entries must stay deleted",
    );
    check.require_tokens(
        "packages/core/interop/src/window/manager.rs",
        &["pub struct WindowManager", "SurfaceId"],
        "nativeview-interop must own the single SurfaceId-keyed WindowManager",
    );
    for rel in idx.rs_files_under("packages/core/interop/src/window") {
        check.forbid_tokens(
            &rel,
            &["WindowHandleId"],
            "legacy WindowHandleId indirection must remain unified onto SurfaceId",
        );
    }
    check.require_tokens(
        "packages/core/runtime/src/c_api/wm/mod.rs",
        &[
            "pub extern \"C\" fn nv_wm_create(",
            "pub unsafe extern \"C\" fn nv_wm_destroy(",
            "pub unsafe extern \"C\" fn nv_wm_open_window(",
            "pub unsafe extern \"C\" fn nv_wm_close_window(",
            "pub unsafe extern \"C\" fn nv_wm_request_close(",
            "pub unsafe extern \"C\" fn nv_wm_respond_close_request(",
            "pub unsafe extern \"C\" fn nv_wm_focus_window(",
            "pub unsafe extern \"C\" fn nv_wm_active_modal_blocker(",
            "pub unsafe extern \"C\" fn nv_wm_should_exit_on_last_window_closed(",
        ],
        "nativeview-runtime must export the single-source nv_wm_* C ABI",
    );
    check.require_tokens(
        "packages/core/host-cxx/include/nv/host/window_manager.hpp",
        &["class WindowManagerHost", "nv_wm_create()"],
        "host-cxx WindowManagerHost must wrap nv_wm_* directly",
    );
    check.require_tokens(
        "packages/backends/apple/appkit/WindowManager.mm",
        &[
            "nv::host::WindowManagerHost",
            "should_exit_on_last_window_closed()",
        ],
        "apple backend window manager must delegate window-graph policy to WindowManagerHost",
    );
    for rel in [
        "packages/backends/windows/include/nv/windows/window_manager.hpp",
        "packages/backends/gtk/include/nv/gtk/window_manager.hpp",
    ] {
        check.require_tokens(
            rel,
            &["ManagedWindowManagerBase"],
            "desktop backend window manager must inherit ManagedWindowManagerBase over WindowManagerHost",
        );
    }
    check.require_tokens(
        "packages/backends/qt/include/nv/qt/window_manager.hpp",
        &["QtWindowManagerMixin"],
        "qt backend window manager must inherit QtWindowManagerMixin over WindowManagerHost",
    );
    for root in ["hosts/skia-shell/src", "packages/backends/skia-desktop/src"] {
        for rel in idx.rs_files_under(root) {
            check.forbid_tokens(
                &rel,
                &["struct WindowServiceBackend"],
                "skia-shell/skia-desktop must not re-introduce a standalone WindowServiceBackend duplicate",
            );
        }
    }

    assert_no_violations(
        "WindowManager policy is single-sourced in nativeview-interop and exposed via nv_wm_* ([INV:window-manager-single-source])",
        &check.violations,
    );
}

/// Enforces [INV:tray-popover-coord-contract]: `desktop-menu` v2 defines `TrayAnchorRect`,
/// `menu_on_left_click`, `get_tray_anchor_rect`, `tray_availability_changed`, and multi-DPI
/// `icon_frames`, backed by screen-coordinate handling in the canonical Apple, Win32, and Linux
/// SNI cores.
#[test]
fn desktop_menu_enforces_tray_popover_coordinate_and_click_contract() {
    let idx = repo_index();
    let mut check = GuardCheck::new(idx, "tray-popover-coord-contract");

    check.require_tokens(
        "packages/modules/desktop-menu/src/spec.rs",
        &[
            "pub struct TrayAnchorRect",
            "pub menu_on_left_click: bool",
            "fn get_tray_anchor_rect(",
            "fn tray_availability_changed(",
            "pub icon_frames: Vec<TrayIconFrame>",
        ],
        "desktop-menu/src/spec.rs must declare the v2 tray anchor, split-click, availability, and multi-DPI spec",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/apple/Sources/NativeViewDesktopMenuAppleCore/core.m",
        &["on_tray_availability_changed"],
        "Apple desktop-menu core must emit tray availability callbacks",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/apple/Sources/NativeViewDesktopMenuAppleCore/tray.m",
        &[
            "convertRectToScreen:",
            "nv_dm_apple_get_tray_anchor_rect(",
            "menu_on_left_click",
        ],
        "Apple desktop-menu tray core must convert status-item bounds to screen coordinates and preserve split clicks",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/windows/core.c",
        &["dm_emit_tray_availability("],
        "Win32 desktop-menu core must emit tray availability callbacks",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/windows/tray_anchor.c",
        &["Shell_NotifyIconGetRect("],
        "Win32 desktop-menu tray anchor helper must query Shell_NotifyIconGetRect",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/windows/tray.c",
        &[
            "nv_dm_win_get_tray_anchor_rect(",
            "menu_on_left_click",
        ],
        "Win32 desktop-menu tray core must resolve screen-space TrayAnchorRect and split clicks",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/linux/sni_core.c",
        &[
            "nv_dm_linux_sni_get_tray_anchor_rect(",
            "NV_DM_BAR_EDGE_UNKNOWN",
        ],
        "Linux SNI desktop-menu core must expose honest screen-anchor metadata",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/linux/sni_tray.c",
        &["menu_on_left_click"],
        "Linux SNI tray core must preserve split left/right click semantics",
    );
    check.require_tokens(
        "packages/modules/desktop-menu/linux/sni_dbusmenu.c",
        &["com.canonical.dbusmenu"],
        "Linux SNI dbusmenu core must export com.canonical.dbusmenu",
    );

    assert_no_violations(
        "desktop-menu v2 enforces screen-coordinate TrayAnchorRect and split left/right click semantics ([INV:tray-popover-coord-contract])",
        &check.violations,
    );
}

/// Enforces [INV:accessory-zero-window-lifecycle]: `AppPresence::{Standard,Accessory,Adaptive}`,
/// `SurfacePresentation::Headless`, `NV_RUNTIME_FLAG_HEADLESS`, headless controller pumping in
/// `skia-shell`, and resident zero-window lifecycle hooks in `macos-shell`, `windows-shell`,
/// `gtk-shell`, and `qt-shell`.
#[test]
fn accessory_and_adaptive_presence_preserve_headless_zero_window_lifecycle() {
    let idx = repo_index();
    let mut check = GuardCheck::new(idx, "accessory-zero-window-lifecycle");

    check.require_tokens(
        "packages/core/interop/src/window/mod.rs",
        &[
            "pub enum AppPresence",
            "Standard",
            "Accessory",
            "Adaptive",
            "pub enum SurfacePresentation",
            "Headless,",
        ],
        "nativeview-interop must define AppPresence::{Standard,Accessory,Adaptive} and SurfacePresentation::Headless",
    );
    check.require_tokens(
        "packages/modules/app-scene/src/spec.rs",
        &["pub enum AppPresence", "Standard = 1", "Accessory = 2", "Adaptive = 3"],
        "app-scene/src/spec.rs must expose AppPresence::{Standard,Accessory,Adaptive}",
    );
    check.require_tokens(
        "packages/core/abi/src/runtime/mod.rs",
        &["pub const NV_RUNTIME_FLAG_HEADLESS: u32"],
        "nativeview-abi must define NV_RUNTIME_FLAG_HEADLESS for zero-GPU controller surfaces",
    );
    check.require_tokens(
        "packages/backends/skia-desktop/src/host/pump.rs",
        &[
            "self.headless_surfaces",
            "self.windows.is_empty() && self.headless_surfaces.is_empty()",
        ],
        "skia-desktop host_pump must pump headless_surfaces and keep the event loop alive while resident",
    );
    check.require_tokens(
        "hosts/macos-shell/main.mm",
        &[
            "NV_RUNTIME_FLAG_HEADLESS",
            "NSApplicationActivationPolicyAccessory",
            "should_exit_on_last_window_closed()",
        ],
        "macos-shell must wire headless controller startup and Accessory/Adaptive residency",
    );
    check.require_tokens(
        "packages/backends/windows/WindowManager.cpp",
        &[
            "open_headless_controller(",
            "wm_.should_exit_on_last_window_closed()",
        ],
        "windows-shell must support headless controllers and resident loop lifetime",
    );
    check.require_tokens(
        "packages/modules/app-scene/windows/shell_core.c",
        &["HWND_MESSAGE"],
        "Win32 app-scene core must maintain an HWND_MESSAGE residency/marshaling window",
    );
    check.require_tokens(
        "packages/modules/app-scene/gtk/Core.cpp",
        &["g_application_hold("],
        "GTK app-scene leaf must hold GApplication while resident",
    );
    check.require_tokens(
        "packages/backends/gtk/WindowManager.cpp",
        &[
            "open_headless_controller(",
            "wm_.should_exit_on_last_window_closed()",
        ],
        "gtk-shell must support headless controllers and resident loop lifetime",
    );
    check.require_tokens(
        "packages/modules/app-scene/qt/Core.cpp",
        &["QApplication::setQuitOnLastWindowClosed("],
        "Qt app-scene leaf must toggle QApplication::setQuitOnLastWindowClosed for residency",
    );
    check.require_tokens(
        "packages/backends/qt/WindowManager.cpp",
        &["openHeadlessController("],
        "qt-shell must support headless controller surfaces",
    );

    assert_no_violations(
        "Accessory/Adaptive presence preserves zero-window headless lifecycle across all desktop hosts ([INV:accessory-zero-window-lifecycle])",
        &check.violations,
    );
}

/// Enforces [INV:flyout-hibernation-drop-order]: `SurfaceWindow::hibernate` and
/// `wake_from_hibernation` share `vacate_hardware_presenter` (`WindowPresenter::Vacant`, preserving
/// `[INV:gpu-context-loss-drop-order]`) and `sw.hibernated` is strictly isolated from suspend,
/// OS-wake, and retry wake paths in `packages/backends/skia-desktop/src/surface/recovery.rs`.
#[test]
fn flyout_hibernation_vacates_gpu_presenter_and_isolates_wake_paths() {
    let idx = repo_index();
    let mut check = GuardCheck::new(idx, "flyout-hibernation-drop-order");

    check.require_tokens(
        "packages/backends/skia-desktop/src/host/multi_window.rs",
        &["pub(crate) hibernated: bool", "fn can_present(&self) -> bool {\n        !self.hibernated"],
        "SurfaceWindow must track hibernated state and suppress presents while hibernated",
    );
    check.require_tokens(
        "packages/backends/skia-desktop/src/surface/recovery.rs",
        &[
            "fn vacate_hardware_presenter(&mut self)",
            "fn hibernate(&mut self)",
            "fn wake_from_hibernation(&mut self)",
            "self.vacate_hardware_presenter();",
            "WindowPresenter::Vacant",
        ],
        "recovery.rs must share vacate_hardware_presenter across suspend and flyout hibernation",
    );

    // AST check: ensure each wake/resume handler in recovery.rs explicitly guards on `hibernated`.
    let recovery_rel = "packages/backends/skia-desktop/src/surface/recovery.rs";
    let parsed = idx
        .parse_rust(recovery_rel)
        .expect("recovery.rs must parse as valid Rust");
    let required_methods = [
        ("hibernate", "vacate_hardware_presenter"),
        ("handle_resumed_vacant", "hibernated"),
        ("handle_system_wake", "hibernated"),
        ("handle_plugin_invalidated", "hibernated"),
        ("handle_external_frame", "hibernated"),
        ("handle_external_frame", "hibernated"),
        ("drive_recovery_retries", "hibernated"),
    ];
    let mut found = std::collections::BTreeMap::<String, String>::new();
    for item in &parsed.ast.items {
        if let syn::Item::Impl(item_impl) = item {
            for impl_item in &item_impl.items {
                if let syn::ImplItem::Fn(method) = impl_item {
                    let name = method.sig.ident.to_string();
                    let body = quote::ToTokens::to_token_stream(&method.block).to_string();
                    found.insert(name, body);
                }
            }
        }
    }
    for (method, needle) in required_methods {
        match found.get(method) {
            None => check.violations.push(Violation::new(
                recovery_rel,
                0,
                method,
                format!("[INV:flyout-hibernation-drop-order] missing expected method `{method}`"),
            )),
            Some(body) if !body.contains(needle) => check.violations.push(Violation::new(
                recovery_rel,
                0,
                method,
                format!(
                    "[INV:flyout-hibernation-drop-order] `{method}` must reference `{needle}` so hibernated windows stay isolated"
                ),
            )),
            Some(_) => {}
        }
    }

    assert_no_violations(
        "Flyout hibernation vacates hardware presenters cleanly and isolates hibernated windows from wake paths ([INV:flyout-hibernation-drop-order])",
        &check.violations,
    );
}

/// Enforces [INV:popover-dismiss-deterministic]: `compute_flyout_rect` and `ToggleDebounce` live
/// in `packages/core/interop/src/window/` with `CountingAlloc` zero-alloc guards, and `Escape`
/// dismissal routes through `handle_transient_dismiss` / `onUnconsumedEscape` in `macos-shell` and
/// `skia-shell`.
#[test]
fn popover_geometry_debounce_and_escape_dismiss_are_deterministic() {
    let idx = repo_index();
    let mut check = GuardCheck::new(idx, "popover-dismiss-deterministic");

    check.require_tokens(
        "packages/core/interop/src/window/flyout.rs",
        &["pub fn compute_flyout_rect(", "pub struct ToggleDebounce"],
        "nativeview-interop window/flyout.rs must own compute_flyout_rect and ToggleDebounce",
    );
    check.require_tokens(
        "packages/core/interop/tests/suite/main.rs",
        &["install_counting_allocator!()", "mod flyout_zero_alloc;"],
        "nativeview-interop consolidated test suite must install CountingAlloc and mount flyout_zero_alloc",
    );
    check.require_tokens(
        "packages/core/interop/tests/suite/flyout_zero_alloc.rs",
        &[
            "count_allocs(",
            "compute_flyout_rect(",
            "ToggleDebounce",
        ],
        "nativeview-interop must guard compute_flyout_rect and ToggleDebounce with CountingAlloc",
    );
    check.require_tokens(
        "hosts/macos-shell/main.mm",
        &["onUnconsumedEscape", "handle_transient_dismiss("],
        "macos-shell must route unconsumed Escape through handle_transient_dismiss",
    );
    check.require_tokens(
        "packages/backends/skia-desktop/src/host/events.rs",
        &["is_fresh_escape", "handle_transient_dismiss(sid, true, None)"],
        "skia-desktop must route unconsumed Escape through handle_transient_dismiss",
    );

    assert_no_violations(
        "Flyout placement/debounce are zero-alloc and Escape dismissal routes deterministically ([INV:popover-dismiss-deterministic])",
        &check.violations,
    );
}

/// Enforces [INV:cross-surface-reactive-wake]: `nativeview-reactive` `SharedAtom` /
/// `SharedAtomBridge` and `nativeview-app` `ReactiveMultiSurfaceApp` dispatch cross-surface wakes
/// via `WakeBridge` / `METHOD_WINDOW_REQUEST_FRAME` with `CountingAlloc` zero-alloc test coverage,
/// dogfooded in `packages/modules/app-scene/example`.
#[test]
fn cross_surface_shared_atom_wakes_without_polling_or_allocs() {
    let idx = repo_index();
    let mut check = GuardCheck::new(idx, "cross-surface-reactive-wake");

    check.require_tokens(
        "packages/core/reactive/src/shared/mod.rs",
        &["pub struct SharedAtom<"],
        "nativeview-reactive must expose SharedAtom",
    );
    check.require_tokens(
        "packages/core/reactive/src/shared/bridge.rs",
        &["pub struct SharedAtomBridge", "WakeBridge"],
        "SharedAtomBridge must wake sibling surfaces via WakeBridge",
    );
    check.require_tokens(
        "packages/core/app/src/runtime_app/trait_impl.rs",
        &["METHOD_WINDOW_REQUEST_FRAME"],
        "ReactiveRuntimeApp must request host frames via METHOD_WINDOW_REQUEST_FRAME",
    );
    check.require_tokens(
        "packages/core/app/src/multi_surface.rs",
        &["pub trait ReactiveMultiSurfaceApp"],
        "nativeview-app must expose ReactiveMultiSurfaceApp",
    );
    check.require_tokens(
        "packages/core/reactive/tests/suite/main.rs",
        &["install_counting_allocator!()", "mod zero_alloc;"],
        "nativeview-reactive test suite must install CountingAlloc and mount zero_alloc",
    );
    check.require_tokens(
        "packages/core/reactive/tests/suite/zero_alloc.rs",
        &["SharedAtomBridge"],
        "nativeview-reactive must enforce zero-alloc SharedAtomBridge wake fan-out via CountingAlloc",
    );
    check.require_tokens(
        "packages/modules/app-scene/example/src/lib.rs",
        &["ReactiveMultiSurfaceApp"],
        "packages/modules/app-scene/example must dogfood ReactiveMultiSurfaceApp",
    );
    check.require_tokens(
        "packages/modules/app-scene/example/src/model.rs",
        &["SharedAtom"],
        "packages/modules/app-scene/example must dogfood SharedAtom",
    );
    check.require_tokens(
        "packages/modules/app-scene/example/src/surfaces.rs",
        &["use_shared_atom("],
        "packages/modules/app-scene/example must subscribe to SharedAtom via use_shared_atom",
    );

    assert_no_violations(
        "SharedAtom wakes sibling ReactiveMultiSurfaceApp surfaces via WakeBridge with zero allocs ([INV:cross-surface-reactive-wake])",
        &check.violations,
    );
}
