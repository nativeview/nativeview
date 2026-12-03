#[nve_hybrid_macros::nve_hybrid_spec(namespace = "desktop_menu")]
pub mod ffi {
    /// Kind of an entry in a flat parent-indexed desktop menu table.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum MenuItemKind {
        Action = 1,
        Submenu = 2,
        Separator = 3,
        Checkbox = 4,
        Radio = 5,
        Predefined = 6,
    }

    /// Standard OS menu role mapped onto native platform actions (e.g. AppKit selectors).
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum PredefinedMenuRole {
        None = 0,
        About = 1,
        Hide = 2,
        HideOthers = 3,
        ShowAll = 4,
        Quit = 5,
        Undo = 6,
        Redo = 7,
        Cut = 8,
        Copy = 9,
        Paste = 10,
        SelectAll = 11,
        Minimize = 12,
        Zoom = 13,
        FullScreen = 14,
        CloseWindow = 15,
    }

    /// Originating menu surface for a `menu_action` event.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum MenuEventSource {
        AppMenuBar = 1,
        WindowMenuBar = 2,
        ContextMenu = 3,
        TrayMenu = 4,
    }

    /// User gesture triggering a `tray_activated` event.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum TrayTrigger {
        LeftClick = 1,
        DoubleClick = 2,
        RightClick = 3,
        MiddleClick = 4,
    }

    /// Screen edge hosting the OS menu bar / taskbar / panel where a status item lives.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum BarEdge {
        Unknown = 0,
        Top = 1,
        Bottom = 2,
        Left = 3,
        Right = 4,
    }

    /// 8-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nve_hybrid_struct(size = 8)]
    pub struct DesktopMenuCapabilities {
        #[offset(0)]
        pub has_app_menu_bar: bool,
        #[offset(1)]
        pub has_window_menu_bar: bool,
        #[offset(2)]
        pub has_native_context_menu: bool,
        #[offset(3)]
        pub has_system_tray: bool,
        #[offset(4)]
        pub has_tray_title: bool,
        #[offset(5)]
        pub has_tray_anchor_rect: bool,
        #[offset(6)]
        pub has_tray_split_clicks: bool,
        #[offset(7)]
        pub reserved: u8,
    }

    /// 28-byte POD anchor rect in top-left logical screen coordinates (`is_exact == false` on Wayland).
    #[repr(C)]
    #[nve_hybrid_struct(size = 28)]
    pub struct TrayAnchorRect {
        #[offset(0)]
        pub x: f32,
        #[offset(4)]
        pub y: f32,
        #[offset(8)]
        pub width: f32,
        #[offset(12)]
        pub height: f32,
        #[offset(16)]
        pub scale_factor: f32,
        #[offset(20)]
        pub display_id: u32,
        #[offset(24)]
        pub bar_edge: BarEdge,
        #[offset(25)]
        pub is_exact: bool,
        #[offset(26)]
        pub reserved0: u8,
        #[offset(27)]
        pub reserved1: u8,
    }

    /// Flat parent-indexed menu item (`parent_id == 0` attaches to menu root).
    #[nve_hybrid_struct]
    pub struct MenuItemSpec {
        pub id: u32,
        pub parent_id: u32,
        pub kind: MenuItemKind,
        pub role: PredefinedMenuRole,
        pub label: String,
        /// Portable accelerator syntax (`"CmdOrCtrl+S"`, `"Alt+F4"`); empty = none.
        pub accelerator: String,
        pub enabled: bool,
        pub checked: bool,
        pub radio_group: u16,
    }

    /// O(1) incremental patch to a live menu item without rebuilding the full OS menu.
    #[nve_hybrid_struct]
    pub struct MenuItemPatch {
        pub item_id: u32,
        pub label: Option<String>,
        pub enabled: Option<bool>,
        pub checked: Option<bool>,
    }

    /// Non-blocking native context menu popup request positioned in logical surface coordinates.
    #[nve_hybrid_struct]
    pub struct ContextMenuRequest {
        pub request_id: u64,
        /// Target surface ID (`0` = anchor at current pointer / active status window).
        pub surface_id: u32,
        pub x: f32,
        pub y: f32,
        pub items: Vec<MenuItemSpec>,
    }

    /// One rasterized icon representation (up to 4 frames per status item, <= 256x256 RGBA8 each).
    #[nve_hybrid_struct]
    pub struct TrayIconFrame {
        pub width: u32,
        pub height: u32,
        /// Display scale * 100 (e.g. `100` = 1x, `200` = 2x Retina; `0` = auto).
        pub scale_x100: u16,
        pub rgba: Vec<u8>,
    }

    /// System tray / menu-bar status item descriptor.
    #[nve_hybrid_struct]
    pub struct TrayIconSpec {
        pub tray_id: u32,
        /// Optional short live text next to the icon (macOS `button.title`, Linux `X-Ayatana-Label`).
        pub title: String,
        pub tooltip: String,
        pub accessible_label: String,
        pub icon_frames: Vec<TrayIconFrame>,
        /// Monochrome template mask (adapts to light/dark/vibrancy bars on macOS).
        pub is_template: bool,
        pub visible: bool,
        /// `false` (default for flyout apps): left-click emits `tray_activated`, right-click opens `menu_items`.
        /// `true`: left-click opens `menu_items` directly as a classic menu-only status item.
        pub menu_on_left_click: bool,
        pub menu_items: Vec<MenuItemSpec>,
    }

    /// Fast O(1) incremental patch for live tray text / tooltip / visibility without rebuilding menus.
    #[nve_hybrid_struct]
    pub struct TrayIconPatch {
        pub tray_id: u32,
        pub title: Option<String>,
        pub tooltip: Option<String>,
        pub visible: Option<bool>,
    }

    /// Native desktop menu bar, context menu, and system tray capability (`interface_id = 0x0017`).
    #[nve_hybrid_module(
        name = "DesktopMenu",
        binding = "direct",
        impl = "host",
        interface_id = 0x0017
    )]
    pub trait DesktopMenuSpec {
        /// Returns the host's native desktop menu / tray capability flags (8-byte POD, 0-alloc).
        fn capabilities(&self) -> Result<DesktopMenuCapabilities, NveModStatus>;
        /// Replaces the global application menu bar (macOS menu bar / app-scoped menu).
        fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), NveModStatus>;
        /// Replaces the per-window menu bar for `surface_id` (Win32 / GTK4 / Qt 6).
        fn set_window_menu(&self, surface_id: u32, items: Vec<MenuItemSpec>) -> Result<(), NveModStatus>;
        /// Patches label / enabled / checked state of an existing live menu item in O(1).
        fn update_item(&self, patch: MenuItemPatch) -> Result<(), NveModStatus>;
        /// Displays a non-blocking native popup context menu at `(req.x, req.y)`.
        fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), NveModStatus>;
        /// Creates or updates a system tray / status bar icon and its optional menu.
        fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), NveModStatus>;
        /// Patches live tray title / tooltip / visibility in O(1) without rebuilding menus.
        fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), NveModStatus>;
        /// Removes a previously created system tray / status bar icon.
        fn remove_tray_icon(&self, tray_id: u32) -> Result<(), NveModStatus>;
        /// Returns the live top-left logical screen anchor rect for `tray_id`, if available.
        fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, NveModStatus>;

        /// Fired when the user activates an item in an app menu, window menu, context menu, or tray menu.
        #[event]
        fn menu_action(&self, source: MenuEventSource, surface_id: u32, item_id: u32);
        /// Fired when a native context menu closes (either after selection or dismissal).
        #[event]
        fn context_menu_closed(&self, request_id: u64);
        /// Fired when the user clicks or double-clicks a system tray / status bar icon.
        #[event]
        fn tray_activated(&self, tray_id: u32, trigger: TrayTrigger, anchor: TrayAnchorRect);
        /// Dynamic tray availability (tracks Linux `StatusNotifierWatcher` appearance/vanishing).
        #[event(retained)]
        fn tray_availability_changed(&self, available: bool);
    }
}
pub use ffi::*;
