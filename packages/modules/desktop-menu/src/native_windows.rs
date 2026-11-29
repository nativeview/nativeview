//! Windows Win32 `HMENU` / `TrackPopupMenuEx` / `Shell_NotifyIconW` implementation via raw Win32 FFI.
//!
//! Context menus post `WM_NVE_SHOW_CONTEXT_MENU` to the target window's message queue (`PostMessageW`)
//! so `TrackPopupMenuEx` runs at top-level `WndProc` and never blocks `SurfaceRuntime::tick()` or
//! holds any Rust mutex.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::win32_str::to_wide_nul;
use nve_host_services::ServiceError;

use crate::accelerator::{Accelerator, AcceleratorPlatform};
use crate::{
    emit_desktop_menu_context_menu_closed, emit_desktop_menu_menu_action,
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_spec, validate_tray_id, ContextMenuRequest, DesktopMenuCapabilities,
    MenuEventSource, MenuItemKind, MenuItemPatch, MenuItemSpec, TrayIconSpec,
};

type Hwnd = *mut c_void;
type Hmenu = *mut c_void;
type Hicon = *mut c_void;
type Hbitmap = *mut c_void;

const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const MF_POPUP: u32 = 0x0010;
const MF_GRAYED: u32 = 0x0001;
const MF_ENABLED: u32 = 0x0000;
const MF_CHECKED: u32 = 0x0008;
const MF_UNCHECKED: u32 = 0x0000;
const MF_BYCOMMAND: u32 = 0x0000;

const NIM_ADD: u32 = 0x0000_0000;
const NIM_MODIFY: u32 = 0x0000_0001;
const NIM_DELETE: u32 = 0x0000_0002;
const NIF_MESSAGE: u32 = 0x0000_0001;
const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;

/// Custom Win32 message IDs (`WM_APP + 0x4E0..`) for non-blocking context menu & tray dispatch.
pub const WM_NVE_SHOW_CONTEXT_MENU: u32 = 0x8000 + 0x4E1;
pub const WM_NVE_TRAY_CALLBACK: u32 = 0x8000 + 0x4E2;

#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: Hwnd,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: Hicon,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_timeout_or_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: [u8; 16],
    h_balloon_icon: Hicon,
}

#[repr(C)]
struct IconInfo {
    f_icon: i32,
    x_hotspot: u32,
    y_hotspot: u32,
    hbm_mask: Hbitmap,
    hbm_color: Hbitmap,
}

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateMenu() -> Hmenu;
    fn CreatePopupMenu() -> Hmenu;
    fn DestroyMenu(hmenu: Hmenu) -> i32;
    fn AppendMenuW(hmenu: Hmenu, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16)
        -> i32;
    fn ModifyMenuW(
        hmenu: Hmenu,
        u_position: u32,
        u_flags: u32,
        u_id_new_item: usize,
        lp_new_item: *const u16,
    ) -> i32;
    fn EnableMenuItem(hmenu: Hmenu, u_id_enable_item: u32, u_enable: u32) -> i32;
    fn CheckMenuItem(hmenu: Hmenu, u_id_check_item: u32, u_check: u32) -> u32;
    fn SetMenu(hwnd: Hwnd, hmenu: Hmenu) -> i32;
    fn DrawMenuBar(hwnd: Hwnd) -> i32;
    fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn CreateIconIndirect(piconinfo: *const IconInfo) -> Hicon;
    fn DestroyIcon(hicon: Hicon) -> i32;
    fn GetActiveWindow() -> Hwnd;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDIBSection(
        hdc: *mut c_void,
        pbmi: *const BitmapInfoHeader,
        usage: u32,
        ppv_bits: *mut *mut c_void,
        h_section: *mut c_void,
        offset: u32,
    ) -> Hbitmap;
    fn CreateBitmap(
        n_width: i32,
        n_height: i32,
        n_planes: u32,
        n_bit_count: u32,
        lp_bits: *const c_void,
    ) -> Hbitmap;
    fn DeleteObject(ho: *mut c_void) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NotifyIconDataW) -> i32;
}

struct OwnedWinMenu {
    hmenu: usize,
    items: HashMap<u32, MenuItemSpec>,
}

struct OwnedWinTray {
    hwnd: usize,
    hicon: usize,
    menu: Option<OwnedWinMenu>,
}

struct NativeWinState {
    event_sink: NveDirectEventSink,
    window_menus: HashMap<u64, OwnedWinMenu>,
    trays: HashMap<u32, OwnedWinTray>,
}

/// Windows Win32 desktop menu & system tray backend.
pub struct PlatformDesktopMenu {
    state: Mutex<NativeWinState>,
}

