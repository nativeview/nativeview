//! Opt-in runtime DevTools plugin (`devtools` feature) for `nativeview-desktop-menu`.
//!
//! Inspects active app/window menu bars and system tray items, displays recent menu/tray
//! activations, and provides 1-click `Trigger` simulation buttons plus headless `snapshot()` /
//! `invoke()` (`list_items`, `trigger_item`, `clear_log`).

mod recorder;
mod ui;

#[cfg(test)]
mod tests;

use nativeview_engine::devtools::{
    register_global_devtools_plugin, DevToolsPluginMeta, PluginActionDesc, PluginParamDesc,
    PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

use crate::{MenuItemSpec, PredefinedMenuRole};

use recorder::{
    is_triggerable_item, item_display_label, menu_item_kind_str, menu_source_str,
};
pub use recorder::{
    DesktopMenuDevToolsRecorder, DesktopMenuLogEntry, DesktopMenuLogKind, MenuTriggerInfo,
    MenusSnapshot, DEFAULT_MENU_LOG_CAPACITY,
};

/// Stable DevTools plugin identifier for desktop menus & tray inspection.
pub const DESKTOP_MENU_DEVTOOLS_PLUGIN_ID: &str = "nv.desktop_menu";

/// Builds the runtime [`ViewDevToolsPlugin`] for `nativeview-desktop-menu` (`"nv.desktop_menu"`).
#[must_use]
pub fn desktop_menu_devtools_plugin(recorder: DesktopMenuDevToolsRecorder) -> ViewDevToolsPlugin {
    let ui_rec = recorder.clone();
    let snap_rec = recorder.clone();
    let act_rec = recorder;

    ViewDevToolsPlugin::new(plugin_meta(), move |ctx| ui::build_view(ctx, ui_rec.clone()))
        .with_snapshot(move |_ctx| build_snapshot(&snap_rec))
        .with_action_handler(move |action, args, _ctx| handle_action(&act_rec, action, args))
}

/// Registers the `"nv.desktop_menu"` DevTools plugin globally on the current UI thread.
pub fn register_desktop_menu_devtools_plugin(recorder: DesktopMenuDevToolsRecorder) {
    register_global_devtools_plugin(DESKTOP_MENU_DEVTOOLS_PLUGIN_ID, move || {
        Box::new(desktop_menu_devtools_plugin(recorder.clone()))
    });
}

fn plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: DESKTOP_MENU_DEVTOOLS_PLUGIN_ID.to_owned(),
        title: "Menus & Tray".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "list_items".to_owned(),
                description: "Lists all active app, window, and tray menu items".to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "trigger_item".to_owned(),
                description: "Simulates clicking an active enabled menu item by its numeric id"
                    .to_owned(),
                params: vec![PluginParamDesc {
                    name: "id".to_owned(),
                    kind: "int".to_owned(),
                    required: true,
                    description: "Non-zero menu item ID".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "clear_log".to_owned(),
                description: "Clears the recent menu/tray activation log".to_owned(),
                params: vec![],
            },
        ],
    }
}

fn menu_item_value(item: &MenuItemSpec, source: &str, surface_id: u32) -> PluginValue {
    PluginValue::map([
        ("id", PluginValue::Int(i64::from(item.id))),
        ("parent_id", PluginValue::Int(i64::from(item.parent_id))),
        ("source", PluginValue::str(source)),
        ("surface_id", PluginValue::Int(i64::from(surface_id))),
        ("kind", PluginValue::str(menu_item_kind_str(item.kind))),
        (
            "role",
            if item.role == PredefinedMenuRole::None {
                PluginValue::Null
            } else {
                PluginValue::str(format!("{:?}", item.role))
            },
        ),
        ("label", PluginValue::str(item_display_label(item))),
        ("accelerator", PluginValue::str(item.accelerator.clone())),
        ("enabled", PluginValue::Bool(item.enabled)),
        ("checked", PluginValue::Bool(item.checked)),
        ("radio_group", PluginValue::Int(i64::from(item.radio_group))),
        ("triggerable", PluginValue::Bool(is_triggerable_item(item))),
    ])
}

