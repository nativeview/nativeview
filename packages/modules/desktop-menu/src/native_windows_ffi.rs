//! Win32 FFI bindings, `HMENU` / `HICON` builders, and patch helpers for `native_windows.rs`.

use std::collections::HashMap;
use std::ffi::c_void;

use nve_host_services::win32_str::to_wide_nul;
use nve_host_services::ServiceError;

use crate::accelerator::{Accelerator, AcceleratorPlatform};
use crate::{MenuItemKind, MenuItemPatch, MenuItemSpec};

pub(super) type Hwnd = *mut c_void;
pub(super) type Hmenu = *mut c_void;
pub(super) type Hicon = *mut c_void;
pub(super) type Hbitmap = *mut c_void;
pub(super) type Hinstance = *mut c_void;

pub(super) const HWND_MESSAGE: Hwnd = (-3isize) as Hwnd;
pub(super) const GWLP_USERDATA: i32 = -21;

pub(super) const MF_STRING: u32 = 0x0000;
pub(super) const MF_SEPARATOR: u32 = 0x0800;
pub(super) const MF_POPUP: u32 = 0x0010;
pub(super) const MF_GRAYED: u32 = 0x0001;
pub(super) const MF_ENABLED: u32 = 0x0000;
pub(super) const MF_CHECKED: u32 = 0x0008;
pub(super) const MF_UNCHECKED: u32 = 0x0000;
pub(super) const MF_BYCOMMAND: u32 = 0x0000;
pub(super) const MF_BYPOSITION: u32 = 0x0400;

pub(super) const TPM_RETURNCMD: u32 = 0x0100;
pub(super) const TPM_RIGHTBUTTON: u32 = 0x0002;
pub(super) const TPM_NONOTIFY: u32 = 0x0080;

pub(super) const WM_NULL: u32 = 0x0000;
pub(super) const WM_LBUTTONUP: u32 = 0x0202;
pub(super) const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub(super) const WM_RBUTTONUP: u32 = 0x0205;
pub(super) const WM_CONTEXTMENU: u32 = 0x007B;

pub(super) const NIM_ADD: u32 = 0x0000_0000;
pub(super) const NIM_MODIFY: u32 = 0x0000_0001;
pub(super) const NIM_DELETE: u32 = 0x0000_0002;
pub(super) const NIF_MESSAGE: u32 = 0x0000_0001;
pub(super) const NIF_ICON: u32 = 0x0000_0002;
pub(super) const NIF_TIP: u32 = 0x0000_0004;

#[repr(C)]
pub(super) struct Point {
    pub(super) x: i32,
    pub(super) y: i32,
}

#[repr(C)]
pub(super) struct WndClassExW {
    pub(super) cb_size: u32,
    pub(super) style: u32,
    pub(super) lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
    pub(super) cb_cls_extra: i32,
    pub(super) cb_wnd_extra: i32,
    pub(super) h_instance: Hinstance,
    pub(super) h_icon: Hicon,
    pub(super) h_cursor: *mut c_void,
    pub(super) hbr_background: *mut c_void,
    pub(super) lpsz_menu_name: *const u16,
    pub(super) lpsz_class_name: *const u16,
    pub(super) h_icon_sm: Hicon,
}

#[repr(C)]
pub(super) struct NotifyIconDataW {
    pub(super) cb_size: u32,
    pub(super) hwnd: Hwnd,
    pub(super) u_id: u32,
    pub(super) u_flags: u32,
    pub(super) u_callback_message: u32,
    pub(super) h_icon: Hicon,
    pub(super) sz_tip: [u16; 128],
    pub(super) dw_state: u32,
    pub(super) dw_state_mask: u32,
    pub(super) sz_info: [u16; 256],
    pub(super) u_timeout_or_version: u32,
    pub(super) sz_info_title: [u16; 64],
    pub(super) dw_info_flags: u32,
    pub(super) guid_item: [u8; 16],
    pub(super) h_balloon_icon: Hicon,
}

#[repr(C)]
pub(super) struct IconInfo {
    pub(super) f_icon: i32,
    pub(super) x_hotspot: u32,
    pub(super) y_hotspot: u32,
    pub(super) hbm_mask: Hbitmap,
    pub(super) hbm_color: Hbitmap,
}

