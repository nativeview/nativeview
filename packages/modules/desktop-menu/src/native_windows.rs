//! Windows Win32 `HWND_MESSAGE` + `TrackPopupMenuEx` + `Shell_NotifyIconW` backend for Rust hosts.
//!
//! Creates a dedicated hidden message-only helper window (`HWND_MESSAGE`) with a real `WndProc`
//! so context menus (`TrackPopupMenuEx` + `WM_NULL` + real `menu_action` & `context_menu_closed`)
//! and system tray icons (`Shell_NotifyIconW` bound permanently to the helper window's `(hwnd, id)`,
//! emitting `tray_activated` + ephemeral popup `HMENU` `menu_action`) work end-to-end inside `winit`
//! (`hosts/skia-shell`) without hooking `winit`'s private `WndProc`.
//!
//! Per-window menu bars (`has_window_menu_bar`) are advertised honestly as `false` until real
//! top-level `HWND`s are explicitly bound via [`PlatformDesktopMenu::bind_window_hwnd`].

#[path = "native_windows_ffi.rs"]
mod ffi;

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::win32_str::to_wide_nul;
use nve_host_services::ServiceError;

use crate::{
    emit_desktop_menu_context_menu_closed, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, validate_context_menu_request, validate_menu_item_patch,
    validate_menu_items, validate_tray_icon_spec, validate_tray_id, ContextMenuRequest,
    DesktopMenuCapabilities, MenuEventSource, MenuItemKind, MenuItemPatch, MenuItemSpec,
    TrayIconSpec, TrayTrigger,
};
use ffi::{
    apply_win_patch, build_win_menu, create_win_icon_rgba, zeroed_notify_icon, ClientToScreen,
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DrawMenuBar,
    GetCursorPos, GetDpiForWindow, GetModuleHandleW, GetWindowLongPtrW, Hicon, Hmenu, Hwnd,
    OwnedWinMenu, Point, PostMessageW, RegisterClassExW, SetForegroundWindow, SetMenu,
    SetWindowLongPtrW, Shell_NotifyIconW, TrackPopupMenuEx, WndClassExW, GWLP_USERDATA,
    HWND_MESSAGE, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP,
};

/// Custom Win32 message IDs (`WM_APP + 0x4E1..`) handled by `nve_win_desktop_menu_wnd_proc`.
pub const WM_NVE_SHOW_CONTEXT_MENU: u32 = 0x8000 + 0x4E1;
pub const WM_NVE_TRAY_CALLBACK: u32 = 0x8000 + 0x4E2;

struct OwnedWinTray {
    hwnd: usize,
    hicon: usize,
    menu_items: Vec<MenuItemSpec>,
}

struct NativeWinState {
    alive: bool,
    event_sink: Option<NveDirectEventSink>,
    msg_hwnd: usize,
    bound_windows: HashMap<u64, usize>,
    window_menus: HashMap<u64, OwnedWinMenu>,
    pending_context_menus: VecDeque<ContextMenuRequest>,
    trays: HashMap<u32, OwnedWinTray>,
}

/// Windows Win32 desktop menu & system tray backend.
pub struct PlatformDesktopMenu {
    state: Arc<Mutex<NativeWinState>>,
}

impl std::fmt::Debug for PlatformDesktopMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformDesktopMenu").finish()
    }
}

impl Drop for PlatformDesktopMenu {
    fn drop(&mut self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *guard;
        st.alive = false;
        st.event_sink = None;
        st.pending_context_menus.clear();
        // SAFETY: Detaches every owned `HMENU` via `SetMenu(hwnd, NULL)` before `DestroyMenu`,
        // deletes all tray icons, and destroys our hidden `HWND_MESSAGE` helper window.
        unsafe {
            for (wid, menu) in st.window_menus.drain() {
                if let Some(&hwnd) = st.bound_windows.get(&wid)
                    && hwnd != 0
                {
                    let _ = SetMenu(hwnd as Hwnd, std::ptr::null_mut());
                    let _ = DrawMenuBar(hwnd as Hwnd);
                }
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
            }
            if st.msg_hwnd != 0 {
                let hwnd = st.msg_hwnd as Hwnd;
                st.msg_hwnd = 0;
                let prev = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(hwnd);
                if prev != 0 {
                    let _ = Arc::from_raw(prev as *const Mutex<NativeWinState>);
                }
            }
        }
    }
}

