//! Native desktop menu bar & context menu model for **Aether Studio Workspace**.
//!
//! Uses `nativeview-desktop-menu`'s flat parent-indexed [`MenuBuilder`] so macOS (`NSMenu`), Windows
//! (`HMENU` + `HACCEL`), Linux GTK4 (`GMenu`), and Qt 6 (`QMenuBar`) receive a real OS menu bar
//! when `capabilities()` reports `has_app_menu_bar || has_window_menu_bar`, while Web and mobile
//! hosts (which honestly report all-`false`) keep `nativeview-ui`'s in-window menus untouched.

use nativeview_desktop_menu::{
    MenuBuilder, MenuItemPatch, MenuItemSpec, PredefinedMenuRole,
};

use crate::direct_host::STUDIO_EXTERNAL_DOCS_URL;
use crate::state::{ActiveView, WorkspaceState};
use crate::ui::palette::PaletteHostEffect;

/// Top-level submenu IDs.
pub const MENU_ROOT_APP: u32 = 5;
pub const MENU_ROOT_FILE: u32 = 1;
pub const MENU_ROOT_EDIT: u32 = 2;
pub const MENU_ROOT_VIEW: u32 = 3;
pub const MENU_ROOT_WINDOW: u32 = 4;

/// macOS Application menu (slot 0) predefined role IDs.
pub const MENU_APP_ABOUT: u32 = 50;
pub const MENU_APP_SEP1: u32 = 51;
pub const MENU_APP_HIDE: u32 = 52;
pub const MENU_APP_HIDE_OTHERS: u32 = 53;
pub const MENU_APP_SHOW_ALL: u32 = 54;
pub const MENU_APP_SEP2: u32 = 55;
pub const MENU_APP_QUIT: u32 = 56;

/// File menu item IDs.
pub const MENU_FILE_NEW_TASK: u32 = 10;
pub const MENU_FILE_TOGGLE_PALETTE: u32 = 11;
pub const MENU_FILE_SEP: u32 = 12;
pub const MENU_FILE_QUIT: u32 = 13;
pub const MENU_FILE_OPEN_DOCS: u32 = 14;
#[cfg(feature = "filesystem")]
pub const MENU_FILE_IMPORT_MD: u32 = 15;
#[cfg(feature = "filesystem")]
pub const MENU_FILE_EXPORT_MD: u32 = 16;

/// Edit predefined role IDs.
pub const MENU_EDIT_UNDO: u32 = 20;
pub const MENU_EDIT_REDO: u32 = 21;
pub const MENU_EDIT_SEP: u32 = 22;
pub const MENU_EDIT_CUT: u32 = 23;
pub const MENU_EDIT_COPY: u32 = 24;
pub const MENU_EDIT_PASTE: u32 = 25;
pub const MENU_EDIT_SELECT_ALL: u32 = 26;

/// View menu item IDs (radio group 1 for active workspace view + Studio Inspector checkbox).
pub const MENU_VIEW_RADIO_GROUP: u16 = 1;
pub const MENU_VIEW_BOARD: u32 = 30;
pub const MENU_VIEW_DOCS: u32 = 31;
pub const MENU_VIEW_WORKBENCH: u32 = 32;
pub const MENU_VIEW_METRICS: u32 = 33;
pub const MENU_VIEW_SEP: u32 = 34;
pub const MENU_VIEW_TOGGLE_STUDIO: u32 = 35;

/// Window predefined role IDs.
pub const MENU_WINDOW_MINIMIZE: u32 = 40;
pub const MENU_WINDOW_ZOOM: u32 = 41;
pub const MENU_WINDOW_FULLSCREEN: u32 = 42;
pub const MENU_WINDOW_CLOSE: u32 = 43;

/// Context menu item IDs (matching primary actions so one handler dispatches both).
pub const MENU_CTX_NEW_TASK: u32 = 101;
pub const MENU_CTX_TOGGLE_PALETTE: u32 = 102;
pub const MENU_CTX_SEP: u32 = 103;
pub const MENU_CTX_TOGGLE_STUDIO: u32 = 104;