fn build_snapshot(recorder: &DesktopMenuDevToolsRecorder) -> PluginValue {
    let snap = recorder.menus_snapshot();
    let log = recorder.log();

    let app_items: Vec<PluginValue> = snap
        .app_menu
        .iter()
        .map(|i| menu_item_value(i, "app_menu", 0))
        .collect();
    let win_menus: Vec<PluginValue> = snap
        .window_menus
        .iter()
        .map(|(sid, items)| {
            PluginValue::map([
                ("surface_id", PluginValue::Int(i64::from(*sid))),
                (
                    "items",
                    PluginValue::list(items.iter().map(|i| menu_item_value(i, "window_menu", *sid))),
                ),
            ])
        })
        .collect();
    let trays: Vec<PluginValue> = snap
        .tray_icons
        .iter()
        .map(|t| {
            PluginValue::map([
                ("tray_id", PluginValue::Int(i64::from(t.tray_id))),
                ("title", PluginValue::str(t.title.clone())),
                ("tooltip", PluginValue::str(t.tooltip.clone())),
                ("visible", PluginValue::Bool(t.visible)),
                ("menu_on_left_click", PluginValue::Bool(t.menu_on_left_click)),
                (
                    "menu_items",
                    PluginValue::list(
                        t.menu_items
                            .iter()
                            .map(|i| menu_item_value(i, "tray_menu", t.tray_id)),
                    ),
                ),
            ])
        })
        .collect();
    let log_vals: Vec<PluginValue> = log
        .iter()
        .map(|e| {
            PluginValue::map([
                ("seq", PluginValue::Int(e.seq as i64)),
                ("kind", PluginValue::str(e.kind.as_str())),
                (
                    "source",
                    match e.source {
                        Some(s) => PluginValue::str(menu_source_str(s)),
                        None => PluginValue::Null,
                    },
                ),
                (
                    "item_id",
                    match e.item_id {
                        Some(id) => PluginValue::Int(i64::from(id)),
                        None => PluginValue::Null,
                    },
                ),
                ("label", PluginValue::str(e.label.clone())),
                ("simulated", PluginValue::Bool(e.simulated)),
                ("detail", PluginValue::str(e.detail.clone())),
            ])
        })
        .collect();

    PluginValue::map([
        (
            "counts",
            PluginValue::map([
                ("app_items", PluginValue::Int(app_items.len() as i64)),
                ("window_menus", PluginValue::Int(win_menus.len() as i64)),
                ("tray_icons", PluginValue::Int(trays.len() as i64)),
                ("log_entries", PluginValue::Int(log_vals.len() as i64)),
            ]),
        ),
        ("app_menu", PluginValue::List(app_items)),
        ("window_menus", PluginValue::List(win_menus)),
        ("tray_icons", PluginValue::List(trays)),
        ("log", PluginValue::List(log_vals)),
    ])
}

fn handle_action(
    recorder: &DesktopMenuDevToolsRecorder,
    action: &str,
    args: &[(String, PluginValue)],
) -> Result<PluginValue, String> {
    match action {
        "list_items" => {
            let snap = recorder.menus_snapshot();
            let mut flat = Vec::new();
            for item in &snap.app_menu {
                flat.push(menu_item_value(item, "app_menu", 0));
            }
            for (sid, items) in &snap.window_menus {
                for item in items {
                    flat.push(menu_item_value(item, "window_menu", *sid));
                }
            }
            for tray in &snap.tray_icons {
                for item in &tray.menu_items {
                    flat.push(menu_item_value(item, "tray_menu", tray.tray_id));
                }
            }
            let count = flat.len() as i64;
            Ok(PluginValue::map([
                ("count", PluginValue::Int(count)),
                ("items", PluginValue::List(flat)),
            ]))
        }
        "trigger_item" => {
            let raw_val = args
                .iter()
                .find(|(k, _)| k == "id")
                .map(|(_, v)| v)
                .ok_or_else(|| "missing required `id` argument".to_owned())?;
            let id = match raw_val {
                PluginValue::Int(n) => {
                    u32::try_from(*n).map_err(|_| format!("invalid menu item id `{n}`"))?
                }
                PluginValue::Str(s) => s
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("invalid menu item id `{s}`"))?,
                _ => return Err("`id` must be a positive integer".to_owned()),
            };
            if id == 0 {
                return Err("`id` must be non-zero".to_owned());
            }
            let info = recorder.trigger_item(id)?;
            Ok(PluginValue::map([
                ("triggered", PluginValue::Bool(true)),
                ("seq", PluginValue::Int(info.seq as i64)),
                ("item_id", PluginValue::Int(i64::from(info.item_id))),
                ("source", PluginValue::str(menu_source_str(info.source))),
                ("surface_id", PluginValue::Int(i64::from(info.surface_id))),
                ("label", PluginValue::str(info.label)),
            ]))
        }
        "clear_log" => {
            recorder.clear_log();
            Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
        }
        other => Err(format!("unknown desktop-menu devtools action `{other}`")),
    }
}
