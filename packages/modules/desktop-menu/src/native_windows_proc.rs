//! Win32 message-window `WndProc` and bound-window `comctl32` subclass callback for `native_windows.rs`.

use std::sync::{Arc, Mutex};

use nve_abi::SurfaceToken;

use crate::{
    emit_desktop_menu_context_menu_closed, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, MenuEventSource, MenuItemKind, MenuItemSpec, TrayTrigger,
};

use super::ffi::{
    build_win_menu, def_subclass_proc, remove_window_subclass, CheckMenuItem, ClientToScreen,
    DefWindowProcW, DestroyMenu, GetCursorPos, GetDpiForWindow, GetWindowLongPtrW, Hmenu, Hwnd,
    OwnedWinMenu, Point, PostMessageW, SetForegroundWindow, SetMenu, SetWindowLongPtrW,
    TrackPopupMenuEx, GWLP_USERDATA, MF_BYCOMMAND, MF_CHECKED, MF_UNCHECKED, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP,
};
use super::{
    NativeWinState, NVE_WIN_SUBCLASS_ID, WM_NVE_SHOW_CONTEXT_MENU, WM_NVE_TRAY_CALLBACK,
};

pub(super) unsafe extern "system" fn nve_win_desktop_menu_wnd_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if msg == WM_NCDESTROY {
        // SAFETY: Sole reclaimer of the strong `Arc` stored in `GWLP_USERDATA` at creation.
        let prev = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        if prev != 0 {
            // SAFETY: `prev` was produced by `Arc::into_raw` and atomically swapped to 0 above.
            unsafe {
                let _ = Arc::from_raw(prev as *const Mutex<NativeWinState>);
            }
        }
        // SAFETY: Forwards `WM_NCDESTROY` to default window procedure.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: Reads the `Arc<Mutex<NativeWinState>>` pointer installed at window creation.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if raw == 0 {
        // SAFETY: Window has no attached state; delegate to `DefWindowProcW`.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: Clone a strong `Arc` so `NativeWinState` cannot be freed even if `Drop` +
    // `WM_NCDESTROY` run concurrently or re-entrantly during modal `TrackPopupMenuEx`.
    let state_arc: Arc<Mutex<NativeWinState>> = unsafe {
        let ptr = raw as *const Mutex<NativeWinState>;
        Arc::increment_strong_count(ptr);
        Arc::from_raw(ptr)
    };

    match msg {
        WM_NVE_SHOW_CONTEXT_MENU => {
            let req_id = wparam as u64;
            let (req, target_hwnd) = {
                let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
                let taken = if req_id != 0 {
                    st.pending_context_menus
                        .iter()
                        .position(|r| r.request_id == req_id)
                        .and_then(|pos| st.pending_context_menus.remove(pos))
                } else {
                    st.pending_context_menus.pop_front()
                };
                let Some(r) = taken else {
                    return 0;
                };
                let win_hwnd = st.bound_windows.get(&r.window_id).map_or(0, |b| b.hwnd);
                (r, win_hwnd as Hwnd)
            };
            let mut chosen_item: Option<u32> = None;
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
                if chosen_cmd > 0 {
                    chosen_item = built.cmd_to_item.get(&(chosen_cmd as u16)).copied();
                }
            }
            // Re-read `event_sink` AFTER modal `TrackPopupMenuEx` completes (never use a stale sink).
            let live_sink = state_arc
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .event_sink;
            if let Some(s) = live_sink {
                if let Some(item_id) = chosen_item {
                    let _ = emit_desktop_menu_menu_action(
                        s,
                        SurfaceToken::NULL,
                        MenuEventSource::ContextMenu,
                        req.window_id,
                        item_id,
                    );
                }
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
            // SAFETY: Queries cursor screen position on the UI thread.
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            let (sink, tray_items) = {
                let st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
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
                // SAFETY: Uses an ephemeral popup `HMENU` copy so concurrent mutations never UAF.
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
                        let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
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

pub(super) unsafe extern "system" fn nve_win_bound_window_subclass_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _id_subclass: usize,
    ref_data: usize,
) -> isize {
    if ref_data == 0 {
        // SAFETY: No state attached; chain to next subclass / default procedure.
        return unsafe { def_subclass_proc(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: Clone a strong `Arc` while the subclass callback executes.
    let state_arc: Arc<Mutex<NativeWinState>> = unsafe {
        let ptr = ref_data as *const Mutex<NativeWinState>;
        Arc::increment_strong_count(ptr);
        Arc::from_raw(ptr)
    };
    if msg == WM_DESTROY {
        let detached_menu = {
            let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
            let wid = st
                .bound_windows
                .iter()
                .find_map(|(&id, b)| (b.hwnd == hwnd as usize).then_some(id));
            wid.and_then(|id| st.window_menus.remove(&id))
        };
        // SAFETY: Detach and destroy owned `HMENU` during `WM_DESTROY` BEFORE USER32 destroys
        // attached window menus between `WM_DESTROY` and `WM_NCDESTROY`, then chain onward.
        unsafe {
            if let Some(m) = detached_menu
                && m.hmenu != 0
            {
                let _ = SetMenu(hwnd, std::ptr::null_mut());
                let _ = DestroyMenu(m.hmenu as Hmenu);
            }
            return def_subclass_proc(hwnd, msg, wparam, lparam);
        }
    }
    if msg == WM_NCDESTROY {
        {
            let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
            let wid = st
                .bound_windows
                .iter()
                .find_map(|(&id, b)| (b.hwnd == hwnd as usize).then_some(id));
            if let Some(id) = wid {
                let _ = st.bound_windows.remove(&id);
                // Drop any late entry without calling `DestroyMenu`: USER32 already destroyed any
                // attached `HMENU` between `WM_DESTROY` and `WM_NCDESTROY`.
                let _ = st.window_menus.remove(&id);
            }
        }
        // SAFETY: Removes this subclass, reclaims its `Arc` if removed, and chains `WM_NCDESTROY`.
        unsafe {
            if remove_window_subclass(
                hwnd,
                Some(nve_win_bound_window_subclass_proc),
                NVE_WIN_SUBCLASS_ID,
            ) {
                let _ = Arc::from_raw(ref_data as *const Mutex<NativeWinState>);
            }
            return def_subclass_proc(hwnd, msg, wparam, lparam);
        }
    }
    if msg == WM_COMMAND && lparam == 0 {
        let cmd_id = (wparam & 0xFFFF) as u16;
        if cmd_id != 0 {
            let hit = {
                let mut guard = state_arc.lock().unwrap_or_else(|e| e.into_inner());
                let st = &mut *guard;
                let wid = st
                    .bound_windows
                    .iter()
                    .find_map(|(&id, b)| (b.hwnd == hwnd as usize).then_some(id));
                wid.and_then(|id| {
                    let menu = st.window_menus.get_mut(&id)?;
                    let item_id = *menu.cmd_to_item.get(&cmd_id)?;
                    toggle_window_menu_item(menu, item_id);
                    Some((id, item_id, st.event_sink))
                })
            };
            if let Some((window_id, item_id, live_sink)) = hit {
                if let Some(s) = live_sink {
                    let _ = emit_desktop_menu_menu_action(
                        s,
                        SurfaceToken::NULL,
                        MenuEventSource::WindowMenuBar,
                        window_id,
                        item_id,
                    );
                }
                return 0;
            }
        }
    }
    // SAFETY: Chains unhandled messages to the next subclass / default procedure.
    unsafe { def_subclass_proc(hwnd, msg, wparam, lparam) }
}

fn toggle_window_menu_item(menu: &mut OwnedWinMenu, item_id: u32) {
    let Some((kind, parent_id, radio_group)) = menu
        .items
        .get(&item_id)
        .map(|i| (i.kind, i.parent_id, i.radio_group))
    else {
        return;
    };
    let hmenu = menu.hmenu as Hmenu;
    match kind {
        MenuItemKind::Checkbox => {
            if let Some(item) = menu.items.get_mut(&item_id) {
                item.checked = !item.checked;
                if let Some(&cmd) = menu.item_to_cmd.get(&item_id) {
                    // SAFETY: Updates checkmark bit on the owned `HMENU` by 16-bit command ID.
                    unsafe {
                        let _ = CheckMenuItem(
                            hmenu,
                            u32::from(cmd),
                            MF_BYCOMMAND | if item.checked { MF_CHECKED } else { MF_UNCHECKED },
                        );
                    }
                }
            }
        }
        MenuItemKind::Radio if radio_group != 0 => {
            for item in menu.items.values_mut() {
                if item.kind == MenuItemKind::Radio
                    && item.parent_id == parent_id
                    && item.radio_group == radio_group
                {
                    item.checked = item.id == item_id;
                    if let Some(&cmd) = menu.item_to_cmd.get(&item.id) {
                        // SAFETY: Updates radio sibling checkmark bit on the owned `HMENU`.
                        unsafe {
                            let _ = CheckMenuItem(
                                hmenu,
                                u32::from(cmd),
                                MF_BYCOMMAND | if item.checked { MF_CHECKED } else { MF_UNCHECKED },
                            );
                        }
                    }
                }
            }
        }
        _ => {}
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