/// Builds the full flat parent-indexed Studio menu bar.
///
/// When `include_app_menu` is `true` (macOS `has_app_menu_bar`), prepends the standard macOS
/// slot-0 Application Menu (`Aether Studio` with `About`/`Hide`/`Hide Others`/`Show All`/`Quit`)
/// ahead of `File`/`Edit`/`View`/`Window` so `NSApp.mainMenu` never turns `File` into the App menu.
pub fn build_studio_menu(
    active_view: ActiveView,
    studio_panel_open: bool,
    include_app_menu: bool,
) -> Vec<MenuItemSpec> {
    let mut b = MenuBuilder::new();
    if include_app_menu {
        b = b.submenu(MENU_ROOT_APP, "Aether Studio", |m| {
            m.predefined(MENU_APP_ABOUT, PredefinedMenuRole::About)
                .separator(MENU_APP_SEP1)
                .predefined(MENU_APP_HIDE, PredefinedMenuRole::Hide)
                .predefined(MENU_APP_HIDE_OTHERS, PredefinedMenuRole::HideOthers)
                .predefined(MENU_APP_SHOW_ALL, PredefinedMenuRole::ShowAll)
                .separator(MENU_APP_SEP2)
                .predefined(MENU_APP_QUIT, PredefinedMenuRole::Quit)
        });
    }
    b.submenu(MENU_ROOT_FILE, "File", |m| {
        let m = m
            .action(MENU_FILE_NEW_TASK, "New Task", "CmdOrCtrl+N")
            .action(MENU_FILE_TOGGLE_PALETTE, "Command Palette", "CmdOrCtrl+K");
        #[cfg(feature = "filesystem")]
        let m = m
            .action(MENU_FILE_IMPORT_MD, "Import Markdown...", "CmdOrCtrl+O")
            .action(MENU_FILE_EXPORT_MD, "Save Markdown...", "CmdOrCtrl+S");
        let m = m.action(MENU_FILE_OPEN_DOCS, "Open NV Docs", "");
        if include_app_menu {
            m
        } else {
            m.separator(MENU_FILE_SEP)
                .predefined(MENU_FILE_QUIT, PredefinedMenuRole::Quit)
        }
    })
    .submenu(MENU_ROOT_EDIT, "Edit", |m| {
        m.predefined(MENU_EDIT_UNDO, PredefinedMenuRole::Undo)
            .predefined(MENU_EDIT_REDO, PredefinedMenuRole::Redo)
            .separator(MENU_EDIT_SEP)
            .predefined(MENU_EDIT_CUT, PredefinedMenuRole::Cut)
            .predefined(MENU_EDIT_COPY, PredefinedMenuRole::Copy)
            .predefined(MENU_EDIT_PASTE, PredefinedMenuRole::Paste)
            .predefined(MENU_EDIT_SELECT_ALL, PredefinedMenuRole::SelectAll)
    })
    .submenu(MENU_ROOT_VIEW, "View", |m| {
        m.radio(
            MENU_VIEW_BOARD,
            "Issue Board",
            "CmdOrCtrl+1",
            MENU_VIEW_RADIO_GROUP,
            active_view == ActiveView::Board,
        )
        .radio(
            MENU_VIEW_DOCS,
            "Docs & Notes",
            "CmdOrCtrl+2",
            MENU_VIEW_RADIO_GROUP,
            active_view == ActiveView::Docs,
        )
        .radio(
            MENU_VIEW_WORKBENCH,
            "Studio Workbench",
            "CmdOrCtrl+3",
            MENU_VIEW_RADIO_GROUP,
            active_view == ActiveView::Workbench,
        )
        .radio(
            MENU_VIEW_METRICS,
            "Metrics",
            "CmdOrCtrl+4",
            MENU_VIEW_RADIO_GROUP,
            active_view == ActiveView::Metrics,
        )
        .separator(MENU_VIEW_SEP)
        .checkbox(
            MENU_VIEW_TOGGLE_STUDIO,
            "Show Studio Panel",
            "CmdOrCtrl+Shift+S",
            studio_panel_open,
        )
    })
    .submenu(MENU_ROOT_WINDOW, "Window", |m| {
        m.predefined(MENU_WINDOW_MINIMIZE, PredefinedMenuRole::Minimize)
            .predefined(MENU_WINDOW_ZOOM, PredefinedMenuRole::Zoom)
            .predefined(MENU_WINDOW_FULLSCREEN, PredefinedMenuRole::FullScreen)
            .predefined(MENU_WINDOW_CLOSE, PredefinedMenuRole::CloseWindow)
    })
    .build_items()
    .unwrap_or_default()
}

