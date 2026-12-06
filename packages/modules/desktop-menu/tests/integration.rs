//! End-to-end tests for `nativeview-desktop-menu` v2:
//! - Strict adversarial DAG, cycle, depth, cardinality, multi-frame RGBA overflow, and NUL validation
//! - Portable zero-dep accelerator parser, OS formatter, and key matcher
//! - `MemoryDesktopMenu` CRUD, O(1) `update_item` & `update_tray_icon`, `get_tray_anchor_rect`,
//!   `SurfaceToken` forwarding via `box_desktop_menu_backend_host_ops`, and `Direct`/`Wire` round-trips
//! - Wire decoder fuzzing & event emit/decode round-trips (including 28B `TrayAnchorRect` & `tray_availability_changed`)

use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken};
use nativeview_desktop_menu::spec::wire::{dispatch_desktop_menu_wire, WireDesktopMenuClient};
use nativeview_desktop_menu::spec::DesktopMenuBackend as GeneratedDesktopMenuBackend;
use nativeview_desktop_menu::{
    box_desktop_menu_backend_host_ops, Accelerator, AcceleratorKey, AcceleratorPlatform, BarEdge,
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, DesktopMenuEvent,
    DirectDesktopMenuClient, MemoryDesktopMenu, MenuBuilder, MenuEventSource, MenuItemKind,
    MenuItemPatch, MenuItemSpec, Modifiers, PredefinedMenuRole, TrayAnchorRect, TrayIconFrame,
    TrayIconPatch, TrayIconSpec, TrayTrigger, EVENT_CONTEXT_MENU_CLOSED, EVENT_MENU_ACTION,
    EVENT_TRAY_ACTIVATED, EVENT_TRAY_AVAILABILITY_CHANGED, MAX_MENU_DEPTH, MAX_MENU_ITEMS,
    MAX_TRAY_ICON_DIM, MAX_TRAY_ICON_FRAMES, METHOD_CAPABILITIES, METHOD_GET_TRAY_ANCHOR_RECT,
    METHOD_REMOVE_TRAY_ICON, METHOD_SET_APP_MENU, METHOD_SET_TRAY_ICON, METHOD_SET_WINDOW_MENU,
    METHOD_SHOW_CONTEXT_MENU, METHOD_UPDATE_ITEM, METHOD_UPDATE_TRAY_ICON,
    NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};

fn sample_action(id: u32, parent_id: u32, label: &str) -> MenuItemSpec {
    MenuItemSpec {
        id,
        parent_id,
        kind: MenuItemKind::Action,
        role: PredefinedMenuRole::None,
        label: label.to_owned(),
        accelerator: String::new(),
        enabled: true,
        checked: false,
        radio_group: 0,
    }
}

fn sample_submenu(id: u32, parent_id: u32, label: &str) -> MenuItemSpec {
    MenuItemSpec {
        id,
        parent_id,
        kind: MenuItemKind::Submenu,
        role: PredefinedMenuRole::None,
        label: label.to_owned(),
        accelerator: String::new(),
        enabled: true,
        checked: false,
        radio_group: 0,
    }
}

fn sample_tray(tray_id: u32) -> TrayIconSpec {
    TrayIconSpec {
        tray_id,
        title: String::new(),
        tooltip: "Tray".to_owned(),
        accessible_label: "Tray".to_owned(),
        icon_frames: Vec::new(),
        is_template: false,
        visible: true,
        menu_on_left_click: false,
        menu_items: Vec::new(),
    }
}

