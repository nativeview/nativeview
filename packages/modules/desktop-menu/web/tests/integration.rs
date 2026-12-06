use std::sync::Arc;

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_desktop_menu::spec::DesktopMenuBackend as _;
use nativeview_desktop_menu::{
    box_desktop_menu_backend_host_ops, ContextMenuRequest, DesktopMenuBackend,
    DesktopMenuCapabilities, DirectDesktopMenuClient, MenuBuilder, MenuItemPatch, TrayIconPatch,
    TrayIconSpec,
};
use nativeview_desktop_menu_web::{AcceleratorPlatform, WebDesktopMenu};
use nativeview_host_services::ServiceError;

#[test]
fn web_desktop_menu_honestly_reports_all_false_and_validates_ingress() {
    let web = Arc::new(WebDesktopMenu::new());
    let expected = DesktopMenuCapabilities {
        has_app_menu_bar: false,
        has_window_menu_bar: false,
        has_native_context_menu: false,
        has_system_tray: false,
        has_tray_title: false,
        has_tray_anchor_rect: false,
        has_tray_split_clicks: false,
        reserved: 0,
    };
    assert_eq!(web.capabilities().expect("web caps"), expected);

    // Direct C-ABI round-trip returns all-false capabilities and Unsupported on valid mutations.
    let owned_ops = box_desktop_menu_backend_host_ops(web.clone());
    let direct = DirectDesktopMenuClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(direct.capabilities().expect("direct web caps"), expected);

    let valid_items = MenuBuilder::new()
        .action(1, "Copy", "CmdOrCtrl+C")
        .build_items()
        .expect("valid");
    assert_eq!(
        direct.set_app_menu(valid_items.clone()),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        direct.set_window_menu(1, valid_items.clone()),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        direct.update_item(MenuItemPatch {
            item_id: 1,
            label: Some("X".to_owned()),
            enabled: None,
            checked: None,
        }),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        direct.show_context_menu(ContextMenuRequest {
            request_id: 1,
            surface_id: 1,
            x: 10.0,
            y: 20.0,
            items: valid_items,
        }),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        direct.set_tray_icon(TrayIconSpec {
            tray_id: 1,
            title: String::new(),
            tooltip: "Web".to_owned(),
            accessible_label: "Web".to_owned(),
            icon_frames: Vec::new(),
            is_template: false,
            visible: true,
            menu_on_left_click: false,
            menu_items: Vec::new(),
        }),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        direct.update_tray_icon(TrayIconPatch {
            tray_id: 1,
            title: Some("T".to_owned()),
            tooltip: None,
            visible: Some(false),
        }),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(direct.remove_tray_icon(1), Err(NvModStatus::Unsupported));
    assert_eq!(
        direct.get_tray_anchor_rect(1),
        Err(NvModStatus::Unsupported)
    );

    // Malformed ingress still returns InvalidArg rather than Unsupported.
    assert!(matches!(
        web.remove_tray_icon(0),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        web.get_tray_anchor_rect(0),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        web.update_tray_icon(TrayIconPatch {
            tray_id: 0,
            title: None,
            tooltip: None,
            visible: None,
        }),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        web.update_item(MenuItemPatch {
            item_id: 0,
            label: None,
            enabled: None,
            checked: None,
        }),
        Err(ServiceError::InvalidArg(_))
    ));

    // Re-exported portable shortcut matcher works for Web fallback menus.
    assert!(WebDesktopMenu::matches_shortcut(
        "CmdOrCtrl+K",
        "k",
        false,
        false,
        false,
        true,
        true,
    ));
    assert!(WebDesktopMenu::matches_shortcut(
        "CmdOrCtrl+K",
        "k",
        true,
        false,
        false,
        false,
        false,
    ));
    assert_eq!(
        WebDesktopMenu::platform_for_user_agent(true),
        AcceleratorPlatform::MacOs
    );
}