/// Builds O(1) incremental [`MenuItemPatch`] updates keeping the 4 View radio items in sync.
pub const fn studio_view_radio_patches(active_view: ActiveView) -> [MenuItemPatch; 4] {
    [
        MenuItemPatch {
            item_id: MENU_VIEW_BOARD,
            label: None,
            enabled: None,
            checked: Some(matches!(active_view, ActiveView::Board)),
        },
        MenuItemPatch {
            item_id: MENU_VIEW_DOCS,
            label: None,
            enabled: None,
            checked: Some(matches!(active_view, ActiveView::Docs)),
        },
        MenuItemPatch {
            item_id: MENU_VIEW_WORKBENCH,
            label: None,
            enabled: None,
            checked: Some(matches!(active_view, ActiveView::Workbench)),
        },
        MenuItemPatch {
            item_id: MENU_VIEW_METRICS,
            label: None,
            enabled: None,
            checked: Some(matches!(active_view, ActiveView::Metrics)),
        },
    ]
}

/// Builds a native right-click context menu for the Studio canvas/board area.
pub fn build_studio_context_menu(studio_panel_open: bool) -> Vec<MenuItemSpec> {
    MenuBuilder::new()
        .action(MENU_CTX_NEW_TASK, "New Task", "CmdOrCtrl+N")
        .action(MENU_CTX_TOGGLE_PALETTE, "Command Palette", "CmdOrCtrl+K")
        .separator(MENU_CTX_SEP)
        .checkbox(
            MENU_CTX_TOGGLE_STUDIO,
            "Show Studio Panel",
            "CmdOrCtrl+Shift+S",
            studio_panel_open,
        )
        .build_items()
        .unwrap_or_default()
}

/// Builds an O(1) incremental [`MenuItemPatch`] keeping the native Studio Panel checkbox in sync.
pub const fn studio_panel_checked_patch(studio_panel_open: bool) -> MenuItemPatch {
    MenuItemPatch {
        item_id: MENU_VIEW_TOGGLE_STUDIO,
        label: None,
        enabled: None,
        checked: Some(studio_panel_open),
    }
}

/// Maps native File menu items that execute host OS capabilities onto [`PaletteHostEffect`].
pub const fn menu_item_host_effect(item_id: u32) -> Option<PaletteHostEffect> {
    match item_id {
        MENU_FILE_OPEN_DOCS => Some(PaletteHostEffect::OpenExternalUrl(STUDIO_EXTERNAL_DOCS_URL)),
        #[cfg(feature = "filesystem")]
        MENU_FILE_IMPORT_MD => Some(PaletteHostEffect::ImportMarkdown),
        #[cfg(feature = "filesystem")]
        MENU_FILE_EXPORT_MD => Some(PaletteHostEffect::SaveMarkdown),
        _ => None,
    }
}

