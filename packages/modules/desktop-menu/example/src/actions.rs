//! Direct-FFI desktop menu actions shared by `DesktopMenuShowcaseApp` buttons and effects.

use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_desktop_menu::{
    DesktopMenuBackend as _, DirectDesktopMenuClient, MenuItemPatch, TrayIconPatch,
};
use nativeview_reactive::LocalSignal;

use crate::state::{
    build_app_menu_tree, build_context_menu_request, build_tray_icon_spec, build_window_menu_tree,
    next_accelerator_platform, platform_name, AcceleratorProbe, DesktopMenuShowcaseState,
    ACCELERATOR_PRESETS, ITEM_FILE_AUTOSAVE, ITEM_FILE_SAVE, SHOWCASE_TRAY_ID,
    SHOWCASE_WINDOW_SURFACE_ID, TRAY_TITLE_CYCLE,
};

/// Resolves a live [`DirectDesktopMenuClient`] from `host` without subscribing.
pub fn resolve_desktop_menu_client(host: &DirectHostHandle) -> Option<DirectDesktopMenuClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectDesktopMenuClient::from_env(env, Arc::clone(host.local_async())) }
}

fn record_error(state: LocalSignal<DesktopMenuShowcaseState>, op: &str, msg: String) {
    let mut cur = state.peek();
    cur.last_op = op.to_owned();
    cur.status_line = format!("Status: {msg}");
    cur.has_error = true;
    state.set(cur);
}

fn record_status(state: LocalSignal<DesktopMenuShowcaseState>, op: &str, status: NvModStatus) {
    record_error(state, op, format!("{status:?}"));
}

fn record_unbound(state: LocalSignal<DesktopMenuShowcaseState>, op: &str) {
    record_error(
        state,
        op,
        "DesktopMenu Direct-FFI host not bound".to_owned(),
    );
}

/// Queries `DirectDesktopMenuClient::capabilities` and updates `state`.
pub fn probe_capabilities(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
    op_label: &str,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, op_label);
        return;
    };
    match client.capabilities() {
        Ok(caps) => {
            let mut cur = state.peek();
            cur.capabilities = Some(caps);
            cur.last_op = op_label.to_owned();
            cur.status_line = "Status: OK".to_owned();
            cur.has_error = false;
            state.set(cur);
        }
        Err(status) => record_status(state, op_label, status),
    }
}

/// Installs the validated app menu bar built with [`nativeview_desktop_menu::MenuBuilder`].
pub fn install_app_menu(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Set App Menu");
        return;
    };
    let cur = state.peek();
    let tree = match build_app_menu_tree(cur.autosave_checked, cur.save_enabled) {
        Ok(t) => t,
        Err(status) => {
            record_status(state, "Set App Menu", status);
            return;
        }
    };
    let count = tree.len();
    match client.set_app_menu(tree.into_items()) {
        Ok(()) => {
            let mut next = cur;
            next.app_menu_items = count;
            next.last_op = "App Menu Set".to_owned();
            next.status_line = format!("Status: installed {count} app menu items");
            next.has_error = false;
            state.set(next);
        }
        Err(status) => record_status(state, "Set App Menu", status),
    }
}

/// Installs a per-window menu bar on [`SHOWCASE_WINDOW_SURFACE_ID`].
pub fn install_window_menu(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Set Window Menu");
        return;
    };
    let tree = match build_window_menu_tree() {
        Ok(t) => t,
        Err(status) => {
            record_status(state, "Set Window Menu", status);
            return;
        }
    };
    let count = tree.len();
    match client.set_window_menu(SHOWCASE_WINDOW_SURFACE_ID, tree.into_items()) {
        Ok(()) => {
            let mut next = state.peek();
            next.window_menu_items = count;
            next.last_op = "Window Menu Set".to_owned();
            next.status_line =
                format!("Status: installed {count} window menu items on surface #{SHOWCASE_WINDOW_SURFACE_ID}");
            next.has_error = false;
            state.set(next);
        }
        Err(status) => record_status(state, "Set Window Menu", status),
    }
}

