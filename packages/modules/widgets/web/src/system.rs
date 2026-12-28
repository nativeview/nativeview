//! `WebTableSystem` plugin for `nv.widget.style` and `nv.widget.action`.
//!
//! Applies Studio preview data attributes cleanly across both SSR (`write_ssr_attrs`) and live
//! DOM commits (`commit_node`) with stack-allocated hex formatting for `action_id` (zero heap
//! allocations) and symmetric attribute removal on update or table detach.

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_widgets::{
    ImageAccentMode, WidgetAction, WidgetAnimCurve, WidgetContentTransition,
    WidgetPresenceTransition, WidgetStyle, MAX_WIDGET_ANIM_DURATION_MS, WIDGET_ACTION_OPENS_APP,
    WIDGET_ACTION_TAKES_TOGGLE_BOOL, WIDGET_STYLE_ACCENTABLE,
    WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_MONOSPACED_DIGIT,
    WIDGET_STYLE_PRIVACY_SENSITIVE,
};

pub const ATTR_ACCENTABLE: &str = "data-nv-widget-accentable";
pub const ATTR_PRIVACY_SENSITIVE: &str = "data-nv-widget-privacy-sensitive";
pub const ATTR_CONTAINER_SHAPE: &str = "data-nv-widget-container-shape";
pub const ATTR_MONOSPACED_DIGIT: &str = "data-nv-widget-monospaced-digit";
pub const ATTR_IMAGE_ACCENT: &str = "data-nv-widget-image-accent";
pub const ATTR_NODE_KEY: &str = "data-nv-widget-key";
pub const ATTR_CONTENT_TRANSITION: &str = "data-nv-widget-content-transition";
pub const ATTR_PRESENCE_TRANSITION: &str = "data-nv-widget-presence-transition";
pub const ATTR_ANIM_DURATION_MS: &str = "data-nv-widget-anim-duration-ms";
pub const ATTR_ANIM_CURVE: &str = "data-nv-widget-anim-curve";
pub const CSS_VAR_ANIM_DURATION: &str = "--nv-widget-anim-dur";
pub const ATTR_ACTION_ID: &str = "data-nv-widget-action-id";
pub const ATTR_ACTION_TOGGLE: &str = "data-nv-widget-action-toggle";
pub const ATTR_ACTION_OPENS_APP: &str = "data-nv-widget-action-opens-app";
pub const ATTR_ACTION_ROUTE: &str = "data-nv-widget-action-route";

/// `WebTableSystem` handling both [`WidgetStyle`] (`nv.widget.style`) and [`WidgetAction`]
/// (`nv.widget.action`) for Web/SSR Studio previews.
///
/// Register both slots onto a [`WebBackend`] in one call via [`WidgetWebSystem::register`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidgetWebSystem {
    /// Handles `nv.widget.style` (`data-nv-widget-accentable`, `data-nv-widget-privacy-sensitive`,
    /// `data-nv-widget-container-shape`, `data-nv-widget-image-accent`).
    #[default]
    Style,
    /// Handles `nv.widget.action` (`data-nv-widget-action-id`, `data-nv-widget-action-toggle`,
    /// `data-nv-widget-action-opens-app`, `data-nv-widget-action-route`).
    Action,
}

impl WidgetWebSystem {
    /// Returns the `nv.widget.style` system instance.
    #[inline]
    pub const fn style() -> Self {
        Self::Style
    }

    /// Returns the `nv.widget.action` system instance.
    #[inline]
    pub const fn action() -> Self {
        Self::Action
    }

    /// Registers both `nv.widget.style` and `nv.widget.action` systems on `backend`.
    pub fn register(backend: &mut WebBackend) {
        backend.register_table_system(Self::Style);
        backend.register_table_system(Self::Action);
    }

    /// Registers both `nv.widget.style` and `nv.widget.action` systems in `registry`.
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
const fn content_transition_attr_value(t: WidgetContentTransition) -> Option<&'static str> {
    match t {
        WidgetContentTransition::Default => None,
        WidgetContentTransition::Identity => Some("identity"),
        WidgetContentTransition::Interpolate => Some("interpolate"),
        WidgetContentTransition::NumericText => Some("numeric-text"),
        WidgetContentTransition::NumericTextCountdown => Some("numeric-text-countdown"),
        WidgetContentTransition::Opacity => Some("opacity"),
    }
}

#[inline]
const fn presence_transition_attr_value(t: WidgetPresenceTransition) -> Option<&'static str> {
    match t {
        WidgetPresenceTransition::Default => None,
        WidgetPresenceTransition::Identity => Some("identity"),
        WidgetPresenceTransition::Opacity => Some("opacity"),
        WidgetPresenceTransition::Scale => Some("scale"),
        WidgetPresenceTransition::MoveLeading => Some("move-leading"),
        WidgetPresenceTransition::MoveTrailing => Some("move-trailing"),
        WidgetPresenceTransition::MoveTop => Some("move-top"),
        WidgetPresenceTransition::MoveBottom => Some("move-bottom"),
        WidgetPresenceTransition::PushLeading => Some("push-leading"),
        WidgetPresenceTransition::PushTrailing => Some("push-trailing"),
        WidgetPresenceTransition::BlurReplace => Some("blur-replace"),
    }
}

