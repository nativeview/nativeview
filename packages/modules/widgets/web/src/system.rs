//! `WebTableSystem` plugin for `nve.widget.style` and `nve.widget.action`.
//!
//! Applies Studio preview data attributes cleanly across both SSR (`write_ssr_attrs`) and live
//! DOM commits (`commit_node`) with stack-allocated hex formatting for `action_id` (zero heap
//! allocations) and symmetric attribute removal on update or table detach.

use nve_backend_web::html::write_attr;
use nve_backend_web::{WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem};
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use nve_widgets::{
    ImageAccentMode, WidgetAction, WidgetStyle, WIDGET_ACTION_OPENS_APP,
    WIDGET_ACTION_TAKES_TOGGLE_BOOL, WIDGET_STYLE_ACCENTABLE,
    WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_PRIVACY_SENSITIVE,
};

pub const ATTR_ACCENTABLE: &str = "data-nve-widget-accentable";
pub const ATTR_PRIVACY_SENSITIVE: &str = "data-nve-widget-privacy-sensitive";
pub const ATTR_CONTAINER_SHAPE: &str = "data-nve-widget-container-shape";
pub const ATTR_IMAGE_ACCENT: &str = "data-nve-widget-image-accent";
pub const ATTR_ACTION_ID: &str = "data-nve-widget-action-id";
pub const ATTR_ACTION_TOGGLE: &str = "data-nve-widget-action-toggle";
pub const ATTR_ACTION_OPENS_APP: &str = "data-nve-widget-action-opens-app";
pub const ATTR_ACTION_ROUTE: &str = "data-nve-widget-action-route";

/// `WebTableSystem` handling both [`WidgetStyle`] (`nve.widget.style`) and [`WidgetAction`]
/// (`nve.widget.action`) for Web/SSR Studio previews.
///
/// Register both slots onto a [`WebBackend`] in one call via [`WidgetWebSystem::register`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidgetWebSystem {
    /// Handles `nve.widget.style` (`data-nve-widget-accentable`, `data-nve-widget-privacy-sensitive`,
    /// `data-nve-widget-container-shape`, `data-nve-widget-image-accent`).
    #[default]
    Style,
    /// Handles `nve.widget.action` (`data-nve-widget-action-id`, `data-nve-widget-action-toggle`,
    /// `data-nve-widget-action-opens-app`, `data-nve-widget-action-route`).
    Action,
}

impl WidgetWebSystem {
    /// Returns the `nve.widget.style` system instance.
    #[inline]
    pub const fn style() -> Self {
        Self::Style
    }

    /// Returns the `nve.widget.action` system instance.
    #[inline]
    pub const fn action() -> Self {
        Self::Action
    }

    /// Registers both `nve.widget.style` and `nve.widget.action` systems on `backend`.
    pub fn register(backend: &mut WebBackend) {
        backend.register_table_system(Self::Style);
        backend.register_table_system(Self::Action);
    }

    /// Registers both `nve.widget.style` and `nve.widget.action` systems in `registry`.
    pub fn register_in(registry: &mut WebTableRegistry) {
        registry.register(Self::Style);
        registry.register(Self::Action);
    }
}

/// Formats `value` as 16 lowercase hexadecimal ASCII digits on the stack (zero heap allocations).
#[inline]
pub fn format_hex_u64_stack(value: u64) -> [u8; 16] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 16];
    let mut i = 0usize;
    while i < 16 {
        let shift = (15 - i) * 4;
        buf[i] = HEX[((value >> shift) & 0xF) as usize];
        i += 1;
    }
    buf
}

#[inline]
const fn image_accent_attr_value(mode: ImageAccentMode) -> Option<&'static str> {
    match mode {
        ImageAccentMode::Auto => None,
        ImageAccentMode::FullColor => Some("full-color"),
        ImageAccentMode::Desaturated => Some("desaturated"),
        ImageAccentMode::Accented => Some("accented"),
        ImageAccentMode::AccentedDesaturated => Some("accented-desaturated"),
    }
}

