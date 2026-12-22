//! Lists on the web: `<ul>` / `<ol start reversed>` / `<li>`, numbered by a CSS counter
//! (`nv-li`) and marked by the list marker element (`.nv-mk`, `::before { content }`).
//!
//! NV list items are flex boxes by default, and only `display: list-item` boxes get a native
//! `::marker`, so the marker is the same generated element every native host lays out: an
//! absolutely positioned box hanging before the item (`inset-inline-end: 100%`) or, inside, the
//! item's first in-flow box. Its text comes from the counter the browser keeps, formatted with
//! the predefined counter styles the native hosts implement (`nativeview_tables::tables::
//! list_marker`). Marker style is inherited like `Typography`: every node that sets a list field
//! emits the resolved value as an inherited custom property, which the marker element reads.

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::list_marker::{
    marker_parts, resolve_inherited_list_style, InheritedListStyle,
};
use crate::css::text::write_css_string;
use crate::css::values::WriteCss;
use nativeview_tables::tables::{
    Accessibility, AriaRole, ListStylePosition, ListStyleType, MarkerPart, Typography,
    TypographyRef,
};

/// Base-layer rules (in `NV_BASE_RESET_CSS`): lists drop the user agent's markers and
/// indentation (NV draws its own and has no default padding), items count and contain their
/// outside marker, and the marker element reads the inherited marker properties.
macro_rules! list_base_css {
    () => {
        concat!(
            ":where(ul.nv,ol.nv){list-style:none;margin:0;padding:0;counter-reset:nv-li}",
            ":where(li.nv){position:relative;counter-increment:nv-li}",
            ":where(ol.nv[reversed]>li.nv){counter-increment:nv-li -1}",
            ":where(.nv-mk){display:var(--nv-mkd,none);position:var(--nv-mkp,absolute);inset-inline-end:100%;top:0;",
            "white-space:pre;text-transform:none;user-select:none;-webkit-user-select:none;color:var(--nv-mkk)}",
            ":where(.nv-mk)::before{content:var(--nv-mkc,none)}",
        )
    };
}
pub(crate) use list_base_css;