#[inline]
const fn anim_curve_attr_value(curve: WidgetAnimCurve) -> Option<&'static str> {
    match curve {
        WidgetAnimCurve::Default => None,
        WidgetAnimCurve::Linear => Some("linear"),
        WidgetAnimCurve::EaseIn => Some("ease-in"),
        WidgetAnimCurve::EaseOut => Some("ease-out"),
        WidgetAnimCurve::EaseInOut => Some("ease-in-out"),
        WidgetAnimCurve::SpringSnappy => Some("spring-snappy"),
        WidgetAnimCurve::SpringGentle => Some("spring-gentle"),
        WidgetAnimCurve::SpringBouncy => Some("spring-bouncy"),
    }
}

/// Formats `value` as decimal ASCII digits on the stack (zero heap allocations).
#[inline]
fn format_u16_stack(mut value: u16, buf: &mut [u8; 5]) -> &str {
    let mut pos = buf.len();
    if value == 0 {
        pos -= 1;
        buf[pos] = b'0';
    } else {
        while value > 0 {
            pos -= 1;
            buf[pos] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }
    core::str::from_utf8(&buf[pos..]).unwrap_or("0")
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
        match self {
            Self::Style => WebTableCaps::SSR_ATTRS | WebTableCaps::INLINE_CSS,
            Self::Action => WebTableCaps::SSR_ATTRS,
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if !matches!(self, Self::Style) {
            return;
        }
        let Some(row) = store.try_row::<WidgetStyle>(node) else {
            return;
        };
        let anim_ms = row.anim_duration_ms().0.min(MAX_WIDGET_ANIM_DURATION_MS);
        if anim_ms > 0 {
            let mut num_buf = [0u8; 5];
            out.push_str(CSS_VAR_ANIM_DURATION);
            out.push(':');
            out.push_str(format_u16_stack(anim_ms, &mut num_buf));
            out.push_str("ms;");
        }
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        match self {
            Self::Style => {
                let Some(row) = store.try_row::<WidgetStyle>(node) else {
                    return;
                };
                let flags = row.style_flags().0;
                if flags & WIDGET_STYLE_ACCENTABLE != 0 {
                    write_attr(ATTR_ACCENTABLE, "true", out);
                }
                if flags & WIDGET_STYLE_PRIVACY_SENSITIVE != 0 {
                    write_attr(ATTR_PRIVACY_SENSITIVE, "true", out);
                }
                if flags & WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE != 0 {
                    write_attr(ATTR_CONTAINER_SHAPE, "true", out);
                }
                if flags & WIDGET_STYLE_MONOSPACED_DIGIT != 0 {
                    write_attr(ATTR_MONOSPACED_DIGIT, "true", out);
                }
                if let Some(mode) = image_accent_attr_value(row.image_accent_mode()) {
                    write_attr(ATTR_IMAGE_ACCENT, mode, out);
                }
                let node_key = row.node_key();
                if node_key != 0 {
                    let hex = format_hex_u64_stack(node_key);
                    if let Ok(hex_str) = core::str::from_utf8(&hex) {
                        write_attr(ATTR_NODE_KEY, hex_str, out);
                    }
                }
                if let Some(ct) = content_transition_attr_value(row.content_transition()) {
                    write_attr(ATTR_CONTENT_TRANSITION, ct, out);
                }
                if let Some(pt) = presence_transition_attr_value(row.presence_transition()) {
                    write_attr(ATTR_PRESENCE_TRANSITION, pt, out);
                }
                let anim_ms = row.anim_duration_ms().0.min(MAX_WIDGET_ANIM_DURATION_MS);
                if anim_ms > 0 {
                    let mut num_buf = [0u8; 5];
                    write_attr(ATTR_ANIM_DURATION_MS, format_u16_stack(anim_ms, &mut num_buf), out);
                }
                if let Some(curve) = anim_curve_attr_value(row.anim_curve()) {
                    write_attr(ATTR_ANIM_CURVE, curve, out);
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
                let flags = row.action_flags().0;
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
                let flags = row.style_flags().0;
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
                sync_bool_attr(
                    ctx,
                    node,
                    ATTR_MONOSPACED_DIGIT,
                    flags & WIDGET_STYLE_MONOSPACED_DIGIT != 0,
                );
                sync_opt_attr(
                    ctx,
                    node,
                    ATTR_IMAGE_ACCENT,
                    image_accent_attr_value(row.image_accent_mode()),
                );
                let node_key = row.node_key();
                if node_key != 0 {
                    let hex = format_hex_u64_stack(node_key);
                    if let Ok(hex_str) = core::str::from_utf8(&hex) {
                        ctx.set_attr(node, ATTR_NODE_KEY, hex_str);
                    }
                } else {
                    ctx.remove_attr(node, ATTR_NODE_KEY);
                }
                sync_opt_attr(
                    ctx,
                    node,
                    ATTR_CONTENT_TRANSITION,
                    content_transition_attr_value(row.content_transition()),
                );
                sync_opt_attr(
                    ctx,
                    node,
                    ATTR_PRESENCE_TRANSITION,
                    presence_transition_attr_value(row.presence_transition()),
                );
                let anim_ms = row.anim_duration_ms().0.min(MAX_WIDGET_ANIM_DURATION_MS);
                if anim_ms > 0 {
                    let mut num_buf = [0u8; 5];
                    ctx.set_attr(
                        node,
                        ATTR_ANIM_DURATION_MS,
                        format_u16_stack(anim_ms, &mut num_buf),
                    );
                } else {
                    ctx.remove_attr(node, ATTR_ANIM_DURATION_MS);
                }
                sync_opt_attr(
                    ctx,
                    node,
                    ATTR_ANIM_CURVE,
                    anim_curve_attr_value(row.anim_curve()),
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
                let flags = row.action_flags().0;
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