impl PlatformDesktopMenu {
    pub fn new(event_sink: NveDirectEventSink) -> Self {
        let sink = event_sink.emit_fn.map(|_| event_sink);
        Self {
            state: Arc::new(Mutex::new(NativeWinState {
                alive: true,
                event_sink: sink,
                msg_hwnd: 0,
                bound_windows: HashMap::new(),
                window_menus: HashMap::new(),
                pending_context_menus: VecDeque::new(),
                trays: HashMap::new(),
            })),
        }
    }

    pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.event_sink = if st.alive && event_sink.emit_fn.is_some() {
            Some(event_sink)
        } else {
            None
        };
    }

    /// Associates a logical `window_id` with a real top-level Win32 `HWND`.
    pub fn bind_window_hwnd(&self, window_id: u64, hwnd: *mut c_void) {
        if window_id == 0 || hwnd.is_null() {
            return;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.bound_windows.insert(window_id, hwnd as usize);
    }

    /// Removes a window binding and detaches any attached `HMENU`.
    pub fn unbind_window_hwnd(&self, window_id: u64) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let hwnd = st.bound_windows.remove(&window_id).unwrap_or(0);
        if let Some(menu) = st.window_menus.remove(&window_id) {
            // SAFETY: Detaches menu from HWND before destroying `HMENU`.
            unsafe {
                if hwnd != 0 {
                    let _ = SetMenu(hwnd as Hwnd, std::ptr::null_mut());
                    let _ = DrawMenuBar(hwnd as Hwnd);
                }
                if menu.hmenu != 0 {
                    let _ = DestroyMenu(menu.hmenu as Hmenu);
                }
            }
        }
    }

    pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        let has_bound_windows = !self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .bound_windows
            .is_empty();
        Ok(DesktopMenuCapabilities {
            has_app_menu_bar: false,
            has_window_menu_bar: has_bound_windows,
            has_native_context_menu: true,
            has_system_tray: true,
        })
    }

    pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn set_window_menu(
        &self,
        window_id: u64,
        items: Vec<MenuItemSpec>,
    ) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(&hwnd) = st.bound_windows.get(&window_id) else {
            return Err(ServiceError::Unsupported);
        };
        let built = build_win_menu(&items, false)?;
        let new_hmenu = built.hmenu;
        let old = st.window_menus.insert(window_id, built);
        // SAFETY: `hwnd` was explicitly registered via `bind_window_hwnd`.
        unsafe {
            let _ = SetMenu(hwnd as Hwnd, new_hmenu as Hmenu);
            let _ = DrawMenuBar(hwnd as Hwnd);
            if let Some(old_menu) = old
                && old_menu.hmenu != 0
            {
                let _ = DestroyMenu(old_menu.hmenu as Hmenu);
            }
        }
        Ok(())
    }

    pub fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        validate_menu_item_patch(&patch).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut found = false;
        let bound_windows = st.bound_windows.clone();
        for (&wid, menu) in &mut st.window_menus {
            if apply_win_patch(menu, &patch) {
                if let Some(&hwnd) = bound_windows.get(&wid)
                    && hwnd != 0
                {
                    // SAFETY: Redraws menu bar for the bound top-level Win32 window.
                    unsafe {
                        let _ = DrawMenuBar(hwnd as Hwnd);
                    }
                }
                found = true;
            }
        }
        for tray in st.trays.values_mut() {
            if let Some(item) = tray.menu_items.iter_mut().find(|i| i.id == patch.item_id) {
                if let Some(ref label) = patch.label {
                    item.label.clone_from(label);
                }
                if let Some(enabled) = patch.enabled {
                    item.enabled = enabled;
                }
                if let Some(checked) = patch.checked {
                    item.checked = checked;
                }
                found = true;
            }
        }
        if found {
            Ok(())
        } else {
            Err(ServiceError::NotFound)
        }
    }

    pub fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        let msg_hwnd = self.ensure_message_window()?;
        let req_id = req.request_id;
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.pending_context_menus.push_back(req);
        }
        // SAFETY: Posts to our dedicated `HWND_MESSAGE` helper window so `TrackPopupMenuEx` runs
        // at top-level `WndProc` without blocking `SurfaceRuntime::tick()` or holding `self.state`.
        let posted = unsafe { PostMessageW(msg_hwnd, WM_NVE_SHOW_CONTEXT_MENU, 0, 0) };
        if posted == 0 {
            let sink = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(pos) = st
                    .pending_context_menus
                    .iter()
                    .position(|r| r.request_id == req_id)
                {
                    let _ = st.pending_context_menus.remove(pos);
                }
                st.event_sink
            };
            if let Some(s) = sink {
                let _ = emit_desktop_menu_context_menu_closed(s, SurfaceToken::NULL, req_id);
            }
            return Err(ServiceError::InternalError("PostMessageW failed".to_owned()));
        }
        Ok(())
    }

    pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        let msg_hwnd = self.ensure_message_window()?;
        let new_hicon = if !spec.icon_rgba.is_empty() {
            create_win_icon_rgba(spec.icon_width, spec.icon_height, &spec.icon_rgba)
        } else {
            std::ptr::null_mut()
        };
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let is_existing = st.trays.contains_key(&spec.tray_id);
        let mut nid = zeroed_notify_icon(msg_hwnd, spec.tray_id);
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

        // SAFETY: Always binds `NOTIFYICONDATAW` to our permanent `HWND_MESSAGE` helper window.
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
            return Err(ServiceError::Unsupported);
        }
        if let Some(old) = st.trays.insert(
            spec.tray_id,
            OwnedWinTray {
                hwnd: msg_hwnd as usize,
                hicon: new_hicon as usize,
                menu_items: spec.menu_items,
            },
        ) && old.hicon != 0
        {
            // SAFETY: Releases replaced `HICON`.
            unsafe {
                let _ = DestroyIcon(old.hicon as Hicon);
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
        // SAFETY: Removes shell notify icon and destroys owned `HICON`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
            if removed.hicon != 0 {
                let _ = DestroyIcon(removed.hicon as Hicon);
            }
        }
        Ok(())
    }

    fn ensure_message_window(&self) -> Result<Hwnd, ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.msg_hwnd != 0 {
            return Ok(st.msg_hwnd as Hwnd);
        }
        let class_name = to_wide_nul("NveRustDesktopMenuMsgWin");
        // SAFETY: Registers a private `HWND_MESSAGE` window class and attaches a cloned `Arc`
        // pointer in `GWLP_USERDATA` (reclaimed in `Drop` when `DestroyWindow` runs).
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(nve_win_desktop_menu_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: std::ptr::null_mut(),
                h_cursor: std::ptr::null_mut(),
                hbr_background: std::ptr::null_mut(),
                lpsz_menu_name: std::ptr::null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: std::ptr::null_mut(),
            };
            let _ = RegisterClassExW(&wc);
            let w = CreateWindowExW(
                0,
                class_name.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null_mut(),
            );
            if !w.is_null() {
                let state_ptr = Arc::into_raw(Arc::clone(&self.state)) as isize;
                let _ = SetWindowLongPtrW(w, GWLP_USERDATA, state_ptr);
            }
            w
        };
        if hwnd.is_null() {
            return Err(ServiceError::Unsupported);
        }
        st.msg_hwnd = hwnd as usize;
        Ok(hwnd)
    }
}