#[inline]
fn sync_bool_attr(ctx: &mut WebSystemCommitCtx<'_>, node: NodeId, name: &str, active: bool) {
    if active {
        ctx.set_attr(node, name, "true");
    } else {
        ctx.remove_attr(node, name);
    }
}

#[inline]
fn sync_opt_attr(ctx: &mut WebSystemCommitCtx<'_>, node: NodeId, name: &str, val: Option<&str>) {
    if let Some(v) = val {
        ctx.set_attr(node, name, v);
    } else {
        ctx.remove_attr(node, name);
    }
}

impl WebTableSystem for WidgetWebSystem {
    fn slot(&self) -> TableSlot {
        match self {
            Self::Style => WidgetStyle::slot(),
            Self::Action => WidgetAction::slot(),
        }
    }

    fn priority(&self) -> u8 {
        110
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        match self {
            Self::Style => {
                let Some(row) = store.try_row::<WidgetStyle>(node) else {
                    return;
                };
                let flags = row.style_flags();
                if flags & WIDGET_STYLE_ACCENTABLE != 0 {
                    write_attr(ATTR_ACCENTABLE, "true", out);
                }
                if flags & WIDGET_STYLE_PRIVACY_SENSITIVE != 0 {
                    write_attr(ATTR_PRIVACY_SENSITIVE, "true", out);
                }
                if flags & WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE != 0 {
                    write_attr(ATTR_CONTAINER_SHAPE, "true", out);
                }
                if let Some(mode) = image_accent_attr_value(row.image_accent_mode()) {
                    write_attr(ATTR_IMAGE_ACCENT, mode, out);
                }
            }
            Self::Action => {
                let Some(row) = store.try_row::<WidgetAction>(node) else {
                    return;
                };
                let hex = format_hex_u64_stack(row.action_id());
                if let Ok(hex_str) = core::str::from_utf8(&hex) {
                    write_attr(ATTR_ACTION_ID, hex_str, out);
                }
                let flags = row.action_flags();
                if flags & WIDGET_ACTION_TAKES_TOGGLE_BOOL != 0 {
                    write_attr(ATTR_ACTION_TOGGLE, "true", out);
                }
                if flags & WIDGET_ACTION_OPENS_APP != 0 {
                    write_attr(ATTR_ACTION_OPENS_APP, "true", out);
                }
                let route = row.route();
                if !route.is_empty() {
                    write_attr(ATTR_ACTION_ROUTE, route, out);
                }
            }
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        match self {
            Self::Style => {
                let Some(row) = store.try_row::<WidgetStyle>(node) else {
                    return;
                };
                let flags = row.style_flags();
                sync_bool_attr(ctx, node, ATTR_ACCENTABLE, flags & WIDGET_STYLE_ACCENTABLE != 0);
                sync_bool_attr(
                    ctx,
                    node,
                    ATTR_PRIVACY_SENSITIVE,
                    flags & WIDGET_STYLE_PRIVACY_SENSITIVE != 0,
                );
                sync_bool_attr(
                    ctx,
                    node,
                    ATTR_CONTAINER_SHAPE,
                    flags & WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE != 0,
                );
                sync_opt_attr(
                    ctx,
                    node,
                    ATTR_IMAGE_ACCENT,
                    image_accent_attr_value(row.image_accent_mode()),
                );
            }
            Self::Action => {
                let Some(row) = store.try_row::<WidgetAction>(node) else {
                    return;
                };
                let hex = format_hex_u64_stack(row.action_id());
                if let Ok(hex_str) = core::str::from_utf8(&hex) {
                    ctx.set_attr(node, ATTR_ACTION_ID, hex_str);
                }
                let flags = row.action_flags();
                sync_bool_attr(
                    ctx,
                    node,
                    ATTR_ACTION_TOGGLE,
                    flags & WIDGET_ACTION_TAKES_TOGGLE_BOOL != 0,
                );
                sync_bool_attr(
                    ctx,
                    node,
                    ATTR_ACTION_OPENS_APP,
                    flags & WIDGET_ACTION_OPENS_APP != 0,
                );
                let route = row.route();
                sync_opt_attr(ctx, node, ATTR_ACTION_ROUTE, (!route.is_empty()).then_some(route));
            }
        }
    }
}
