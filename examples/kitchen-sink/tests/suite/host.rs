//! Host-event, OS appearance/Dynamic Type, layout grid, and Direct-FFI desktop menu integration
//! tests for `nativeview-example-kitchen-sink`.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::KitchenSinkModule;
use nativeview_tables::TestIdExt;

use super::common::press_test_id;

#[test]
fn service_window_insets_reach_kitchen_sink_module_and_survive_state_restore() {
    use nativeview_abi::{
        encode_single_push_into, NV_EVENT_WINDOW_KEYBOARD_INSETS,
        NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
    };
    use nativeview_tables::tables::Layout;

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 860.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    press_test_id(module.runtime_app_mut(), &mut headless, "ks-nav-layout", 2);

    let mut sa_payload = [0u8; 16];
    sa_payload[0..4].copy_from_slice(&44.0f32.to_le_bytes());
    sa_payload[8..12].copy_from_slice(&34.0f32.to_le_bytes());
    let mut sa_batch = [0u8; 64];
    let sa_wire = encode_single_push_into(
        &mut sa_batch,
        SERVICE_WINDOW,
        NV_EVENT_WINDOW_SAFE_AREA_INSETS,
        &sa_payload,
    )
    .expect("safe-area batch");
    assert!(module.dispatch_host_events(sa_wire));

    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&280.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&200u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    let mut kb_batch = [0u8; 64];
    let kb_wire = encode_single_push_into(
        &mut kb_batch,
        SERVICE_WINDOW,
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        &kb_payload,
    )
    .expect("keyboard batch");
    assert!(module.dispatch_host_events(kb_wire));

    module.commit_to(FrameId(3), &mut headless).expect("frame 3");
    let kav = module
        .surface()
        .store()
        .get_by_test_id("ks-keyboard-avoiding")
        .expect("exactly one node with this test_id");
    assert_eq!(
        module
            .surface()
            .store()
            .row::<Layout>(kav)
            .padding_bottom()
            .value(),
        280.0
    );

    // Restoring state rebuilds `self.app` while preserving live host insets.
    let snap = module.snapshot_state().to_vec();
    assert!(module.try_restore_state(&snap));
    module.commit_to(FrameId(4), &mut headless).expect("frame 4");
    let kav_restored = module
        .surface()
        .store()
        .get_by_test_id("ks-keyboard-avoiding")
        .expect("exactly one node with this test_id");
    assert_eq!(
        module
            .surface()
            .store()
            .row::<Layout>(kav_restored)
            .padding_bottom()
            .value(),
        280.0
    );
}