impl std::fmt::Debug for PlatformDesktopMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformDesktopMenu").finish()
    }
}

impl Drop for PlatformDesktopMenu {
    fn drop(&mut self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: Destroys every owned `HMENU`, `HICON`, and `NOTIFYICONDATAW` once on drop.
        unsafe {
            for (_, menu) in st.window_menus.drain() {
                if menu.hmenu != 0 {
                    let _ = DestroyMenu(menu.hmenu as Hmenu);
                }
            }
            for (tray_id, tray) in st.trays.drain() {
                let mut nid = zeroed_notify_icon(tray.hwnd as Hwnd, tray_id);
                let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
                if tray.hicon != 0 {
                    let _ = DestroyIcon(tray.hicon as Hicon);
                }
                if let Some(menu) = tray.menu
                    && menu.hmenu != 0
                {
                    let _ = DestroyMenu(menu.hmenu as Hmenu);
                }
            }
        }
    }
}

impl PlatformDesktopMenu {
    pub fn new(event_sink: NveDirectEventSink) -> Self {
        Self {
            state: Mutex::new(NativeWinState {
                event_sink,
                window_menus: HashMap::new(),
                trays: HashMap::new(),
            }),
        }
    }

    pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .event_sink = event_sink;
    }

    pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        Ok(DesktopMenuCapabilities {
            has_app_menu_bar: false,
            has_window_menu_bar: true,
            has_native_context_menu: true,
            has_system_tray: true,
        })
    }

    pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn set_window_menu(&self, window_id: u64, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        let built = build_win_menu(&items, false)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let old = st.window_menus.insert(window_id, built);
        let new_hmenu = st
            .window_menus
            .get(&window_id)
            .map_or(0, |m| m.hmenu);
        if window_id != 0 && new_hmenu != 0 {
            let hwnd = window_id as usize as Hwnd;
            // SAFETY: Caller supplies a valid Win32 `HWND` encoded as `window_id`.
            unsafe {
                let _ = SetMenu(hwnd, new_hmenu as Hmenu);
                let _ = DrawMenuBar(hwnd);
            }
        }
        if let Some(old_menu) = old
            && old_menu.hmenu != 0
        {
            // SAFETY: Detached `HMENU` is no longer attached to `hwnd` and is destroyed once.
            unsafe {
                let _ = DestroyMenu(old_menu.hmenu as Hmenu);
            }
        }
        Ok(())
    }

    pub fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        validate_menu_item_patch(&patch).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for (&wid, menu) in &mut st.window_menus {
            if let Some(item) = menu.items.get_mut(&patch.item_id) {
                apply_win_patch(menu.hmenu as Hmenu, item, &patch);
                if wid != 0 {
                    // SAFETY: Redraws menu bar for the owning Win32 window.
                    unsafe {
                        let _ = DrawMenuBar(wid as usize as Hwnd);
                    }
                }
                return Ok(());
            }
        }
        for tray in st.trays.values_mut() {
            if let Some(menu) = tray.menu.as_mut()
                && let Some(item) = menu.items.get_mut(&patch.item_id)
            {
                apply_win_patch(menu.hmenu as Hmenu, item, &patch);
                return Ok(());
            }
        }
        Err(ServiceError::NotFound)
    }

    pub fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        let sink = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .event_sink;
        let hwnd = if req.window_id != 0 {
            req.window_id as usize as Hwnd
        } else {
            // SAFETY: Queries the thread's active Win32 window.
            unsafe { GetActiveWindow() }
        };
        if hwnd.is_null() {
            let _ = emit_desktop_menu_context_menu_closed(sink, SurfaceToken::NULL, req.request_id);
            return Err(ServiceError::Unsupported);
        }
        let packed_xy =
            ((req.y.round() as i16 as u16 as usize) << 16) | (req.x.round() as i16 as u16 as usize);
        // SAFETY: Posts asynchronously to the target window message queue without blocking render locks.
        let posted = unsafe {
            PostMessageW(
                hwnd,
                WM_NVE_SHOW_CONTEXT_MENU,
                req.request_id as usize,
                packed_xy as isize,
            )
        };
        if posted == 0 {
            let _ = emit_desktop_menu_context_menu_closed(sink, SurfaceToken::NULL, req.request_id);
            return Err(ServiceError::InternalError("PostMessageW failed".to_owned()));
        }
        let _ = emit_desktop_menu_menu_action;
        Ok(())
    }

    pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        let built_menu = if spec.menu_items.is_empty() {
            None
        } else {
            Some(build_win_menu(&spec.menu_items, true)?)
        };
        let new_hicon = if !spec.icon_rgba.is_empty() {
            create_win_icon_rgba(spec.icon_width, spec.icon_height, &spec.icon_rgba)
        } else {
            std::ptr::null_mut()
        };
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let is_existing = st.trays.contains_key(&spec.tray_id);
        // SAFETY: Queries active window for shell notify icon callback routing.
        let hwnd = unsafe { GetActiveWindow() };
        let mut nid = zeroed_notify_icon(hwnd, spec.tray_id);
        nid.u_flags = NIF_MESSAGE | NIF_TIP;
        nid.u_callback_message = WM_NVE_TRAY_CALLBACK;
        if !new_hicon.is_null() {
            nid.u_flags |= NIF_ICON;
            nid.h_icon = new_hicon;
        }
        let wide_tip = to_wide_nul(&spec.tooltip);
        let copy_len = wide_tip.len().min(nid.sz_tip.len() - 1);
        nid.sz_tip[..copy_len].copy_from_slice(&wide_tip[..copy_len]);
        nid.sz_tip[copy_len] = 0;

        // SAFETY: Calls `Shell_NotifyIconW` with initialized `NOTIFYICONDATAW`.
        let ok = unsafe {
            Shell_NotifyIconW(if is_existing { NIM_MODIFY } else { NIM_ADD }, &mut nid)
        };
        if ok == 0 {
            if !new_hicon.is_null() {
                // SAFETY: Releases icon created above on failure.
                unsafe {
                    let _ = DestroyIcon(new_hicon);
                }
            }
            if let Some(m) = built_menu
                && m.hmenu != 0
            {
                // SAFETY: Releases menu created above on failure.
                unsafe {
                    let _ = DestroyMenu(m.hmenu as Hmenu);
                }
            }
            return Err(ServiceError::Unsupported);
        }
        if let Some(old) = st.trays.insert(
            spec.tray_id,
            OwnedWinTray {
                hwnd: hwnd as usize,
                hicon: new_hicon as usize,
                menu: built_menu,
            },
        ) {
            // SAFETY: Cleans up replaced icon and menu handles.
            unsafe {
                if old.hicon != 0 {
                    let _ = DestroyIcon(old.hicon as Hicon);
                }
                if let Some(m) = old.menu
                    && m.hmenu != 0
                {
                    let _ = DestroyMenu(m.hmenu as Hmenu);
                }
            }
        }
        Ok(())
    }

    pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        let removed = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.trays.remove(&tray_id).ok_or(ServiceError::NotFound)?
        };
        let mut nid = zeroed_notify_icon(removed.hwnd as Hwnd, tray_id);
        // SAFETY: Removes shell notify icon and frees owned Win32 handles.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
            if removed.hicon != 0 {
                let _ = DestroyIcon(removed.hicon as Hicon);
            }
            if let Some(m) = removed.menu
                && m.hmenu != 0
            {
                let _ = DestroyMenu(m.hmenu as Hmenu);
            }
        }
        Ok(())
    }
}