#[test]
fn adversarial_dag_validation_rejects_every_malformed_tree() {
    let mem = MemoryDesktopMenu::new();

    // 1. id == 0 rejected.
    let err = mem
        .set_app_menu(vec![sample_action(0, 0, "Bad")])
        .expect_err("id == 0 must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // 2. Duplicate IDs rejected.
    let err = mem
        .set_app_menu(vec![sample_action(1, 0, "A"), sample_action(1, 0, "B")])
        .expect_err("duplicate id must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // 3. Dangling parent_id rejected.
    let err = mem
        .set_app_menu(vec![sample_action(2, 99, "Orphan")])
        .expect_err("dangling parent_id must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // 4. Forward-only parent_id rejected (child appears before parent).
    let err = mem
        .set_app_menu(vec![
            sample_action(2, 1, "ChildBeforeParent"),
            sample_submenu(1, 0, "ParentAfterChild"),
        ])
        .expect_err("forward parent reference must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // 5. Self-cycle rejected.
    let err = mem
        .set_app_menu(vec![sample_submenu(1, 1, "SelfCycle")])
        .expect_err("self-cycle must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // 6. Multi-node cycle (1 -> 2 -> 1) rejected.
    let err = mem
        .set_app_menu(vec![
            sample_submenu(1, 2, "CycleA"),
            sample_submenu(2, 1, "CycleB"),
        ])
        .expect_err("2-node cycle must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // 7. Non-submenu parent rejected (Action, Checkbox, Radio, Separator, Predefined).
    for kind in [
        MenuItemKind::Action,
        MenuItemKind::Separator,
        MenuItemKind::Checkbox,
        MenuItemKind::Radio,
        MenuItemKind::Predefined,
    ] {
        let parent = MenuItemSpec {
            kind,
            ..sample_action(1, 0, "NotASubmenu")
        };
        let err = mem
            .set_app_menu(vec![parent, sample_action(2, 1, "Child")])
            .expect_err("non-submenu parent must fail");
        assert!(matches!(err, ServiceError::InvalidArg(_)));
    }

    // 8. Exact MAX_MENU_DEPTH (16) passes; depth 17 fails.
    let mut depth16 = Vec::with_capacity(MAX_MENU_DEPTH);
    for d in 1..=(MAX_MENU_DEPTH as u32) {
        depth16.push(sample_submenu(d, d - 1, &format!("L{d}")));
    }
    mem.set_app_menu(depth16.clone())
        .expect("depth 16 must pass");

    let mut depth17 = depth16;
    depth17.push(sample_action(
        (MAX_MENU_DEPTH + 1) as u32,
        MAX_MENU_DEPTH as u32,
        "TooDeep",
    ));
    let err = mem.set_app_menu(depth17).expect_err("depth 17 must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // 9. Exact MAX_MENU_ITEMS (2048) passes; 2049 fails.
    let mut max_items = Vec::with_capacity(MAX_MENU_ITEMS);
    for i in 1..=(MAX_MENU_ITEMS as u32) {
        max_items.push(sample_action(i, 0, "Item"));
    }
    mem.set_app_menu(max_items.clone())
        .expect("2048 items must pass");

    max_items.push(sample_action((MAX_MENU_ITEMS + 1) as u32, 0, "Overflow"));
    let err = mem
        .set_app_menu(max_items)
        .expect_err("2049 items must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));
}

#[test]
fn adversarial_tray_and_context_validation_rejects_overflow_and_bad_inputs() {
    let mem = MemoryDesktopMenu::new();

    // u32::MAX RGBA dimension multiplication overflow.
    let err = mem
        .set_tray_icon(TrayIconSpec {
            icon_frames: vec![TrayIconFrame {
                width: u32::MAX,
                height: u32::MAX,
                scale_x100: 100,
                rgba: vec![0u8; 4],
            }],
            ..sample_tray(1)
        })
        .expect_err("u32 overflow dimensions must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // > MAX_TRAY_ICON_DIM (257x1) rejected.
    let err = mem
        .set_tray_icon(TrayIconSpec {
            icon_frames: vec![TrayIconFrame {
                width: MAX_TRAY_ICON_DIM + 1,
                height: 1,
                scale_x100: 100,
                rgba: vec![0u8; ((MAX_TRAY_ICON_DIM + 1) * 4) as usize],
            }],
            ..sample_tray(1)
        })
        .expect_err("257px width must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // Mismatched RGBA length rejected.
    let err = mem
        .set_tray_icon(TrayIconSpec {
            icon_frames: vec![TrayIconFrame {
                width: 4,
                height: 4,
                scale_x100: 100,
                rgba: vec![0u8; 63],
            }],
            ..sample_tray(1)
        })
        .expect_err("mismatched rgba len must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // Zero width/height frame rejected.
    let err = mem
        .set_tray_icon(TrayIconSpec {
            icon_frames: vec![TrayIconFrame {
                width: 0,
                height: 2,
                scale_x100: 100,
                rgba: Vec::new(),
            }],
            ..sample_tray(1)
        })
        .expect_err("zero frame width must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // Out-of-range non-zero scale_x100 rejected (< 50 or > 1000); 0 and 50..=1000 accepted.
    for bad_scale in [1u16, 49, 1001, u16::MAX] {
        let err = mem
            .set_tray_icon(TrayIconSpec {
                icon_frames: vec![TrayIconFrame {
                    width: 2,
                    height: 2,
                    scale_x100: bad_scale,
                    rgba: vec![0xFF; 16],
                }],
                ..sample_tray(1)
            })
            .expect_err("out-of-range non-zero scale_x100 must fail");
        assert!(matches!(err, ServiceError::InvalidArg(_)));
    }
    for ok_scale in [0u16, 50, 100, 200, 1000] {
        mem.set_tray_icon(TrayIconSpec {
            icon_frames: vec![TrayIconFrame {
                width: 2,
                height: 2,
                scale_x100: ok_scale,
                rgba: vec![0xFF; 16],
            }],
            ..sample_tray(1)
        })
        .expect("valid scale_x100 must succeed");
    }
    mem.remove_tray_icon(1).expect("cleanup");

    // > MAX_TRAY_ICON_FRAMES (5 frames) rejected.
    let err = mem
        .set_tray_icon(TrayIconSpec {
            icon_frames: (0..=MAX_TRAY_ICON_FRAMES)
                .map(|_| TrayIconFrame {
                    width: 2,
                    height: 2,
                    scale_x100: 100,
                    rgba: vec![0xFF; 16],
                })
                .collect(),
            ..sample_tray(1)
        })
        .expect_err(">4 frames must fail");
    assert!(matches!(err, ServiceError::InvalidArg(_)));

    // tray_id == 0 rejected on set, update, remove, and get_tray_anchor_rect.
    assert!(matches!(
        mem.set_tray_icon(sample_tray(0)),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        mem.update_tray_icon(TrayIconPatch {
            tray_id: 0,
            title: Some("X".to_owned()),
            tooltip: None,
            visible: None,
        }),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        mem.remove_tray_icon(0),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        mem.get_tray_anchor_rect(0),
        Err(ServiceError::InvalidArg(_))
    ));

    // ContextMenuRequest: request_id == 0 and NaN/Inf coords rejected.
    for (req_id, x, y) in [
        (0u64, 10.0f32, 20.0f32),
        (1, f32::NAN, 20.0),
        (2, 10.0, f32::INFINITY),
        (3, f32::NEG_INFINITY, 0.0),
    ] {
        let err = mem
            .show_context_menu(ContextMenuRequest {
                request_id: req_id,
                surface_id: 1,
                x,
                y,
                items: vec![sample_action(1, 0, "Copy")],
            })
            .expect_err("invalid context menu request must fail");
        assert!(matches!(err, ServiceError::InvalidArg(_)));
    }

    // MenuItemPatch: item_id == 0 rejected.
    assert!(matches!(
        mem.update_item(MenuItemPatch {
            item_id: 0,
            label: Some("X".to_owned()),
            enabled: None,
            checked: None,
        }),
        Err(ServiceError::InvalidArg(_))
    ));
}

#[test]
fn embedded_nul_rejected_across_all_menu_and_tray_strings() {
    let mem = MemoryDesktopMenu::new();

    assert!(matches!(
        mem.set_app_menu(vec![sample_action(1, 0, "File\0Evil")]),
        Err(ServiceError::InvalidArg(_))
    ));

    let mut bad_accel = sample_action(1, 0, "Save");
    bad_accel.accelerator = "CmdOrCtrl+S\0X".to_owned();
    assert!(matches!(
        mem.set_app_menu(vec![bad_accel]),
        Err(ServiceError::InvalidArg(_))
    ));

    mem.set_app_menu(vec![sample_action(1, 0, "Save")])
        .expect("valid item");
    assert!(matches!(
        mem.update_item(MenuItemPatch {
            item_id: 1,
            label: Some("Save\0As".to_owned()),
            enabled: None,
            checked: None,
        }),
        Err(ServiceError::InvalidArg(_))
    ));

    // Tray title, tooltip, accessible_label, and patch strings containing embedded NUL rejected.
    assert!(matches!(
        mem.set_tray_icon(TrayIconSpec {
            title: "Bad\0Title".to_owned(),
            ..sample_tray(1)
        }),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        mem.set_tray_icon(TrayIconSpec {
            tooltip: "Studio\0Tip".to_owned(),
            ..sample_tray(1)
        }),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        mem.set_tray_icon(TrayIconSpec {
            accessible_label: "A11y\0Bad".to_owned(),
            ..sample_tray(1)
        }),
        Err(ServiceError::InvalidArg(_))
    ));
    mem.set_tray_icon(sample_tray(1)).expect("valid tray");
    assert!(matches!(
        mem.update_tray_icon(TrayIconPatch {
            tray_id: 1,
            title: Some("A\0B".to_owned()),
            tooltip: None,
            visible: None,
        }),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        mem.update_tray_icon(TrayIconPatch {
            tray_id: 1,
            title: None,
            tooltip: Some("C\0D".to_owned()),
            visible: None,
        }),
        Err(ServiceError::InvalidArg(_))
    ));
}

#[test]
fn memory_backend_updates_all_colliding_item_ids_deterministically() {
    let mem = MemoryDesktopMenu::new();
    mem.set_app_menu(vec![sample_action(42, 0, "Shared")])
        .expect("app menu");
    mem.set_window_menu(1, vec![sample_action(42, 0, "Shared")])
        .expect("win 1");
    mem.set_window_menu(2, vec![sample_action(42, 0, "Shared")])
        .expect("win 2");
    mem.set_tray_icon(TrayIconSpec {
        menu_items: vec![sample_action(42, 0, "Shared")],
        ..sample_tray(7)
    })
    .expect("tray");

    mem.update_item(MenuItemPatch {
        item_id: 42,
        label: Some("Updated".to_owned()),
        enabled: Some(false),
        checked: None,
    })
    .expect("update_item patches all 4 colliding copies");

    assert_eq!(mem.app_menu()[0].label, "Updated");
    assert!(!mem.app_menu()[0].enabled);
    assert_eq!(mem.window_menu(1).expect("win 1")[0].label, "Updated");
    assert_eq!(mem.window_menu(2).expect("win 2")[0].label, "Updated");

    mem.set_window_menu(1, vec![sample_action(99, 0, "Other")])
        .expect("replace win 1");
    mem.update_item(MenuItemPatch {
        item_id: 42,
        label: Some("Second".to_owned()),
        enabled: Some(true),
        checked: None,
    })
    .expect("remaining colliding copies still indexed");
    assert_eq!(mem.app_menu()[0].label, "Second");
    assert_eq!(mem.window_menu(2).expect("win 2")[0].label, "Second");

    mem.set_app_menu(Vec::new()).expect("clear app");
    mem.set_window_menu(2, Vec::new()).expect("clear win 2");
    mem.remove_tray_icon(7).expect("remove tray");
    assert!(matches!(
        mem.update_item(MenuItemPatch {
            item_id: 42,
            label: Some("Gone".to_owned()),
            enabled: None,
            checked: None,
        }),
        Err(ServiceError::NotFound)
    ));
}

#[test]
fn accelerator_parse_format_and_match_across_platforms() {
    let acc = Accelerator::parse("CmdOrCtrl+Shift+P").expect("parse CmdOrCtrl+Shift+P");
    assert_eq!(acc.key, AcceleratorKey::Ascii(b'P'));
    assert!(acc.modifiers.contains(Modifiers::CMD_OR_CTRL));
    assert!(acc.modifiers.contains(Modifiers::SHIFT));

    assert_eq!(acc.format_for_platform(AcceleratorPlatform::MacOs), "⇧⌘P");
    assert_eq!(
        acc.format_for_platform(AcceleratorPlatform::Windows),
        "Ctrl+Shift+P"
    );
    assert_eq!(
        acc.format_for_platform(AcceleratorPlatform::Linux),
        "Ctrl+Shift+P"
    );

    assert!(acc.matches("p", false, true, false, true, AcceleratorPlatform::MacOs));
    assert!(!acc.matches("p", true, true, false, false, AcceleratorPlatform::MacOs));
    assert!(acc.matches("KeyP", true, true, false, false, AcceleratorPlatform::Windows));
    assert!(!acc.matches("p", false, true, false, true, AcceleratorPlatform::Linux));

    let alt_f4 = Accelerator::parse("Alt+F4").expect("Alt+F4");
    assert_eq!(alt_f4.key, AcceleratorKey::Function(4));
    assert_eq!(alt_f4.format_for_platform(AcceleratorPlatform::Windows), "Alt+F4");
    assert_eq!(alt_f4.format_for_platform(AcceleratorPlatform::MacOs), "⌥F4");

    let zoom_in = Accelerator::parse("CmdOrCtrl++").expect("CmdOrCtrl++");
    assert_eq!(zoom_in.key, AcceleratorKey::Ascii(b'+'));
    assert_eq!(zoom_in.format_for_platform(AcceleratorPlatform::MacOs), "⌘+");
    assert_eq!(
        zoom_in.format_for_platform(AcceleratorPlatform::Linux),
        "Ctrl++"
    );

    assert!(Accelerator::parse("").is_none());
    assert!(Accelerator::parse("Ctrl+Ctrl+S").is_none());
    assert!(Accelerator::parse("BogusMod+S").is_none());
    assert!(Accelerator::parse("CmdOrCtrl+").is_none());
    assert!(Accelerator::parse("F25").is_none());
}

struct GenAdapter(Arc<MemoryDesktopMenu>);

impl GeneratedDesktopMenuBackend for GenAdapter {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, NvModStatus> {
        self.0.capabilities().map_err(NvModStatus::from)
    }
    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus> {
        self.0.set_app_menu(items).map_err(NvModStatus::from)
    }
    fn set_window_menu(&self, surface_id: u32, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus> {
        self.0
            .set_window_menu(surface_id, items)
            .map_err(NvModStatus::from)
    }
    fn update_item(&self, patch: MenuItemPatch) -> Result<(), NvModStatus> {
        self.0.update_item(patch).map_err(NvModStatus::from)
    }
    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), NvModStatus> {
        self.0.show_context_menu(req).map_err(NvModStatus::from)
    }
    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), NvModStatus> {
        self.0.set_tray_icon(spec).map_err(NvModStatus::from)
    }
    fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), NvModStatus> {
        self.0.update_tray_icon(patch).map_err(NvModStatus::from)
    }
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), NvModStatus> {
        self.0.remove_tray_icon(tray_id).map_err(NvModStatus::from)
    }
    fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, NvModStatus> {
        self.0
            .get_tray_anchor_rect(tray_id)
            .map_err(NvModStatus::from)
    }
}

struct WireLoopback(GenAdapter);

impl ByteTransport for WireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_DESKTOP_MENU_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_desktop_menu_wire(&self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn direct_c_abi_service_slots_wire_roundtrip_surface_token_events_and_fuzz() {
    let mem = Arc::new(MemoryDesktopMenu::new());
    let tree = MenuBuilder::new()
        .submenu(1, "File", |m| {
            m.action(10, "New Task", "CmdOrCtrl+N")
                .separator(11)
                .checkbox(12, "Studio Panel", "CmdOrCtrl+Shift+S", true)
                .radio(13, "Dark", "", 1, true)
                .radio(14, "Light", "", 1, false)
                .predefined(15, PredefinedMenuRole::Quit)
        })
        .build()
        .expect("valid menu tree");

    // 1. ServiceSlots single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn DesktopMenuBackend>(mem.clone())
        .build();
    let svc = slots
        .get::<dyn DesktopMenuBackend>()
        .expect("desktop-menu slot");
    let caps = svc.capabilities().expect("capabilities");
    assert!(
        caps.has_app_menu_bar
            && caps.has_native_context_menu
            && caps.has_system_tray
            && caps.has_tray_title
            && caps.has_tray_anchor_rect
            && caps.has_tray_split_clicks
    );
    svc.set_app_menu(tree.items().to_vec()).expect("set_app_menu");

    // 2. Direct C-ABI client round-trip (including exact SurfaceToken forwarding on show_context_menu).
    let caller_surface = SurfaceToken::new(SurfaceId::new(9, 0), 3);
    let owned_ops = box_desktop_menu_backend_host_ops(mem.clone());
    let direct = DirectDesktopMenuClient::from_owned_ops(&owned_ops, caller_surface)
        .expect("valid host ops");
    assert_eq!(direct.capabilities().expect("direct caps"), caps);
    direct
        .update_item(MenuItemPatch {
            item_id: 12,
            label: Some("Hide Studio".to_owned()),
            enabled: Some(false),
            checked: Some(false),
        })
        .expect("update_item");
    let updated = mem
        .app_menu()
        .into_iter()
        .find(|i| i.id == 12)
        .expect("item 12 present");
    assert_eq!(updated.label, "Hide Studio");
    assert!(!updated.enabled);
    assert!(!updated.checked);

    assert_eq!(
        direct.update_item(MenuItemPatch {
            item_id: 9999,
            label: None,
            enabled: Some(true),
            checked: None,
        }),
        Err(NvModStatus::NotFound)
    );

    direct
        .set_window_menu(42, tree.items().to_vec())
        .expect("set_window_menu");
    assert_eq!(mem.window_menu(42).expect("win 42").len(), tree.len());

    direct
        .show_context_menu(ContextMenuRequest {
            request_id: 77,
            surface_id: 42,
            x: 120.5,
            y: 88.25,
            items: vec![sample_action(200, 0, "Inspect")],
        })
        .expect("show_context_menu");
    assert_eq!(mem.context_requests().len(), 1);
    assert_eq!(
        mem.last_context_surface(),
        Some(caller_surface),
        "box_desktop_menu_backend_host_ops must forward caller SurfaceToken to backend"
    );

    // Multi-frame tray icon + O(1) update_tray_icon + get_tray_anchor_rect (Some / None / NotFound).
    direct
        .set_tray_icon(TrayIconSpec {
            tray_id: 5,
            title: "42%".to_owned(),
            tooltip: "Aether Studio".to_owned(),
            accessible_label: "Aether Studio Status".to_owned(),
            icon_frames: vec![
                TrayIconFrame {
                    width: 2,
                    height: 2,
                    scale_x100: 100,
                    rgba: vec![0xFF; 16],
                },
                TrayIconFrame {
                    width: 4,
                    height: 4,
                    scale_x100: 200,
                    rgba: vec![0xAA; 64],
                },
            ],
            is_template: true,
            visible: true,
            menu_on_left_click: false,
            menu_items: vec![sample_action(300, 0, "Open Studio")],
        })
        .expect("set_tray_icon");
    assert_eq!(mem.tray_count(), 1);
    assert!(
        direct.get_tray_anchor_rect(5).expect("default visible anchor").is_some(),
        "visible tray has a default anchor rect in MemoryDesktopMenu"
    );

    let anchor = TrayAnchorRect {
        x: 1200.0,
        y: 0.0,
        width: 28.0,
        height: 24.0,
        scale_factor: 2.0,
        display_id: 7,
        bar_edge: BarEdge::Top,
        is_exact: true,
        reserved0: 0,
        reserved1: 0,
    };
    mem.set_tray_anchor_rect(5, anchor);
    assert_eq!(direct.get_tray_anchor_rect(5), Ok(Some(anchor)));

    direct
        .update_tray_icon(TrayIconPatch {
            tray_id: 5,
            title: Some("99%".to_owned()),
            tooltip: Some("Updated Tip".to_owned()),
            visible: Some(false),
        })
        .expect("update_tray_icon");
    let patched = mem.tray_icon(5).expect("tray 5 present");
    assert_eq!(patched.title, "99%");
    assert_eq!(patched.tooltip, "Updated Tip");
    assert!(!patched.visible);
    assert_eq!(
        direct.get_tray_anchor_rect(5),
        Ok(None),
        "hidden tray must return Ok(None)"
    );
    assert_eq!(
        direct.update_tray_icon(TrayIconPatch {
            tray_id: 99,
            title: None,
            tooltip: None,
            visible: Some(true),
        }),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(direct.get_tray_anchor_rect(99), Err(NvModStatus::NotFound));

    direct.remove_tray_icon(5).expect("remove_tray_icon");
    assert_eq!(mem.tray_count(), 0);
    assert_eq!(direct.remove_tray_icon(5), Err(NvModStatus::NotFound));

    // 3. Wire ByteTransport loopback.
    let wire = WireDesktopMenuClient::new(WireLoopback(GenAdapter(mem.clone())));
    assert_eq!(wire.capabilities().expect("wire caps"), caps);
    wire.set_app_menu(tree.items().to_vec())
        .expect("wire set_app_menu");

    // 4. Event emit & decode round-trips (including MiddleClick, 28B TrayAnchorRect & TrayAvailabilityChanged).
    let captured: Arc<Mutex<Vec<DesktopMenuEvent>>> = Arc::new(Mutex::new(Vec::new()));
    unsafe extern "C" fn capture_event(
        ctx: *mut core::ffi::c_void,
        _target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        assert_eq!(service_id, NV_MOD_DESKTOP_MENU_SERVICE_ID);
        // SAFETY: `ctx` is an `&Mutex<Vec<DesktopMenuEvent>>` kept alive for the test scope.
        let list = unsafe { &*(ctx as *const Mutex<Vec<DesktopMenuEvent>>) };
        let slice = if len == 0 {
            &[]
        } else {
            // SAFETY: `(ptr, len)` is valid for the duration of `emit_fn`.
            unsafe { core::slice::from_raw_parts(ptr, len) }
        };
        let decoded = DesktopMenuEvent::read_direct(event_id, slice).expect("valid event payload");
        list.lock().unwrap_or_else(|e| e.into_inner()).push(decoded);
        NvModStatus::Ok.as_i32()
    }
    let sink = NvDirectEventSink {
        sink_ctx: Arc::as_ptr(&captured) as *mut core::ffi::c_void,
        emit_fn: Some(capture_event),
    };
    assert_eq!(
        mem.simulate_menu_action(sink, SurfaceToken::NULL, MenuEventSource::AppMenuBar, 42, 10),
        NvModStatus::Ok
    );
    assert_eq!(
        mem.simulate_context_menu_closed(sink, SurfaceToken::NULL, 77),
        NvModStatus::Ok
    );
    assert_eq!(
        mem.simulate_tray_activated(
            sink,
            SurfaceToken::NULL,
            5,
            TrayTrigger::MiddleClick,
            anchor,
        ),
        NvModStatus::Ok
    );
    assert_eq!(
        mem.simulate_tray_availability_changed(sink, SurfaceToken::NULL, true),
        NvModStatus::Ok
    );
    let got = captured.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(
        got,
        vec![
            DesktopMenuEvent::MenuAction {
                source: MenuEventSource::AppMenuBar,
                surface_id: 42,
                item_id: 10,
            },
            DesktopMenuEvent::ContextMenuClosed { request_id: 77 },
            DesktopMenuEvent::TrayActivated {
                tray_id: 5,
                trigger: TrayTrigger::MiddleClick,
                anchor,
            },
            DesktopMenuEvent::TrayAvailabilityChanged { available: true },
        ]
    );
    assert!(DesktopMenuEvent::read_direct(EVENT_MENU_ACTION, &[0xFF]).is_none());
    assert!(DesktopMenuEvent::read_direct(EVENT_CONTEXT_MENU_CLOSED, &[1, 2]).is_none());
    assert!(DesktopMenuEvent::read_direct(EVENT_TRAY_ACTIVATED, &[]).is_none());
    assert!(DesktopMenuEvent::read_direct(EVENT_TRAY_AVAILABILITY_CHANGED, &[]).is_none());
    assert!(DesktopMenuEvent::read_direct(999, &[]).is_none());

    // 5. Wire decoder fuzzing (never panics on arbitrary bytes).
    let adapter = GenAdapter(mem);
    let mut seed: u64 = 0xD35C_70B0_5EED_0017;
    let mut next_u8 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..256 {
        let len = i % 40;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        for method in [
            METHOD_CAPABILITIES,
            METHOD_SET_APP_MENU,
            METHOD_SET_WINDOW_MENU,
            METHOD_UPDATE_ITEM,
            METHOD_SHOW_CONTEXT_MENU,
            METHOD_SET_TRAY_ICON,
            METHOD_UPDATE_TRAY_ICON,
            METHOD_REMOVE_TRAY_ICON,
            METHOD_GET_TRAY_ANCHOR_RECT,
            99,
        ] {
            let _ = dispatch_desktop_menu_wire(&adapter, method, &buf, |_| {});
        }
    }
}