#[test]
fn os_appearance_host_events_retheme_auto_mode_in_place_and_pinned_modes_ignore_the_os_scheme() {
    use nativeview_abi::{ColorScheme, ContrastLevel, HostServiceId, NV_DIRECT_EVENT_FLAG_RETAINED};
    use nativeview_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};
    use nativeview_tables::tables::Visual;

    let os = |scheme, contrast| {
        ThemeSnapshot {
            color_scheme: Some(scheme),
            contrast,
            ..ThemeSnapshot::default()
        }
        .to_repr_c_bytes()
    };
    let root_bg = |m: &KitchenSinkModule| {
        let store = m.surface().store();
        store
            .row::<Visual>(
                store
                    .get_by_test_id("kitchen-sink-root")
                    .expect("exactly one node with this test_id"),
            )
            .background()
    };
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1440.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    assert!(headless
        .render_ascii_tree(module.surface().store())
        .contains("Auto · Comfortable"));
    let dark = root_bg(&module);
    press_test_id(module.runtime_app_mut(), &mut headless, "ks-counter-inc", 2);

    let light_raw = os(ColorScheme::Light, ContrastLevel::Standard);
    assert!(
        !module.dispatch_host_events(&light_raw),
        "raw 12-byte slices without NVHB magic are ignored"
    );
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_raw,
    ));
    assert!(
        !module.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            &light_raw,
        ),
        "same appearance is a no-op"
    );
    assert!(
        !module.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            0,
            b"not a theme snapshot",
        ),
        "malformed payloads are ignored"
    );
    assert!(
        !module.dispatch_direct_event(
            HostServiceId(0xDEAD_BEEF),
            EVENT_THEME_CHANGED,
            0,
            &light_raw,
        ),
        "foreign services are ignored"
    );
    module.commit_to(FrameId(3), &mut headless).expect("frame 3");
    let light = root_bg(&module);
    assert_ne!(light, dark, "Auto mode follows the OS light scheme");
    assert!(
        headless
            .render_ascii_tree(module.surface().store())
            .contains("Count: 1"),
        "re-themed without losing state"
    );

    let hc_dark_raw = os(ColorScheme::Dark, ContrastLevel::High);
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &hc_dark_raw,
    ));
    module.commit_to(FrameId(4), &mut headless).expect("frame 4");
    let hc_dark = root_bg(&module);
    assert!(
        hc_dark != dark && hc_dark != light,
        "high contrast resolves its own polarity"
    );

    // Auto -> Light -> Dark: a pinned scheme ignores the OS scheme.
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_raw,
    ));
    press_test_id(module.runtime_app_mut(), &mut headless, "ks-workbench-toggle", 5);
    assert!(headless
        .render_ascii_tree(module.surface().store())
        .contains("Theme: Auto"));
    press_test_id(module.runtime_app_mut(), &mut headless, "ks-theme-toggle", 6);
    press_test_id(module.runtime_app_mut(), &mut headless, "ks-theme-toggle", 7);
    assert!(headless
        .render_ascii_tree(module.surface().store())
        .contains("Theme: Dark"));
    assert_eq!(root_bg(&module), dark, "pinned Dark under a light OS");
}

/// Native backends do not evaluate `@media` rules yet, so this covers the base (row) layout; the
/// stacked 390px column is guarded in the browser by `run.mjs` (collapsed flex items).
#[test]
fn two_col_cells_share_the_row_with_equal_widths() {
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1440.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    let [counter, cursor, buttons] = ["ks-counter-card", "ks-cursor-card", "ks-buttons-card"]
        .map(|tid| {
            headless
                .layout_of(
                    module
                        .surface()
                        .store()
                        .get_by_test_id(tid)
                        .expect("exactly one node with this test_id"),
                )
                .unwrap_or_default()
        });
    assert_eq!(counter.y, cursor.y, "counter and cursor cards share one row");
    assert!(
        (counter.width - cursor.width).abs() < 1.0,
        "equal-width cells {counter:?} {cursor:?}"
    );
    assert!(
        counter.height > 60.0 && cursor.height > 60.0,
        "cells keep their content height"
    );
    assert!(
        buttons.y >= counter.y + counter.height,
        "the next row starts below the first"
    );
}