fn format_win_label(spec: &MenuItemSpec) -> String {
    if spec.accelerator.is_empty() {
        return spec.label.clone();
    }
    if let Some(acc) = Accelerator::parse(&spec.accelerator) {
        let mut out = String::with_capacity(spec.label.len() + 20);
        out.push_str(&spec.label);
        out.push('\t');
        let _ = acc.format_into(AcceleratorPlatform::Windows, &mut out);
        out
    } else {
        spec.label.clone()
    }
}

fn build_win_menu(items: &[MenuItemSpec], popup: bool) -> Result<OwnedWinMenu, ServiceError> {
    // SAFETY: Creates Win32 `HMENU` hierarchy using valid NUL-terminated UTF-16 labels.
    unsafe {
        let root = if popup { CreatePopupMenu() } else { CreateMenu() };
        if root.is_null() {
            return Err(ServiceError::InternalError("CreateMenu failed".to_owned()));
        }
        let mut by_parent: HashMap<u32, Hmenu> = HashMap::with_capacity(16);
        by_parent.insert(0, root);
        let mut map = HashMap::with_capacity(items.len());

        for spec in items {
            let Some(&parent) = by_parent.get(&spec.parent_id) else {
                let _ = DestroyMenu(root);
                return Err(ServiceError::InvalidArg("missing parent submenu".to_owned()));
            };
            match spec.kind {
                MenuItemKind::Separator => {
                    let _ = AppendMenuW(parent, MF_SEPARATOR, 0, std::ptr::null());
                }
                MenuItemKind::Submenu => {
                    let sub = CreatePopupMenu();
                    if sub.is_null() {
                        let _ = DestroyMenu(root);
                        return Err(ServiceError::InternalError("CreatePopupMenu failed".to_owned()));
                    }
                    let wide = to_wide_nul(&spec.label);
                    let mut flags = MF_POPUP | MF_STRING;
                    if !spec.enabled {
                        flags |= MF_GRAYED;
                    }
                    let _ = AppendMenuW(parent, flags, sub as usize, wide.as_ptr());
                    by_parent.insert(spec.id, sub);
                }
                _ => {
                    let label = format_win_label(spec);
                    let wide = to_wide_nul(&label);
                    let mut flags = MF_STRING;
                    if !spec.enabled {
                        flags |= MF_GRAYED;
                    }
                    if matches!(spec.kind, MenuItemKind::Checkbox | MenuItemKind::Radio)
                        && spec.checked
                    {
                        flags |= MF_CHECKED;
                    }
                    let _ = AppendMenuW(parent, flags, spec.id as usize, wide.as_ptr());
                }
            }
            map.insert(spec.id, spec.clone());
        }
        Ok(OwnedWinMenu {
            hmenu: root as usize,
            items: map,
        })
    }
}