/// Patches the live `Auto-Save` checkbox item via O(1) `DirectDesktopMenuClient::update_item`.
pub fn toggle_autosave_item(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Patch Auto-Save");
        return;
    };
    let cur = state.peek();
    let next_checked = !cur.autosave_checked;
    let label = if next_checked {
        "Auto-Save (On)".to_owned()
    } else {
        "Auto-Save (Off)".to_owned()
    };
    let patch = MenuItemPatch {
        item_id: ITEM_FILE_AUTOSAVE,
        label: Some(label),
        enabled: None,
        checked: Some(next_checked),
    };
    match client.update_item(patch) {
        Ok(()) => {
            let mut next = cur;
            next.autosave_checked = next_checked;
            next.last_op = "Patched Auto-Save".to_owned();
            next.status_line = format!(
                "Status: patched item #{ITEM_FILE_AUTOSAVE} checked={next_checked}"
            );
            next.has_error = false;
            state.set(next);
        }
        Err(status) => record_status(state, "Patch Auto-Save", status),
    }
}

/// Patches the live `Save` action item's `enabled` flag via O(1) `DirectDesktopMenuClient::update_item`.
pub fn toggle_save_enabled(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Patch Save Enabled");
        return;
    };
    let cur = state.peek();
    let next_enabled = !cur.save_enabled;
    let patch = MenuItemPatch {
        item_id: ITEM_FILE_SAVE,
        label: None,
        enabled: Some(next_enabled),
        checked: None,
    };
    match client.update_item(patch) {
        Ok(()) => {
            let mut next = cur;
            next.save_enabled = next_enabled;
            next.last_op = "Patched Save".to_owned();
            next.status_line =
                format!("Status: patched item #{ITEM_FILE_SAVE} enabled={next_enabled}");
            next.has_error = false;
            state.set(next);
        }
        Err(status) => record_status(state, "Patch Save Enabled", status),
    }
}

/// Dispatches a non-blocking popup context menu request via `DirectDesktopMenuClient::show_context_menu`.
pub fn trigger_context_menu(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Show Context Menu");
        return;
    };
    let cur = state.peek();
    let next_req_id = cur.context_requests_sent.saturating_add(1);
    let x = 160.0 + ((next_req_id % 4) as f32) * 24.0;
    let y = 120.0 + ((next_req_id % 3) as f32) * 18.0;
    let req = match build_context_menu_request(next_req_id, x, y) {
        Ok(r) => r,
        Err(status) => {
            record_status(state, "Show Context Menu", status);
            return;
        }
    };
    match client.show_context_menu(req) {
        Ok(()) => {
            let mut next = cur;
            next.context_requests_sent = next_req_id;
            next.last_op = "Context Menu Shown".to_owned();
            next.status_line = format!("Status: context request #{next_req_id} at ({x:.0}, {y:.0})");
            next.has_error = false;
            state.set(next);
        }
        Err(status) => record_status(state, "Show Context Menu", status),
    }
}

/// Creates/replaces tray icon #1 with a monochrome 4×4 template icon and tray menu.
pub fn install_tray_icon(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Set Tray Icon");
        return;
    };
    let spec = match build_tray_icon_spec() {
        Ok(s) => s,
        Err(status) => {
            record_status(state, "Set Tray Icon", status);
            return;
        }
    };
    let title = spec.title.clone();
    match client.set_tray_icon(spec) {
        Ok(()) => {
            let mut next = state.peek();
            next.tray_installed = true;
            next.tray_visible = true;
            next.tray_title = title;
            next.tray_cycle_idx = 0;
            match client.get_tray_anchor_rect(SHOWCASE_TRAY_ID) {
                Ok(anchor) => {
                    next.tray_anchor = anchor;
                    next.last_op = "Tray Installed".to_owned();
                    next.status_line = format!("Status: tray #{SHOWCASE_TRAY_ID} installed");
                    next.has_error = false;
                    state.set(next);
                }
                Err(status) => {
                    next.tray_anchor = None;
                    state.set(next);
                    record_status(state, "Set Tray Icon", status);
                }
            }
        }
        Err(status) => record_status(state, "Set Tray Icon", status),
    }
}