#[repr(C)]
pub(super) struct BitmapInfoHeader {
    pub(super) bi_size: u32,
    pub(super) bi_width: i32,
    pub(super) bi_height: i32,
    pub(super) bi_planes: u16,
    pub(super) bi_bit_count: u16,
    pub(super) bi_compression: u32,
    pub(super) bi_size_image: u32,
    pub(super) bi_x_pels_per_meter: i32,
    pub(super) bi_y_pels_per_meter: i32,
    pub(super) bi_clr_used: u32,
    pub(super) bi_clr_important: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(super) fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub(super) fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
    pub(super) fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        hwnd_parent: Hwnd,
        hmenu: Hmenu,
        hinstance: Hinstance,
        lp_param: *mut c_void,
    ) -> Hwnd;
    pub(super) fn DestroyWindow(hwnd: Hwnd) -> i32;
    pub(super) fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub(super) fn SetWindowLongPtrW(hwnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
    pub(super) fn GetWindowLongPtrW(hwnd: Hwnd, n_index: i32) -> isize;
    pub(super) fn CreateMenu() -> Hmenu;
    pub(super) fn CreatePopupMenu() -> Hmenu;
    pub(super) fn DestroyMenu(hmenu: Hmenu) -> i32;
    pub(super) fn GetMenuItemCount(hmenu: Hmenu) -> i32;
    pub(super) fn AppendMenuW(
        hmenu: Hmenu,
        u_flags: u32,
        u_id_new_item: usize,
        lp_new_item: *const u16,
    ) -> i32;
    pub(super) fn ModifyMenuW(
        hmenu: Hmenu,
        u_position: u32,
        u_flags: u32,
        u_id_new_item: usize,
        lp_new_item: *const u16,
    ) -> i32;
    pub(super) fn EnableMenuItem(hmenu: Hmenu, u_id_enable_item: u32, u_enable: u32) -> i32;
    pub(super) fn CheckMenuItem(hmenu: Hmenu, u_id_check_item: u32, u_check: u32) -> u32;
    pub(super) fn SetMenu(hwnd: Hwnd, hmenu: Hmenu) -> i32;
    pub(super) fn DrawMenuBar(hwnd: Hwnd) -> i32;
    pub(super) fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    pub(super) fn GetCursorPos(lp_point: *mut Point) -> i32;
    pub(super) fn ClientToScreen(hwnd: Hwnd, lp_point: *mut Point) -> i32;
    pub(super) fn GetDpiForWindow(hwnd: Hwnd) -> u32;
    pub(super) fn TrackPopupMenuEx(
        hmenu: Hmenu,
        u_flags: u32,
        x: i32,
        y: i32,
        hwnd: Hwnd,
        lptpm: *const c_void,
    ) -> i32;
    pub(super) fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
    pub(super) fn CreateIconIndirect(piconinfo: *const IconInfo) -> Hicon;
    pub(super) fn DestroyIcon(hicon: Hicon) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub(super) fn CreateDIBSection(
        hdc: *mut c_void,
        pbmi: *const BitmapInfoHeader,
        usage: u32,
        ppv_bits: *mut *mut c_void,
        h_section: *mut c_void,
        offset: u32,
    ) -> Hbitmap;
    pub(super) fn CreateBitmap(
        n_width: i32,
        n_height: i32,
        n_planes: u32,
        n_bit_count: u32,
        lp_bits: *const c_void,
    ) -> Hbitmap;
    pub(super) fn DeleteObject(ho: *mut c_void) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub(super) fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NotifyIconDataW) -> i32;
}

pub(super) struct SubmenuLocation {
    pub(super) parent_hmenu: usize,
    pub(super) position: u32,
    pub(super) sub_hmenu: usize,
}

pub(super) struct OwnedWinMenu {
    pub(super) hmenu: usize,
    pub(super) items: HashMap<u32, MenuItemSpec>,
    pub(super) item_to_cmd: HashMap<u32, u16>,
    pub(super) cmd_to_item: HashMap<u16, u32>,
    pub(super) submenus: HashMap<u32, SubmenuLocation>,
}

pub(super) fn escape_win_mnemonic(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '&' {
            out.push('&');
        }
        out.push(ch);
    }
    out
}

pub(super) fn format_win_label(spec: &MenuItemSpec) -> String {
    let escaped = escape_win_mnemonic(&spec.label);
    if spec.accelerator.is_empty() {
        return escaped;
    }
    if let Some(acc) = Accelerator::parse(&spec.accelerator) {
        let mut out = String::with_capacity(escaped.len() + 20);
        out.push_str(&escaped);
        out.push('\t');
        let _ = acc.format_into(AcceleratorPlatform::Windows, &mut out);
        out
    } else {
        escaped
    }
}

