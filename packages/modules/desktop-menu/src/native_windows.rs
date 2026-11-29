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
#[path = "native_windows_proc.rs"]
mod proc;

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::win32_str::to_wide_nul;
use nve_host_services::ServiceError;

use crate::{
    emit_desktop_menu_context_menu_closed, validate_context_menu_request, validate_menu_item_patch,
    validate_menu_items, validate_tray_icon_spec, validate_tray_id, ContextMenuRequest,
    DesktopMenuCapabilities, MenuItemPatch, MenuItemSpec, TrayIconSpec,
};
use ffi::{
    apply_win_patch, build_win_menu, create_win_icon_rgba, remove_window_subclass,
    set_window_subclass, zeroed_notify_icon, CreateWindowExW, DestroyIcon, DestroyMenu,
    DestroyWindow, DrawMenuBar, GetCurrentThreadId, GetModuleHandleW, GetWindowThreadProcessId,
    Hicon, Hmenu, Hwnd, OwnedWinMenu, PostMessageW, RegisterClassExW, SetMenu, SetWindowLongPtrW,
    Shell_NotifyIconW, WndClassExW, GWLP_USERDATA, HWND_MESSAGE, NIF_ICON, NIF_MESSAGE, NIF_TIP,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, WM_CLOSE,
};
use proc::{nve_win_bound_window_subclass_proc, nve_win_desktop_menu_wnd_proc};

/// Custom Win32 message IDs (`WM_APP + 0x4E1..`) handled by `nve_win_desktop_menu_wnd_proc`.
pub const WM_NVE_SHOW_CONTEXT_MENU: u32 = 0x8000 + 0x4E1;
pub const WM_NVE_TRAY_CALLBACK: u32 = 0x8000 + 0x4E2;
const NVE_WIN_SUBCLASS_ID: usize = 0x4E56_454D;

struct BoundWin {
    hwnd: usize,
    tid: u32,
    subclass_ptr: usize,
}

struct OwnedWinTray {
    hwnd: usize,
    hicon: usize,
    menu_items: Vec<MenuItemSpec>,
}