/// Visits the `<ol>` content attributes of a list (`start`, `reversed`).
pub(crate) fn visit_list_attrs(
    a11y: &nativeview_tables::tables::AccessibilityRef<'_>,
    num_buf: &mut [u8; 24],
    mut emit: impl FnMut(&'static str, &str),
) {
    if a11y.role() != Some(AriaRole::List) || !a11y.ordered() {
        return;
    }
    if let Some(start) = a11y.list_start() {
        emit("start", nativeview_abi::num::format_i64(num_buf, i64::from(start)));
    }
    if a11y.reversed() {
        emit("reversed", "");
    }
}

/// Inline declarations of `id` that depend on more than its own classes: a list's counter
/// reset (its first value, and the item count when it counts down from it).
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
pub(crate) fn write_list_inline_css(store: &NodeStore, id: NodeId, out: &mut String) {
    let Some(a11y) = store.try_row::<Accessibility>(id) else { return };
    if a11y.role() != Some(AriaRole::List) || (a11y.list_start().is_none() && !a11y.reversed()) {
        return;
    }
    // The counter starts one step before the first item's value.
    let first = match (a11y.list_start(), a11y.reversed()) {
        (Some(start), _) => i64::from(start),
        (None, _) => store.children(id).iter().filter(|&&c| nativeview_tables::tables::list_marker::is_counted_list_item(store, c)).count() as i64,
    };
    let reset = if a11y.reversed() { first + 1 } else { first - 1 };
    out.push_str("counter-reset:nv-li ");
    let mut buf = [0u8; 24];
    out.push_str(nativeview_abi::num::format_i64(&mut buf, reset));
    out.push(';');
}

/// `true` when `id`'s inline counter reset depends on its item count (reversed without start).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[inline]
pub(crate) fn counts_items(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Accessibility>(id).is_some_and(|a| {
        a.role() == Some(AriaRole::List) && a.reversed() && a.list_start().is_none()
    })
}

/// The inherited marker custom properties for the list fields `t` sets explicitly on `id`.
pub(crate) fn write_list_style_css(store: &NodeStore, id: NodeId, t: &TypographyRef<'_>, out: &mut String) {
    let sets_content = t.is_list_style_type_explicit() || t.is_list_marker_explicit();
    if sets_content {
        // Content combines the nearest type and template: resolve both at this node.
        let style = resolve_inherited_list_style(store, id);
        write_marker_content(&style, store.text_res(style.template), out);
    }
    if t.is_list_style_position_explicit() {
        write_marker_position(t.list_style_position(), out);
    }
    if t.is_marker_color_explicit() {
        write_marker_color(t.marker_color().map(ColorRgba::from), out);
    }
}

/// The marker custom properties a state / `@media` / `@container` patch sets (including
/// `Res<TextRes>` `list_marker` templates).
pub(crate) fn write_patch_list_css(
    tw: &[nativeview_store::Word],
    tm: &[u32],
    list_marker_id: Option<nativeview_store::ResourceId>,
    node_id: Option<NodeId>,
    store: Option<&NodeStore>,
    out: &mut String,
) {
    let has_type = nativeview_store::prop_written(tm, Typography::LIST_STYLE_TYPE);
    if has_type || list_marker_id.is_some() {
        let base = match (store, node_id) {
            (Some(s), Some(id)) => resolve_inherited_list_style(s, id),
            _ => InheritedListStyle::default(),
        };
        let kind = if has_type {
            Typography::LIST_STYLE_TYPE.get(tw)
        } else {
            base.kind
        };
        let template_id = list_marker_id.unwrap_or(base.template);
        let template = store.map_or("", |s| s.text_res(template_id));
        let style = InheritedListStyle {
            kind,
            template: if template.is_empty() {
                nativeview_store::ResourceId::NONE
            } else {
                template_id
            },
            ..base
        };
        write_marker_content(&style, template, out);
    }
    if nativeview_store::prop_written(tm, Typography::LIST_STYLE_POSITION) {
        write_marker_position(Typography::LIST_STYLE_POSITION.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::MARKER_COLOR) {
        write_marker_color(Typography::MARKER_COLOR.get(tw).map(ColorRgba::from), out);
    }
}

/// `--nv-mkd` (marker box shown) and `--nv-mkc` (the `content` producing the marker text).
pub(crate) fn write_marker_content(style: &InheritedListStyle, template: &str, out: &mut String) {
    if !style.kind.has_marker(template) {
        out.push_str("--nv-mkd:none;--nv-mkc:none;");
        return;
    }
    out.push_str("--nv-mkd:block;--nv-mkc:");
    if template.is_empty() {
        write_counter(style.kind, out);
        out.push(' ');
        write_css_string(style.kind.suffix(), out);
    } else {
        let mut first = true;
        for part in marker_parts(template) {
            if !first {
                out.push(' ');
            }
            first = false;
            match part {
                MarkerPart::Text(text) => write_css_string(text, out),
                MarkerPart::Counter => write_counter(style.kind, out),
            }
        }
    }
    out.push(';');
}

fn write_counter(kind: ListStyleType, out: &mut String) {
    out.push_str("counter(nv-li,");
    out.push_str(kind.counter_style().css_name());
    out.push(')');
}

fn write_marker_position(position: ListStylePosition, out: &mut String) {
    out.push_str(match position {
        ListStylePosition::Outside => "--nv-mkp:absolute;",
        ListStylePosition::Inside => "--nv-mkp:static;",
    });
}

fn write_marker_color(color: Option<ColorRgba>, out: &mut String) {
    out.push_str("--nv-mkk:");
    match color {
        Some(c) => c.write_css(out),
        None => out.push_str("currentcolor"),
    }
    out.push(';');
}

