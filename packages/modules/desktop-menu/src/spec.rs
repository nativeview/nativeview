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
    }

    /// 4-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nve_hybrid_struct(size = 4)]
    pub struct DesktopMenuCapabilities {
        #[offset(0)]
        pub has_app_menu_bar: bool,
        #[offset(1)]
        pub has_window_menu_bar: bool,
        #[offset(2)]
        pub has_native_context_menu: bool,
        #[offset(3)]
        pub has_system_tray: bool,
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
        pub window_id: u64,
        pub x: f32,
        pub y: f32,
        pub items: Vec<MenuItemSpec>,
    }

    /// System tray / menu-bar status item descriptor with RGBA8 icon and optional popup menu.
    #[nve_hybrid_struct]
    pub struct TrayIconSpec {
        pub tray_id: u32,
        pub tooltip: String,
        pub icon_width: u32,
        pub icon_height: u32,
        /// Premultiplied or straight RGBA8 (`icon_width * icon_height * 4` bytes; empty = keep/clear).
        pub icon_rgba: Vec<u8>,
        pub is_template: bool,
        pub menu_items: Vec<MenuItemSpec>,
    }

    /// Native desktop menu bar, context menu, and system tray capability (`interface_id = 0x0017`).
    #[nve_hybrid_module(
        name = "DesktopMenu",
        binding = "direct",
        impl = "host",
        interface_id = 0x0017
    )]
    pub trait DesktopMenuSpec {
        /// Returns the host's native desktop menu / tray capability flags (4-byte POD, 0-alloc).
        fn capabilities(&self) -> Result<DesktopMenuCapabilities, NveModStatus>;
        /// Replaces the global application menu bar (macOS menu bar / app-scoped menu).
        fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), NveModStatus>;
        /// Replaces the per-window menu bar for `window_id` (Win32 / GTK4 / Qt 6).
        fn set_window_menu(&self, window_id: u64, items: Vec<MenuItemSpec>) -> Result<(), NveModStatus>;
        /// Patches label / enabled / checked state of an existing live menu item in O(1).
        fn update_item(&self, patch: MenuItemPatch) -> Result<(), NveModStatus>;
        /// Displays a non-blocking native popup context menu at `(req.x, req.y)`.
        fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), NveModStatus>;
        /// Creates or updates a system tray / status bar icon and its optional menu.
        fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), NveModStatus>;
        /// Removes a previously created system tray / status bar icon.
        fn remove_tray_icon(&self, tray_id: u32) -> Result<(), NveModStatus>;

        /// Fired when the user activates an item in an app menu, window menu, context menu, or tray menu.
        #[event]
        fn menu_action(&self, source: MenuEventSource, window_id: u64, item_id: u32);
        /// Fired when a native context menu closes (either after selection or dismissal).
        #[event]
        fn context_menu_closed(&self, request_id: u64);
        /// Fired when the user clicks or double-clicks a system tray / status bar icon.
        #[event]
        fn tray_activated(&self, tray_id: u32, trigger: TrayTrigger, x: f32, y: f32);
    }
}
pub use ffi::*;