struct NativeWinState {
    alive: bool,
    event_sink: Option<NveDirectEventSink>,
    msg_hwnd: usize,
    msg_hwnd_tid: u32,
    bound_windows: HashMap<u64, BoundWin>,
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
        let (bound_windows, window_menus, trays, msg_hwnd, msg_hwnd_tid) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let st = &mut *guard;
            st.alive = false;
            st.event_sink = None;
            st.pending_context_menus.clear();
            let bound = std::mem::take(&mut st.bound_windows);
            let menus = std::mem::take(&mut st.window_menus);
            let trays = std::mem::take(&mut st.trays);
            let mh = st.msg_hwnd;
            let mtid = st.msg_hwnd_tid;
            st.msg_hwnd = 0;
            st.msg_hwnd_tid = 0;
            (bound, menus, trays, mh, mtid)
        };
        // SAFETY: All Win32 calls execute after releasing `self.state` to avoid re-entrancy deadlocks.
        unsafe {
            let cur_tid = GetCurrentThreadId();
            for (wid, menu) in window_menus {
                if let Some(b) = bound_windows.get(&wid)
                    && b.hwnd != 0
                {
                    let _ = SetMenu(b.hwnd as Hwnd, std::ptr::null_mut());
                    let _ = DrawMenuBar(b.hwnd as Hwnd);
                }
                if menu.hmenu != 0 {
                    let _ = DestroyMenu(menu.hmenu as Hmenu);
                }
            }
            for (_, b) in bound_windows {
                if b.hwnd != 0
                    && b.tid == cur_tid
                    && remove_window_subclass(
                        b.hwnd as Hwnd,
                        Some(nve_win_bound_window_subclass_proc),
                        NVE_WIN_SUBCLASS_ID,
                    )
                    && b.subclass_ptr != 0
                {
                    let _ = Arc::from_raw(b.subclass_ptr as *const Mutex<NativeWinState>);
                }
            }
            for (tray_id, tray) in trays {
                let mut nid = zeroed_notify_icon(tray.hwnd as Hwnd, tray_id);
                let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
                if tray.hicon != 0 {
                    let _ = DestroyIcon(tray.hicon as Hicon);
                }
            }
            if msg_hwnd != 0 {
                // `WM_NCDESTROY` is the sole reclaimer of `GWLP_USERDATA`'s `Arc`.
                if cur_tid == msg_hwnd_tid {
                    let _ = DestroyWindow(msg_hwnd as Hwnd);
                } else {
                    let _ = PostMessageW(msg_hwnd as Hwnd, WM_CLOSE, 0, 0);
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
                msg_hwnd_tid: 0,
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

    /// Associates a logical `window_id` with a real top-level Win32 `HWND` and installs a
    /// stackable `comctl32` subclass so `WM_COMMAND` menu clicks route directly to `event_sink`.
    pub fn bind_window_hwnd(&self, window_id: u64, hwnd: *mut c_void) {
        if window_id == 0 || hwnd.is_null() {
            return;
        }
        // SAFETY: `SetWindowSubclass` is only valid on the thread that owns `hwnd`.
        let (owner_tid, cur_tid) = unsafe {
            (
                GetWindowThreadProcessId(hwnd, std::ptr::null_mut()),
                GetCurrentThreadId(),
            )
        };
        if owner_tid == 0 || owner_tid != cur_tid {
            return;
        }
        // Unbind `window_id` and any other `window_id` already bound to this same `hwnd` so
        // `SetWindowSubclass` never overwrites an existing `dwRefData` (`Arc` leak / stale entry).
        let stale_wids: Vec<u64> = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.alive {
                return;
            }
            st.bound_windows
                .iter()
                .filter_map(|(&wid, b)| {
                    (wid == window_id || b.hwnd == hwnd as usize).then_some(wid)
                })
                .collect()
        };
        for wid in stale_wids {
            self.unbind_window_hwnd(wid);
        }
        let state_ptr = Arc::into_raw(Arc::clone(&self.state)) as usize;
        // SAFETY: Installs `comctl32` window subclass on `hwnd`'s owning thread outside `self.state`
        // lock; `state_ptr` is reclaimed on `remove_window_subclass` (or `WM_NCDESTROY`).
        let ok = unsafe {
            set_window_subclass(
                hwnd,
                Some(nve_win_bound_window_subclass_proc),
                NVE_WIN_SUBCLASS_ID,
                state_ptr,
            )
        };
        if !ok {
            // SAFETY: Subclass was not installed; reclaim the cloned `Arc`.
            unsafe {
                let _ = Arc::from_raw(state_ptr as *const Mutex<NativeWinState>);
            }
            return;
        }
        let inserted = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.alive {
                st.bound_windows.insert(
                    window_id,
                    BoundWin {
                        hwnd: hwnd as usize,
                        tid: cur_tid,
                        subclass_ptr: state_ptr,
                    },
                );
                true
            } else {
                false
            }
        };
        if !inserted {
            // SAFETY: Roll back subclass if `Drop` raced with `bind_window_hwnd`.
            unsafe {
                if remove_window_subclass(
                    hwnd,
                    Some(nve_win_bound_window_subclass_proc),
                    NVE_WIN_SUBCLASS_ID,
                ) {
                    let _ = Arc::from_raw(state_ptr as *const Mutex<NativeWinState>);
                }
            }
        }
    }

    /// Removes a window binding, uninstalls its subclass, and detaches any attached `HMENU`.
    pub fn unbind_window_hwnd(&self, window_id: u64) {
        let (bound, menu) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                st.bound_windows.remove(&window_id),
                st.window_menus.remove(&window_id),
            )
        };
        // SAFETY: Runs Win32 detachment and subclass teardown strictly after dropping `self.state`.
        unsafe {
            if let Some(ref b) = bound
                && b.hwnd != 0
            {
                if menu.is_some() {
                    let _ = SetMenu(b.hwnd as Hwnd, std::ptr::null_mut());
                    let _ = DrawMenuBar(b.hwnd as Hwnd);
                }
                if GetCurrentThreadId() == b.tid
                    && remove_window_subclass(
                        b.hwnd as Hwnd,
                        Some(nve_win_bound_window_subclass_proc),
                        NVE_WIN_SUBCLASS_ID,
                    )
                    && b.subclass_ptr != 0
                {
                    let _ = Arc::from_raw(b.subclass_ptr as *const Mutex<NativeWinState>);
                }
            }
            if let Some(m) = menu
                && m.hmenu != 0
            {
                let _ = DestroyMenu(m.hmenu as Hmenu);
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
        {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.alive || !st.bound_windows.contains_key(&window_id) {
                return Err(ServiceError::Unsupported);
            }
        }
        let built = build_win_menu(&items, false)?;
        let new_hmenu = built.hmenu;
        let (hwnd, old) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(bound) = st.bound_windows.get(&window_id) else {
                drop(st);
                // SAFETY: Window was unbound before install; release newly built `HMENU`.
                unsafe {
                    if new_hmenu != 0 {
                        let _ = DestroyMenu(new_hmenu as Hmenu);
                    }
                }
                return Err(ServiceError::Unsupported);
            };
            let hwnd = bound.hwnd;
            let old = st.window_menus.insert(window_id, built);
            (hwnd, old)
        };
        // SAFETY: Runs `SetMenu`/`DrawMenuBar`/`DestroyMenu` strictly after releasing `self.state`.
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
        let (found, redraw_hwnds) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let st = &mut *guard;
            let mut found = false;
            let mut redraw = Vec::new();
            for (&wid, menu) in &mut st.window_menus {
                if apply_win_patch(menu, &patch) {
                    if let Some(b) = st.bound_windows.get(&wid)
                        && b.hwnd != 0
                    {
                        redraw.push(b.hwnd);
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
            (found, redraw)
        };
        for hwnd in redraw_hwnds {
            // SAFETY: Redraws menu bar outside `self.state` lock.
            unsafe {
                let _ = DrawMenuBar(hwnd as Hwnd);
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
        let posted = unsafe { PostMessageW(msg_hwnd, WM_NVE_SHOW_CONTEXT_MENU, req_id as usize, 0) };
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
        let (alive, is_existing) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (st.alive, st.trays.contains_key(&spec.tray_id))
        };
        if !alive {
            if !new_hicon.is_null() {
                // SAFETY: Releases locally constructed `HICON` when shutting down.
                unsafe {
                    let _ = DestroyIcon(new_hicon);
                }
            }
            return Err(ServiceError::Cancelled);
        }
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

        // SAFETY: Always invokes `Shell_NotifyIconW` outside `self.state` lock.
        let ok = unsafe {
            Shell_NotifyIconW(if is_existing { NIM_MODIFY } else { NIM_ADD }, &mut nid)
        };
        if ok == 0 {
            if !new_hicon.is_null() {
                // SAFETY: Releases locally constructed `HICON` after `Shell_NotifyIconW` failed.
                unsafe {
                    let _ = DestroyIcon(new_hicon);
                }
            }
            return Err(ServiceError::Unsupported);
        }
        let (rollback, old_hicon) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.alive {
                (true, 0usize)
            } else {
                let old = st.trays.insert(
                    spec.tray_id,
                    OwnedWinTray {
                        hwnd: msg_hwnd as usize,
                        hicon: new_hicon as usize,
                        menu_items: spec.menu_items,
                    },
                );
                (false, old.map_or(0, |o| o.hicon))
            }
        };
        if rollback {
            let mut del = zeroed_notify_icon(msg_hwnd, spec.tray_id);
            // SAFETY: Rolls back notify icon and `HICON` if `Drop` raced with `set_tray_icon`.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &mut del);
                if !new_hicon.is_null() {
                    let _ = DestroyIcon(new_hicon);
                }
            }
        } else if old_hicon != 0 {
            // SAFETY: Releases replaced `HICON` outside `self.state` lock.
            unsafe {
                let _ = DestroyIcon(old_hicon as Hicon);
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
        {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.alive {
                return Err(ServiceError::Cancelled);
            }
            if st.msg_hwnd != 0 {
                return Ok(st.msg_hwnd as Hwnd);
            }
        }
        let class_name = to_wide_nul("NveRustDesktopMenuMsgWin");
        // SAFETY: Creates our `HWND_MESSAGE` helper window outside `self.state` lock; `WM_NCDESTROY`
        // reclaims `GWLP_USERDATA`'s `Arc`.
        let (hwnd, tid) = unsafe {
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
            (w, GetCurrentThreadId())
        };
        if hwnd.is_null() {
            return Err(ServiceError::Unsupported);
        }
        let existing = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.alive {
                Some(0usize)
            } else if st.msg_hwnd != 0 {
                Some(st.msg_hwnd)
            } else {
                st.msg_hwnd = hwnd as usize;
                st.msg_hwnd_tid = tid;
                None
            }
        };
        if let Some(winner) = existing {
            // SAFETY: Destroys duplicate/post-drop window on creator thread (runs `WM_NCDESTROY`).
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return if winner != 0 {
                Ok(winner as Hwnd)
            } else {
                Err(ServiceError::Cancelled)
            };
        }
        Ok(hwnd)
    }
}

