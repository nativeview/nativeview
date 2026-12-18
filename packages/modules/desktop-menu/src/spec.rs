#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "desktop_menu")]
pub mod ffi {
    /// Kind of an entry in a flat parent-indexed desktop menu table.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum MenuItemKind {
        /// A clickable item that fires `menu_action` when chosen, e.g. `Save`.
        Action = 1,
        /// An item that opens a nested menu; other items name it in `parent_id`.
        Submenu = 2,
        /// A horizontal divider line between groups of items; has no action.
        Separator = 3,
        /// An item that shows a check mark controlled by `checked`, e.g. `Show Sidebar`.
        Checkbox = 4,
        /// An item that is one choice of a group, identified by `radio_group`.
        Radio = 5,
        /// A standard OS item chosen by `role`, e.g. `Quit`.
        Predefined = 6,
    }

    /// Standard OS menu role mapped onto native platform actions (e.g. AppKit selectors).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PredefinedMenuRole {
        /// No standard role; the item uses its own `label`. Use for every non-`Predefined` item.
        None = 0,
        /// The "About <app>" item.
        About = 1,
        /// Hides the application (macOS "Hide <app>").
        Hide = 2,
        /// Hides all other applications.
        HideOthers = 3,
        /// Shows all hidden applications.
        ShowAll = 4,
        /// Quits the application.
        Quit = 5,
        /// Undoes the last edit in the focused text field.
        Undo = 6,
        /// Redoes the last undone edit.
        Redo = 7,
        /// Cuts the current selection to the clipboard.
        Cut = 8,
        /// Copies the current selection to the clipboard.
        Copy = 9,
        /// Pastes the clipboard contents.
        Paste = 10,
        /// Selects all content in the focused field.
        SelectAll = 11,
        /// Minimizes the focused window.
        Minimize = 12,
        /// Zooms (maximizes or restores) the focused window.
        Zoom = 13,
        /// Toggles full-screen mode for the focused window.
        FullScreen = 14,
        /// Closes the focused window.
        CloseWindow = 15,
    }

    /// Originating menu surface for a `menu_action` event.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum MenuEventSource {
        /// The application-wide menu bar set with `set_app_menu`.
        AppMenuBar = 1,
        /// A per-window menu bar set with `set_window_menu`.
        WindowMenuBar = 2,
        /// A popup menu opened with `show_context_menu`.
        ContextMenu = 3,
        /// The menu of a tray / status icon.
        TrayMenu = 4,
    }

    /// User gesture triggering a `tray_activated` event.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum TrayTrigger {
        /// Single click with the primary (left) button.
        LeftClick = 1,
        /// Double click on the icon.
        DoubleClick = 2,
        /// Click with the secondary (right) button.
        RightClick = 3,
        /// Click with the middle button.
        MiddleClick = 4,
    }

    /// Screen edge hosting the OS menu bar / taskbar / panel where a status item lives.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum BarEdge {
        /// The edge could not be determined.
        Unknown = 0,
        /// The bar is at the top of the screen, e.g. the macOS menu bar.
        Top = 1,
        /// The bar is at the bottom of the screen, e.g. a Windows taskbar.
        Bottom = 2,
        /// The bar is at the left edge of the screen.
        Left = 3,
        /// The bar is at the right edge of the screen.
        Right = 4,
    }

    /// Which desktop menu and tray features the current host supports.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct DesktopMenuCapabilities {
        #[offset(0)]
        /// `true` if `set_app_menu` is supported, e.g. `true` on macOS.
        pub has_app_menu_bar: bool,
        #[offset(1)]
        /// `true` if `set_window_menu` is supported, e.g. `true` on Windows.
        pub has_window_menu_bar: bool,
        #[offset(2)]
        /// `true` if `show_context_menu` shows a native popup menu.
        pub has_native_context_menu: bool,
        #[offset(3)]
        /// `true` if tray / status icons can be shown, e.g. `true` on macOS.
        pub has_system_tray: bool,
        #[offset(4)]
        /// `true` if a tray icon can show `title` text next to it.
        pub has_tray_title: bool,
        #[offset(5)]
        /// `true` if `get_tray_anchor_rect` can return a position.
        pub has_tray_anchor_rect: bool,
        #[offset(6)]
        /// `true` if left and right clicks on the tray icon are reported separately.
        pub has_tray_split_clicks: bool,
        #[offset(7)]
        /// Reserved; always `0`.
        pub reserved: u8,
    }

    /// Screen rectangle of a tray icon, in logical coordinates measured from the top-left.
    /// `is_exact` is `false` on Wayland.
    #[repr(C)]
    #[nv_hybrid_struct(size = 28)]
    pub struct TrayAnchorRect {
        #[offset(0)]
        /// Left edge in logical screen coordinates, e.g. `1200.0`.
        pub x: f32,
        #[offset(4)]
        /// Top edge in logical screen coordinates, e.g. `0.0`.
        pub y: f32,
        #[offset(8)]
        /// Width in logical pixels, e.g. `22.0`.
        pub width: f32,
        #[offset(12)]
        /// Height in logical pixels, e.g. `24.0`.
        pub height: f32,
        #[offset(16)]
        /// Display scale factor, e.g. `2.0` on a Retina display.
        pub scale_factor: f32,
        #[offset(20)]
        /// Identifier of the display that holds the icon, e.g. `1`.
        pub display_id: u32,
        #[offset(24)]
        /// Screen edge where the bar holding the icon sits, e.g. `BarEdge::Top`.
        pub bar_edge: BarEdge,
        #[offset(25)]
        /// `false` if the position is only approximate, as on Wayland.
        pub is_exact: bool,
        #[offset(26)]
        /// Reserved; always `0`.
        pub reserved0: u8,
        #[offset(27)]
        /// Reserved; always `0`.
        pub reserved1: u8,
    }

    /// Flat parent-indexed menu item (`parent_id == 0` attaches to menu root).
    #[nv_hybrid_struct]
    pub struct MenuItemSpec {
        /// Unique item id, never `0`, reported in `menu_action`, e.g. `101`.
        pub id: u32,
        /// Id of the containing `Submenu`, which must come earlier in the list; `0` = top level.
        pub parent_id: u32,
        /// What sort of item this is, e.g. `MenuItemKind::Action`.
        pub kind: MenuItemKind,
        /// Standard OS behavior for `Predefined` items; `PredefinedMenuRole::None` otherwise.
        pub role: PredefinedMenuRole,
        /// Text shown in the menu, e.g. `"Save"`; must not contain NUL characters.
        pub label: String,
        /// Portable accelerator syntax (`"CmdOrCtrl+S"`, `"Alt+F4"`); empty = none.
        pub accelerator: String,
        /// `false` shows the item greyed out and not clickable.
        pub enabled: bool,
        /// For `Checkbox` and `Radio` items, `true` shows the item as selected.
        pub checked: bool,
        /// Group number for `Radio` items; items with the same value are mutually exclusive.
        /// `0` for other kinds, e.g. `1`.
        pub radio_group: u16,
    }

    /// Changes label, enabled or checked state of a live menu item; omitted fields keep their current value.
    #[nv_hybrid_struct]
    pub struct MenuItemPatch {
        /// Id of the existing item to change, never `0`, e.g. `101`.
        pub item_id: u32,
        /// New label; omit (null/absent) to keep the current one.
        pub label: Option<String>,
        /// New enabled state; omit (null/absent) to keep the current one.
        pub enabled: Option<bool>,
        /// New checked state; omit (null/absent) to keep the current one.
        pub checked: Option<bool>,
    }

    /// Request to show a native popup menu at a position in logical surface coordinates.
    #[nv_hybrid_struct]
    pub struct ContextMenuRequest {
        /// Caller-chosen id, never `0`, echoed by `context_menu_closed`, e.g. `7`.
        pub request_id: u64,
        /// Target surface ID (`0` = anchor at current pointer / active status window).
        pub surface_id: u32,
        /// Horizontal popup position in logical surface coordinates, e.g. `120.0`.
        pub x: f32,
        /// Vertical popup position in logical surface coordinates, e.g. `48.0`.
        pub y: f32,
        /// Menu content to show; same rules as `set_app_menu`.
        pub items: Vec<MenuItemSpec>,
    }

    /// One rasterized icon representation (up to 4 frames per status item, <= 256x256 RGBA8 each).
    #[nv_hybrid_struct]
    pub struct TrayIconFrame {
        /// Width in pixels, `1..=256`, e.g. `32`.
        pub width: u32,
        /// Height in pixels, `1..=256`, e.g. `32`.
        pub height: u32,
        /// Display scale * 100, e.g. `100` = 1x or `200` = 2x Retina; `50..=1000`, or `0` for 1x.
        pub scale_x100: u16,
        /// Pixel data, 4 bytes (R, G, B, A) per pixel; length is `width * height * 4`.
        pub rgba: Vec<u8>,
    }

    /// System tray / menu-bar status item descriptor.
    #[nv_hybrid_struct]
    pub struct TrayIconSpec {
        /// Caller-chosen tray icon id, never `0`, e.g. `1`.
        pub tray_id: u32,
        /// Short text next to the icon, e.g. `"3"`; empty = none.
        pub title: String,
        /// Hover text, e.g. `"Mail: 3 unread"`; empty = none.
        pub tooltip: String,
        /// Text for screen readers, e.g. `"Mail"`.
        pub accessible_label: String,
        /// Icon images at different scales, at most `4`.
        pub icon_frames: Vec<TrayIconFrame>,
        /// Monochrome template mask (adapts to light/dark/vibrancy bars on macOS).
        pub is_template: bool,
        /// `false` hides the icon without removing it.
        pub visible: bool,
        /// `false`: left-click emits `tray_activated`, right-click opens `menu_items`.
        /// `true`: left-click opens `menu_items` directly.
        pub menu_on_left_click: bool,
        /// Items of the tray menu; empty = no menu.
        pub menu_items: Vec<MenuItemSpec>,
    }

    /// Changes the title, tooltip or visibility of a live tray icon; omitted fields keep their current value.
    #[nv_hybrid_struct]
    pub struct TrayIconPatch {
        /// Id of the tray icon to change, e.g. `1`.
        pub tray_id: u32,
        /// New title text; omit (null/absent) to keep the current one.
        pub title: Option<String>,
        /// New tooltip; omit (null/absent) to keep the current one.
        pub tooltip: Option<String>,
        /// New visibility; omit (null/absent) to keep the current one.
        pub visible: Option<bool>,
    }

    /// Native desktop menu bar, context menu, and system tray capability.
    #[nv_hybrid_module(
        name = "DesktopMenu",
        binding = "direct",
        impl = "host"
    )]
    pub trait DesktopMenuSpec {
        /// Returns which menu and tray features this host supports.
        fn capabilities(&self) -> Result<DesktopMenuCapabilities, NvModStatus>;
        /// Replaces the global application menu bar (macOS menu bar / app-scoped menu).
        fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus>;
        /// Replaces the per-window menu bar for `surface_id` (Win32 / GTK4 / Qt 6).
        fn set_window_menu(&self, surface_id: u32, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus>;
        /// Changes label, enabled or checked state of the item with `patch.item_id`.
        fn update_item(&self, patch: MenuItemPatch) -> Result<(), NvModStatus>;
        /// Displays a non-blocking native popup context menu at `(req.x, req.y)`.
        fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), NvModStatus>;
        /// Creates or updates a system tray / status bar icon and its optional menu.
        fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), NvModStatus>;
        /// Changes title, tooltip or visibility of the tray icon `patch.tray_id`.
        fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), NvModStatus>;
        /// Removes a previously created system tray / status bar icon.
        fn remove_tray_icon(&self, tray_id: u32) -> Result<(), NvModStatus>;
        /// Returns the live top-left logical screen anchor rect for `tray_id`, if available.
        fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, NvModStatus>;

        /// Fired when the user chooses an item in an app, window, context or tray menu.
        #[event]
        fn menu_action(&self, source: MenuEventSource, surface_id: u32, item_id: u32);
        /// Fired when a native context menu closes (either after selection or dismissal).
        #[event]
        fn context_menu_closed(&self, request_id: u64);
        /// Fired when the user clicks or double-clicks a system tray / status bar icon.
        #[event]
        fn tray_activated(&self, tray_id: u32, trigger: TrayTrigger, anchor: TrayAnchorRect);
        /// Fired when tray support appears or disappears at runtime (Linux).
        #[event(retained)]
        fn tray_availability_changed(&self, available: bool);
    }
}
pub use ffi::*;