pub(super) fn build_win_menu(items: &[MenuItemSpec], popup: bool) -> Result<OwnedWinMenu, ServiceError> {
    // SAFETY: Creates Win32 `HMENU` hierarchy using valid NUL-terminated UTF-16 labels and dense 16-bit IDs.
    unsafe {
        let root = if popup { CreatePopupMenu() } else { CreateMenu() };
        if root.is_null() {
            return Err(ServiceError::InternalError("CreateMenu failed".to_owned()));
        }
        let mut by_parent: HashMap<u32, Hmenu> = HashMap::with_capacity(16);
        by_parent.insert(0, root);
        let mut map = HashMap::with_capacity(items.len());
        let mut item_to_cmd = HashMap::with_capacity(items.len());
        let mut cmd_to_item = HashMap::with_capacity(items.len());
        let mut submenus = HashMap::new();
        let mut next_cmd: u16 = 1;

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
                        return Err(ServiceError::InternalError(
                            "CreatePopupMenu failed".to_owned(),
                        ));
                    }
                    let pos = GetMenuItemCount(parent).max(0) as u32;
                    let escaped = escape_win_mnemonic(&spec.label);
                    let wide = to_wide_nul(&escaped);
                    let mut flags = MF_POPUP | MF_STRING;
                    if !spec.enabled {
                        flags |= MF_GRAYED;
                    }
                    let _ = AppendMenuW(parent, flags, sub as usize, wide.as_ptr());
                    by_parent.insert(spec.id, sub);
                    submenus.insert(
                        spec.id,
                        SubmenuLocation {
                            parent_hmenu: parent as usize,
                            position: pos,
                            sub_hmenu: sub as usize,
                        },
                    );
                }
                _ => {
                    let cmd_id = next_cmd;
                    next_cmd = next_cmd.saturating_add(1);
                    item_to_cmd.insert(spec.id, cmd_id);
                    cmd_to_item.insert(cmd_id, spec.id);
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
                    let _ = AppendMenuW(parent, flags, usize::from(cmd_id), wide.as_ptr());
                }
            }
            map.insert(spec.id, spec.clone());
        }
        Ok(OwnedWinMenu {
            hmenu: root as usize,
            items: map,
            item_to_cmd,
            cmd_to_item,
            submenus,
        })
    }
}

pub(super) fn apply_win_patch(
    menu: &mut OwnedWinMenu,
    patch: &MenuItemPatch,
) -> bool {
    let Some(item) = menu.items.get_mut(&patch.item_id) else {
        return false;
    };
    if let Some(ref label) = patch.label {
        item.label.clone_from(label);
    }
    if let Some(enabled) = patch.enabled {
        item.enabled = enabled;
    }
    if let Some(checked) = patch.checked {
        item.checked = checked;
    }
    let hmenu = menu.hmenu as Hmenu;
    if item.kind == MenuItemKind::Submenu {
        if let Some(loc) = menu.submenus.get(&patch.item_id) {
            let escaped = escape_win_mnemonic(&item.label);
            let wide = to_wide_nul(&escaped);
            let mut flags = MF_BYPOSITION | MF_POPUP | MF_STRING;
            if !item.enabled {
                flags |= MF_GRAYED;
            }
            // SAFETY: Updates submenu label/enabled state by position while preserving `sub_hmenu`.
            unsafe {
                let _ = ModifyMenuW(
                    loc.parent_hmenu as Hmenu,
                    loc.position,
                    flags,
                    loc.sub_hmenu,
                    wide.as_ptr(),
                );
            }
        }
        return true;
    }
    let Some(&cmd_id) = menu.item_to_cmd.get(&patch.item_id) else {
        return true;
    };
    let formatted = format_win_label(item);
    let wide = to_wide_nul(&formatted);
    // SAFETY: Updates existing menu item in `hmenu` using its mapped 16-bit Win32 command ID.
    unsafe {
        if patch.label.is_some() {
            let mut flags = MF_BYCOMMAND | MF_STRING;
            if !item.enabled {
                flags |= MF_GRAYED;
            }
            if item.checked {
                flags |= MF_CHECKED;
            }
            let _ = ModifyMenuW(
                hmenu,
                u32::from(cmd_id),
                flags,
                usize::from(cmd_id),
                wide.as_ptr(),
            );
        }
        if let Some(enabled) = patch.enabled {
            let _ = EnableMenuItem(
                hmenu,
                u32::from(cmd_id),
                MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED },
            );
        }
        if let Some(checked) = patch.checked {
            let _ = CheckMenuItem(
                hmenu,
                u32::from(cmd_id),
                MF_BYCOMMAND | if checked { MF_CHECKED } else { MF_UNCHECKED },
            );
        }
    }
    true
}

pub(super) fn create_win_icon_rgba(w: u32, h: u32, rgba: &[u8]) -> Hicon {
    let bmi = BitmapInfoHeader {
        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
        bi_width: w as i32,
        bi_height: -(h as i32),
        bi_planes: 1,
        bi_bit_count: 32,
        bi_compression: 0,
        bi_size_image: 0,
        bi_x_pels_per_meter: 0,
        bi_y_pels_per_meter: 0,
        bi_clr_used: 0,
        bi_clr_important: 0,
    };
    // SAFETY: Allocates top-down 32-bpp BGRA DIB, converts RGBA->BGRA, creates `HICON`, frees bitmaps.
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
        for (src_px, dst_px) in rgba.as_chunks::<4>().0.iter().zip(dst.as_chunks_mut::<4>().0.iter_mut()) {
            dst_px[0] = src_px[2];
            dst_px[1] = src_px[1];
            dst_px[2] = src_px[0];
            dst_px[3] = src_px[3];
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

pub(super) fn zeroed_notify_icon(hwnd: Hwnd, tray_id: u32) -> NotifyIconDataW {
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