#[test]
fn desktop_menu_direct_ffi_syncs_caps_and_dispatches_menu_and_tray_events() {
    use std::ffi::c_void;
    use std::sync::Arc;

    use nativeview_abi::{
        DirectOpsHeader, InterfaceId, NvDirectHostEnv, SurfaceToken, NV_DIRECT_ABI_VERSION,
    };
    use nativeview_desktop_menu::{
        box_desktop_menu_host_ops, DesktopMenuCapabilities, MemoryDesktopMenu,
        MenuEventSource, NvModDesktopMenuHostOps, TrayTrigger, EVENT_CONTEXT_MENU_CLOSED,
        EVENT_MENU_ACTION, EVENT_TRAY_ACTIVATED, NV_MOD_DESKTOP_MENU_SERVICE_ID,
    };
    use nativeview_example_kitchen_sink_app::{KS_MENU_INCREMENT, KS_MENU_RESET};

    unsafe extern "C" fn test_get_ops(
        env_ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void {
        if env_ctx.is_null() {
            return core::ptr::null();
        }
        // SAFETY: `env_ctx` points to a pinned `OwnedHostOps<NvModDesktopMenuHostOps>` alive for the test.
        let ops =
            unsafe { &*(env_ctx as *const nativeview_abi::OwnedHostOps<NvModDesktopMenuHostOps>) };
        if ops.interface_id() == interface_id && ops.schema_hash() == schema_hash {
            let ptr = ops.as_ptr().cast::<c_void>();
            // SAFETY: `ptr` is owned by `ops`.
            if unsafe {
                DirectOpsHeader::validate_prefix(ptr, interface_id, schema_hash, expected_size)
            } {
                return ptr;
            }
        }
        core::ptr::null()
    }

    let mem = Arc::new(MemoryDesktopMenu::new());
    let owned_ops = box_desktop_menu_host_ops(Arc::clone(&mem));
    let env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        env_ctx: (&owned_ops as *const nativeview_abi::OwnedHostOps<NvModDesktopMenuHostOps>)
            .cast_mut()
            .cast(),
        get_host_ops: Some(test_get_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1440.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");
    press_test_id(module.runtime_app_mut(), &mut headless, "ks-nav-overlays", 2);

    assert!(module.bind_direct_host_sync(Some(env)));
    assert_eq!(
        module.state_snapshot().desktop_menu_caps,
        DesktopMenuCapabilities {
            has_app_menu_bar: true,
            has_window_menu_bar: true,
            has_native_context_menu: true,
            has_system_tray: true,
            has_tray_title: true,
            has_tray_anchor_rect: true,
            has_tray_split_clicks: true,
            reserved: 0,
        }
    );

    // Clicking Install Native Menu populates `mem.app_menu()` over Direct-FFI!
    press_test_id(
        module.runtime_app_mut(),
        &mut headless,
        "ks-desktop-menu-install",
        3,
    );
    assert!(
        !mem.app_menu().is_empty(),
        "Kitchen Sink install button must push menu over Direct-FFI"
    );

    // Emit MenuAction(KS_MENU_INCREMENT) -> increments counter and updates last-event badge.
    let mut payload = Vec::with_capacity(9);
    payload.push(MenuEventSource::AppMenuBar as u8);
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.extend_from_slice(&KS_MENU_INCREMENT.to_le_bytes());
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &payload,
    ));
    assert_eq!(module.count(), 1);
    assert_eq!(
        module.state_snapshot().desktop_menu_last_event,
        format!("MenuAction(#{KS_MENU_INCREMENT})")
    );

    // Emit MenuAction(KS_MENU_RESET) -> resets counter to 0.
    payload.clear();
    payload.push(MenuEventSource::ContextMenu as u8);
    payload.extend_from_slice(&1u32.to_le_bytes());
    payload.extend_from_slice(&KS_MENU_RESET.to_le_bytes());
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &payload,
    ));
    assert_eq!(module.count(), 0);

    // Emit ContextMenuClosed and TrayActivated events.
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_CONTEXT_MENU_CLOSED,
        0,
        &42u64.to_le_bytes(),
    ));
    assert_eq!(
        module.state_snapshot().desktop_menu_last_event,
        "ContextMenuClosed(#42)"
    );

    let mut tray_payload = Vec::with_capacity(33);
    tray_payload.extend_from_slice(&1u32.to_le_bytes());
    tray_payload.push(TrayTrigger::LeftClick as u8);
    // 28-byte TrayAnchorRect POD (x=100, y=20, w=22, h=22, scale=2, display=1, bar_edge=Top(1), is_exact=1, pad=0,0).
    tray_payload.extend_from_slice(&100.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&20.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&22.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&22.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&2.0f32.to_le_bytes());
    tray_payload.extend_from_slice(&1u32.to_le_bytes());
    tray_payload.extend_from_slice(&[1u8, 1u8, 0u8, 0u8]);
    assert!(module.dispatch_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_TRAY_ACTIVATED,
        0,
        &tray_payload,
    ));
    assert!(module
        .state_snapshot()
        .desktop_menu_last_event
        .contains("TrayActivated(#1"));

    module.commit_to(FrameId(4), &mut headless).expect("frame 4");
    let tree = headless.render_ascii_tree(module.surface().store());
    assert!(tree.contains("App Menu: On"));
    assert!(tree.contains("TrayActivated(#1"));
}