/// Applies an incoming `menu_action` item ID to [`WorkspaceState`], returning `true` if mutated.
pub fn apply_studio_menu_action(state: &mut WorkspaceState, item_id: u32) -> bool {
    match item_id {
        MENU_FILE_NEW_TASK | MENU_CTX_NEW_TASK => {
            state.create_new_task();
            true
        }
        MENU_FILE_TOGGLE_PALETTE | MENU_CTX_TOGGLE_PALETTE => {
            state.toggle_palette();
            true
        }
        MENU_VIEW_BOARD => {
            state.select_view(ActiveView::Board);
            true
        }
        MENU_VIEW_DOCS => {
            state.select_view(ActiveView::Docs);
            true
        }
        MENU_VIEW_WORKBENCH => {
            state.select_view(ActiveView::Workbench);
            true
        }
        MENU_VIEW_METRICS => {
            state.select_view(ActiveView::Metrics);
            true
        }
        MENU_VIEW_TOGGLE_STUDIO | MENU_CTX_TOGGLE_STUDIO => {
            state.toggle_studio_panel();
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::sync::Arc;

    use nativeview_abi::{
        DirectOpsHeader, InterfaceId, NvDirectHostEnv, SurfaceId, SurfaceToken,
        NV_DIRECT_ABI_VERSION,
    };
    use nativeview_desktop_menu::{
        box_desktop_menu_backend_host_ops, ContextMenuRequest, DesktopMenuCapabilities, MemoryDesktopMenu,
        MenuEventSource, NvModDesktopMenuHostOps, EVENT_MENU_ACTION,
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
    };
    use nativeview_engine::NvApp;

    use super::*;
    use crate::StudioWorkspaceModule;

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
        let ops = unsafe { &*(env_ctx as *const nativeview_abi::OwnedHostOps<NvModDesktopMenuHostOps>) };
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

    fn make_direct_env(ops: &nativeview_abi::OwnedHostOps<NvModDesktopMenuHostOps>) -> NvDirectHostEnv {
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
            surface: SurfaceToken::new(SurfaceId::ROOT, 1),
            env_ctx: (ops as *const nativeview_abi::OwnedHostOps<NvModDesktopMenuHostOps>).cast_mut().cast(),
            get_host_ops: Some(test_get_ops),
            alloc_async_slot: None,
            cancel_async_slot: None,
            async_done: None,
            wake: None,
        }
    }

    #[test]
    fn studio_installs_native_menu_and_dispatches_actions_with_o1_checkbox_sync() {
        let mem = Arc::new(MemoryDesktopMenu::new());
        let owned_ops = box_desktop_menu_backend_host_ops(Arc::clone(&mem));
        let env = make_direct_env(&owned_ops);

        let mut module = StudioWorkspaceModule::with_services(
            SurfaceId::ROOT,
            Arc::new(crate::StudioHostServices::new()),
        );
        let initial_tasks = module.state_snapshot().current.tasks.len();
        let initial_panel = module.state_snapshot().current.studio.panel_open;

        let _ = module.bind_direct_host_sync(Some(env));
        assert!(module.desktop_menu_capabilities().has_app_menu_bar);
        let app_items = mem.app_menu();
        assert!(
            !app_items.is_empty(),
            "Studio must install its native desktop menu bar on bind_direct_host"
        );
        // macOS `has_app_menu_bar` puts the App Menu ("Aether Studio") at slot 0 before File.
        assert_eq!(app_items[0].id, MENU_ROOT_APP);
        assert_eq!(app_items[0].label, "Aether Studio");

        // Emit a real binary wire `menu_action` for New Task.
        let mut payload = Vec::with_capacity(9);
        payload.push(MenuEventSource::AppMenuBar as u8);
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&MENU_FILE_NEW_TASK.to_le_bytes());
        assert!(module.dispatch_direct_event(
            NV_MOD_DESKTOP_MENU_SERVICE_ID,
            EVENT_MENU_ACTION,
            0,
            &payload,
        ));
        assert_eq!(module.state_snapshot().current.tasks.len(), initial_tasks + 1);

        // Toggle Studio panel via menu action and verify O(1) `update_item` synced the checkbox!
        payload.clear();
        payload.push(MenuEventSource::AppMenuBar as u8);
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&MENU_VIEW_TOGGLE_STUDIO.to_le_bytes());
        assert!(module.dispatch_direct_event(
            NV_MOD_DESKTOP_MENU_SERVICE_ID,
            EVENT_MENU_ACTION,
            0,
            &payload,
        ));
        let toggled = module.state_snapshot().current.studio.panel_open;
        assert_eq!(toggled, !initial_panel);
        let synced_item = mem
            .app_menu()
            .into_iter()
            .find(|i| i.id == MENU_VIEW_TOGGLE_STUDIO)
            .expect("Studio Panel menu item exists");
        assert_eq!(synced_item.checked, toggled);

        // Switch view to Docs via menu action and verify radio items sync in native menu bar.
        payload.clear();
        payload.push(MenuEventSource::AppMenuBar as u8);
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&MENU_VIEW_DOCS.to_le_bytes());
        assert!(module.dispatch_direct_event(
            NV_MOD_DESKTOP_MENU_SERVICE_ID,
            EVENT_MENU_ACTION,
            0,
            &payload,
        ));
        assert_eq!(module.state_snapshot().current.active_view, ActiveView::Docs);
        let docs_item = mem
            .app_menu()
            .into_iter()
            .find(|i| i.id == MENU_VIEW_DOCS)
            .expect("Docs menu item exists");
        let board_item = mem
            .app_menu()
            .into_iter()
            .find(|i| i.id == MENU_VIEW_BOARD)
            .expect("Board menu item exists");
        assert!(docs_item.checked && !board_item.checked);

        // Two-way sync: mutating state via props (outside inbound menu actions) updates native menu bar.
        let entries = [
            nativeview_abi::NvMapEntry::new("view", nativeview_abi::NvValue::from_str("metrics")),
            nativeview_abi::NvMapEntry::new("studioOpen", nativeview_abi::NvValue::bool(!toggled)),
        ];
        // SAFETY: `entries` outlives the `NvPropsRef` borrow passed to `set_props`.
        assert!(module.set_props(unsafe { nativeview_abi::NvPropsRef::from_slice(&entries) }));
        let metrics_item = mem
            .app_menu()
            .into_iter()
            .find(|i| i.id == MENU_VIEW_METRICS)
            .expect("Metrics menu item exists");
        let panel_item = mem
            .app_menu()
            .into_iter()
            .find(|i| i.id == MENU_VIEW_TOGGLE_STUDIO)
            .expect("Panel menu item exists");
        assert!(metrics_item.checked);
        assert_eq!(panel_item.checked, !toggled);
    }

    #[test]
    fn studio_falls_back_gracefully_when_web_or_mobile_reports_all_false_capabilities() {
        let web_caps = DesktopMenuCapabilities {
            has_app_menu_bar: false,
            has_window_menu_bar: false,
            has_native_context_menu: false,
            has_system_tray: false,
            has_tray_title: false,
            has_tray_anchor_rect: false,
            has_tray_split_clicks: false,
            reserved: 0,
        };
        let mem = Arc::new(MemoryDesktopMenu::with_capabilities(web_caps));
        let owned_ops = box_desktop_menu_backend_host_ops(Arc::clone(&mem));
        let env = make_direct_env(&owned_ops);

        let mut module = StudioWorkspaceModule::with_services(
            SurfaceId::ROOT,
            Arc::new(crate::StudioHostServices::new()),
        );
        let _ = module.bind_direct_host_sync(Some(env));
        assert_eq!(module.desktop_menu_capabilities(), web_caps);
        assert!(
            mem.app_menu().is_empty(),
            "Web/mobile hosts with all-false capabilities must not receive native menu installs"
        );
        assert!(!module.show_desktop_context_menu(ContextMenuRequest {
            request_id: 1,
            surface_id: 1,
            x: 10.0,
            y: 20.0,
            items: build_studio_context_menu(true),
        }));
    }
}