/// Cycles live tray title, tooltip, and visibility via O(1) `DirectDesktopMenuClient::update_tray_icon`.
pub fn cycle_tray_patch(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Update Tray Icon");
        return;
    };
    let cur = state.peek();
    let idx = cur.tray_cycle_idx % TRAY_TITLE_CYCLE.len();
    let (title, tooltip, visible) = TRAY_TITLE_CYCLE[idx];
    let patch = TrayIconPatch {
        tray_id: SHOWCASE_TRAY_ID,
        title: Some(title.to_owned()),
        tooltip: Some(tooltip.to_owned()),
        visible: Some(visible),
    };
    match client.update_tray_icon(patch) {
        Ok(()) => {
            let mut next = cur;
            next.tray_visible = visible;
            next.tray_title = title.to_owned();
            next.tray_cycle_idx = (idx + 1) % TRAY_TITLE_CYCLE.len();
            match client.get_tray_anchor_rect(SHOWCASE_TRAY_ID) {
                Ok(anchor) => {
                    next.tray_anchor = anchor;
                    next.last_op = "Tray Patched".to_owned();
                    next.status_line = format!(
                        "Status: tray #{SHOWCASE_TRAY_ID} title=\"{title}\" visible={visible}"
                    );
                    next.has_error = false;
                    state.set(next);
                }
                Err(status) => {
                    next.tray_anchor = None;
                    state.set(next);
                    record_status(state, "Update Tray Icon", status);
                }
            }
        }
        Err(status) => record_status(state, "Update Tray Icon", status),
    }
}

/// Queries the 28-byte POD [`nativeview_desktop_menu::TrayAnchorRect`] for tray icon #1.
pub fn query_tray_anchor(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Query Anchor");
        return;
    };
    match client.get_tray_anchor_rect(SHOWCASE_TRAY_ID) {
        Ok(anchor) => {
            let mut next = state.peek();
            next.tray_anchor = anchor;
            next.last_op = "Queried Anchor".to_owned();
            next.status_line = if anchor.is_some() {
                format!("Status: resolved anchor rect for tray #{SHOWCASE_TRAY_ID}")
            } else {
                format!("Status: tray #{SHOWCASE_TRAY_ID} has no visible anchor rect")
            };
            next.has_error = false;
            state.set(next);
        }
        Err(status) => record_status(state, "Query Anchor", status),
    }
}

/// Removes tray icon #1 via `DirectDesktopMenuClient::remove_tray_icon`.
pub fn remove_tray_icon(
    host: &DirectHostHandle,
    state: LocalSignal<DesktopMenuShowcaseState>,
) {
    let Some(client) = resolve_desktop_menu_client(host) else {
        record_unbound(state, "Remove Tray");
        return;
    };
    match client.remove_tray_icon(SHOWCASE_TRAY_ID) {
        Ok(()) => {
            let mut next = state.peek();
            next.tray_installed = false;
            next.tray_visible = false;
            next.tray_title = "(removed)".to_owned();
            next.tray_anchor = None;
            next.last_op = "Tray Removed".to_owned();
            next.status_line = format!("Status: removed tray #{SHOWCASE_TRAY_ID}");
            next.has_error = false;
            state.set(next);
        }
        Err(status) => record_status(state, "Remove Tray", status),
    }
}

/// Selects an accelerator preset by index and evaluates `Accelerator::parse` + `matches`.
pub fn select_accelerator_preset(
    state: LocalSignal<DesktopMenuShowcaseState>,
    preset_idx: usize,
) {
    let Some(&preset) = ACCELERATOR_PRESETS.get(preset_idx) else {
        return;
    };
    let mut next = state.peek();
    next.accel_preset_idx = preset_idx;
    next.accel_probe = AcceleratorProbe::evaluate(preset, next.accel_platform);
    next.last_op = "Tested Accelerator".to_owned();
    next.status_line = format!("Status: evaluated {}", preset.spec);
    next.has_error = false;
    state.set(next);
}

/// Cycles the target [`nativeview_desktop_menu::AcceleratorPlatform`] and re-evaluates the active preset.
pub fn cycle_accelerator_platform(state: LocalSignal<DesktopMenuShowcaseState>) {
    let mut next = state.peek();
    let platform = next_accelerator_platform(next.accel_platform);
    let idx = next.accel_preset_idx % ACCELERATOR_PRESETS.len();
    next.accel_platform = platform;
    next.accel_probe = AcceleratorProbe::evaluate(ACCELERATOR_PRESETS[idx], platform);
    next.last_op = "Switched Platform".to_owned();
    next.status_line = format!("Status: formatted accelerator for {}", platform_name(platform));
    next.has_error = false;
    state.set(next);
}