#[test]
fn theme_changed_font_scale_x1000_drives_kitchen_sink_typography_and_sanitizes_zero() {
    use nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED;
    use nativeview_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};
    use nativeview_tables::tables::Typography;

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");

    let val_node = module
        .surface()
        .store()
        .get_by_test_id("ks-scaled-row-value")
        .expect("exactly one node with this test_id");
    let sz_1x = module.surface().store().row::<Typography>(val_node).font_size();
    assert!(
        (sz_1x - 15.0).abs() < 0.01,
        "expected 15px body at 1.0x, got {sz_1x}"
    );

    // Dispatch live EVENT_THEME_CHANGED with 200% font scale (2000).
    let raw_2x = ThemeSnapshot {
        font_scale_x1000: 2000,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &raw_2x,
    ));
    module.commit_to(FrameId(2), &mut headless).expect("frame 2");
    let val_node_2x = module
        .surface()
        .store()
        .get_by_test_id("ks-scaled-row-value")
        .expect("exactly one node with this test_id");
    let sz_2x = module
        .surface()
        .store()
        .row::<Typography>(val_node_2x)
        .font_size();
    assert!(
        (sz_2x - 30.0).abs() < 0.01,
        "expected 30px body at 2.0x, got {sz_2x}"
    );
    let tree_2x = headless.render_ascii_tree(module.surface().store());
    assert!(tree_2x.contains("Scale: 200%") && tree_2x.contains("Stacked (Column)"));

    // Corrupt/zero font_scale_x1000 sanitizes safely back to 1.0x (15px).
    let raw_zero = ThemeSnapshot {
        font_scale_x1000: 0,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &raw_zero,
    ));
    module.commit_to(FrameId(3), &mut headless).expect("frame 3");
    let val_node_zero = module
        .surface()
        .store()
        .get_by_test_id("ks-scaled-row-value")
        .expect("exactly one node with this test_id");
    let sz_zero = module
        .surface()
        .store()
        .row::<Typography>(val_node_zero)
        .font_size();
    assert!(
        (sz_zero - 15.0).abs() < 0.01,
        "expected sanitized 15px body, got {sz_zero}"
    );
}

#[test]
fn direct_event_subscriber_on_theme_changed_does_not_short_circuit_kitchen_sink_os_theme_apply() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{ColorScheme, ContrastLevel, NV_DIRECT_EVENT_FLAG_RETAINED};
    use nativeview_system_env::{ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};
    use nativeview_tables::tables::{Typography, Visual};

    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).expect("frame 1");

    let dark_bg = module
        .surface()
        .store()
        .row::<Visual>(
            module
                .surface()
                .store()
                .get_by_test_id("kitchen-sink-root")
                .expect("exactly one node with this test_id"),
        )
        .background();

    // Register a DirectEventBus subscriber on EVENT_THEME_CHANGED so `surface.dispatch_direct_event`
    // returns `true` — KitchenSinkModule MUST still run `apply_os_theme` (no `||` short-circuit)!
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_cb = Arc::clone(&hits);
    let _sub = module.direct_events().subscribe(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        move |_| {
            hits_cb.fetch_add(1, Ordering::AcqRel);
        },
    );

    let light_2x = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        font_scale_x1000: 2000,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_2x,
    ));
    assert_eq!(hits.load(Ordering::Acquire), 1);

    module.commit_to(FrameId(2), &mut headless).expect("frame 2");
    let light_bg = module
        .surface()
        .store()
        .row::<Visual>(
            module
                .surface()
                .store()
                .get_by_test_id("kitchen-sink-root")
                .expect("exactly one node with this test_id"),
        )
        .background();
    assert_ne!(
        light_bg, dark_bg,
        "apply_os_theme must still retheme root background when a DirectEventBus subscriber handles EVENT_THEME_CHANGED"
    );
    let val_node = module
        .surface()
        .store()
        .get_by_test_id("ks-scaled-row-value")
        .expect("exactly one node with this test_id");
    let sz_2x = module
        .surface()
        .store()
        .row::<Typography>(val_node)
        .font_size();
    assert!(
        (sz_2x - 30.0).abs() < 0.01,
        "apply_os_theme must still update TextScale to 2.0x (30px), got {sz_2x}"
    );
}