fn apply_win_patch(hmenu: Hmenu, item: &mut MenuItemSpec, patch: &MenuItemPatch) {
    if let Some(ref label) = patch.label {
        item.label.clone_from(label);
    }
    if let Some(enabled) = patch.enabled {
        item.enabled = enabled;
    }
    if let Some(checked) = patch.checked {
        item.checked = checked;
    }
    let formatted = format_win_label(item);
    let wide = to_wide_nul(&formatted);
    // SAFETY: Updates existing menu item in `hmenu` by command ID.
    unsafe {
        if patch.label.is_some() {
            let mut flags = MF_BYCOMMAND | MF_STRING;
            if !item.enabled {
                flags |= MF_GRAYED;
            }
            if item.checked {
                flags |= MF_CHECKED;
            }
            let _ = ModifyMenuW(hmenu, item.id, flags, item.id as usize, wide.as_ptr());
        }
        if let Some(enabled) = patch.enabled {
            let _ = EnableMenuItem(
                hmenu,
                item.id,
                MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED },
            );
        }
        if let Some(checked) = patch.checked {
            let _ = CheckMenuItem(
                hmenu,
                item.id,
                MF_BYCOMMAND | if checked { MF_CHECKED } else { MF_UNCHECKED },
            );
        }
    }
}

fn create_win_icon_rgba(w: u32, h: u32, rgba: &[u8]) -> Hicon {
    let bmi = BitmapInfoHeader {
        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
        bi_width: w as i32,
        bi_height: -(h as i32), // top-down DIB
        bi_planes: 1,
        bi_bit_count: 32,
        bi_compression: 0,
        bi_size_image: 0,
        bi_x_pels_per_meter: 0,
        bi_y_pels_per_meter: 0,
        bi_clr_used: 0,
        bi_clr_important: 0,
    };
    // SAFETY: Allocates top-down 32-bpp BGRA DIB, copies RGBA->BGRA pixels, creates `HICON`, frees bitmaps.
    unsafe {
        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm_color = CreateDIBSection(
            std::ptr::null_mut(),
            &bmi,
            0,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if hbm_color.is_null() || bits.is_null() {
            if !hbm_color.is_null() {
                let _ = DeleteObject(hbm_color);
            }
            return std::ptr::null_mut();
        }
        let dst = std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len());
        for (src_px, dst_px) in rgba.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            dst_px[0] = src_px[2]; // B
            dst_px[1] = src_px[1]; // G
            dst_px[2] = src_px[0]; // R
            dst_px[3] = src_px[3]; // A
        }
        let hbm_mask = CreateBitmap(w as i32, h as i32, 1, 1, std::ptr::null());
        let info = IconInfo {
            f_icon: 1,
            x_hotspot: 0,
            y_hotspot: 0,
            hbm_mask,
            hbm_color,
        };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(hbm_color);
        if !hbm_mask.is_null() {
            let _ = DeleteObject(hbm_mask);
        }
        icon
    }
}

fn zeroed_notify_icon(hwnd: Hwnd, tray_id: u32) -> NotifyIconDataW {
    NotifyIconDataW {
        cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
        hwnd,
        u_id: tray_id,
        u_flags: 0,
        u_callback_message: 0,
        h_icon: std::ptr::null_mut(),
        sz_tip: [0; 128],
        dw_state: 0,
        dw_state_mask: 0,
        sz_info: [0; 256],
        u_timeout_or_version: 0,
        sz_info_title: [0; 64],
        dw_info_flags: 0,
        guid_item: [0; 16],
        h_balloon_icon: std::ptr::null_mut(),
    }
}