unsafe extern "system" fn nve_win_desktop_menu_wnd_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    // SAFETY: `GWLP_USERDATA` holds a valid `Arc<Mutex<NativeWinState>>` cleared before `DestroyWindow`.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if raw == 0 {
        // SAFETY: Forwards unattached messages to `DefWindowProcW`.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: Borrow without decrementing refcount (`Drop` owns the `Arc::from_raw`).
    let state_mutex = unsafe { &*(raw as *const Mutex<NativeWinState>) };

    match msg {
        WM_NVE_SHOW_CONTEXT_MENU => {
            let (req, target_hwnd, sink) = {
                let mut st = state_mutex.lock().unwrap_or_else(|e| e.into_inner());
                let Some(r) = st.pending_context_menus.pop_front() else {
                    return 0;
                };
                let win_hwnd = st.bound_windows.get(&r.window_id).copied().unwrap_or(0);
                (r, win_hwnd as Hwnd, st.event_sink)
            };
            if let Ok(built) = build_win_menu(&req.items, true) {
                // SAFETY: Runs `TrackPopupMenuEx` on the UI message loop without holding any mutex.
                let chosen_cmd = unsafe {
                    let mut pt = Point {
                        x: req.x.round() as i32,
                        y: req.y.round() as i32,
                    };
                    if !target_hwnd.is_null() {
                        let dpi = GetDpiForWindow(target_hwnd);
                        if dpi > 0 {
                            pt.x = ((req.x * dpi as f32) / 96.0).round() as i32;
                            pt.y = ((req.y * dpi as f32) / 96.0).round() as i32;
                        }
                        let _ = ClientToScreen(target_hwnd, &mut pt);
                    } else {
                        let _ = GetCursorPos(&mut pt);
                    }
                    let _ = SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenuEx(
                        built.hmenu as Hmenu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                        pt.x,
                        pt.y,
                        hwnd,
                        std::ptr::null(),
                    );
                    let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
                    let _ = DestroyMenu(built.hmenu as Hmenu);
                    cmd
                };
                if chosen_cmd > 0
                    && let Some(&item_id) = built.cmd_to_item.get(&(chosen_cmd as u16))
                    && let Some(s) = sink
                {
                    let _ = emit_desktop_menu_menu_action(
                        s,
                        SurfaceToken::NULL,
                        MenuEventSource::ContextMenu,
                        req.window_id,
                        item_id,
                    );
                }
            }
            if let Some(s) = sink {
                let _ = emit_desktop_menu_context_menu_closed(s, SurfaceToken::NULL, req.request_id);
            }
            0
        }
        WM_NVE_TRAY_CALLBACK => {
            let tray_id = wparam as u32;
            let event_msg = (lparam as usize & 0xFFFF) as u32;
            let trigger = match event_msg {
                WM_LBUTTONUP => Some(TrayTrigger::LeftClick),
                WM_LBUTTONDBLCLK => Some(TrayTrigger::DoubleClick),
                WM_RBUTTONUP | WM_CONTEXTMENU => Some(TrayTrigger::RightClick),
                _ => None,
            };
            let Some(trigger) = trigger else {
                return 0;
            };
            let mut pt = Point { x: 0, y: 0 };
            // SAFETY: Queries cursor screen coordinates on the UI thread.
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            let (sink, tray_items) = {
                let st = state_mutex.lock().unwrap_or_else(|e| e.into_inner());
                let items = if trigger == TrayTrigger::RightClick {
                    st.trays.get(&tray_id).map(|t| t.menu_items.clone())
                } else {
                    None
                };
                (st.event_sink, items)
            };
            if let Some(s) = sink {
                let _ = emit_desktop_menu_tray_activated(
                    s,
                    SurfaceToken::NULL,
                    tray_id,
                    trigger,
                    pt.x as f32,
                    pt.y as f32,
                );
            }
            if let Some(items) = tray_items
                && !items.is_empty()
                && let Ok(built) = build_win_menu(&items, true)
            {
                // SAFETY: Uses an ephemeral popup `HMENU` copy so concurrent `set_tray_icon` or
                // `remove_tray_icon` calls never destroy the `HMENU` under `TrackPopupMenuEx`.
                let chosen_cmd = unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenuEx(
                        built.hmenu as Hmenu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                        pt.x,
                        pt.y,
                        hwnd,
                        std::ptr::null(),
                    );
                    let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
                    let _ = DestroyMenu(built.hmenu as Hmenu);
                    cmd
                };
                if chosen_cmd > 0
                    && let Some(&item_id) = built.cmd_to_item.get(&(chosen_cmd as u16))
                {
                    let live_sink = {
                        let mut st = state_mutex.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(tray) = st.trays.get_mut(&tray_id) {
                            toggle_item_state(&mut tray.menu_items, item_id);
                        }
                        st.event_sink
                    };
                    if let Some(s) = live_sink {
                        let _ = emit_desktop_menu_menu_action(
                            s,
                            SurfaceToken::NULL,
                            MenuEventSource::TrayMenu,
                            0,
                            item_id,
                        );
                    }
                }
            }
            0
        }
        // SAFETY: Delegates all other window messages to `DefWindowProcW`.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn toggle_item_state(items: &mut [MenuItemSpec], item_id: u32) {
    let Some(idx) = items.iter().position(|i| i.id == item_id) else {
        return;
    };
    let kind = items[idx].kind;
    let parent_id = items[idx].parent_id;
    let radio_group = items[idx].radio_group;
    match kind {
        MenuItemKind::Checkbox => items[idx].checked = !items[idx].checked,
        MenuItemKind::Radio if radio_group != 0 => {
            for item in items.iter_mut() {
                if item.kind == MenuItemKind::Radio
                    && item.parent_id == parent_id
                    && item.radio_group == radio_group
                {
                    item.checked = item.id == item_id;
                }
            }
        }
        _ => {}
    }
}
