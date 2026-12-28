//! Lists on the web: `<ul>` / `<ol start reversed>` / `<li>`, numbered by a CSS counter
//! (`nv-li`) and marked by the list marker element (`.nv-mk`, `::before { content }`).
//!
//! NV list items are flex boxes by default, and only `display: list-item` boxes get a native
//! `::marker`, so the marker is the same generated element every native host lays out: an
//! absolutely positioned box hanging before the item (`inset-inline-end: 100%`) or, inside, the
//! item's first in-flow box. Its text comes from the counter the browser keeps, formatted with
//! the predefined counter styles the native hosts implement (`nativeview_tables::tables::
//! list_marker`).
//!
//! Counter style (`list_style_type`) and marker template (`list_marker`) emit independent
//! inherited custom properties (`--nv-mkd-t`/`--nv-mkt`/`--nv-mk-dsuf` vs
//! `--nv-mkd-m`/`--nv-mk-lit`/`--nv-mk-pre`/`--nv-mk-suf`) resolved at `:where(.nv-mk)::before`,
//! so nested lists, `@media`/state patches, and dynamic updates never clobber or freeze each
//! other across ancestors.

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::list_marker::{marker_parts, MARKER_COUNTER_PLACEHOLDER};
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
            ":where(.nv-mk){display:var(--nv-mkd-m,var(--nv-mkd-t,none));position:var(--nv-mkp,absolute);",
            "inset-inline-end:100%;top:var(--nv-mky,auto);white-space:pre;text-transform:none;",
            "user-select:none;-webkit-user-select:none;color:var(--nv-mkk)}",
            ":where(.nv-mk)::before{content:var(--nv-mk-lit,var(--nv-mk-pre,\"\") counter(nv-li,var(--nv-mkt,decimal)) var(--nv-mk-suf,var(--nv-mk-dsuf,\"\")))}",
            ":where(.nv-mk)::after{display:var(--nv-mk-d2,none);content:var(--nv-mk-mid,\"\") counter(nv-li,var(--nv-mkt,decimal)) var(--nv-mk-suf2,\"\") counter(nv-li,var(--nv-mk-c3,var(--nv-mkt,decimal))) var(--nv-mk-suf3,\"\")}",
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
        (None, _) => store
            .children(id)
            .iter()
            .filter(|&&c| nativeview_tables::tables::list_marker::is_counted_list_item(store, c))
            .count() as i64,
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

/// The inherited marker custom properties for the list fields `t` sets explicitly on a node.
pub(crate) fn write_list_style_css(store: &NodeStore, t: &TypographyRef<'_>, out: &mut String) {
    if t.is_list_style_type_explicit() {
        write_marker_type(t.list_style_type(), out);
    }
    if t.is_list_marker_explicit() {
        write_marker_template(store.text_res(t.list_marker()), out);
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
    store: Option<&NodeStore>,
    out: &mut String,
) {
    if nativeview_store::prop_written(tm, Typography::LIST_STYLE_TYPE) {
        write_marker_type(Typography::LIST_STYLE_TYPE.get(tw), out);
    }
    if let Some(template_id) = list_marker_id {
        write_marker_template(store.map_or("", |s| s.text_res(template_id)), out);
    }
    if nativeview_store::prop_written(tm, Typography::LIST_STYLE_POSITION) {
        write_marker_position(Typography::LIST_STYLE_POSITION.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::MARKER_COLOR) {
        write_marker_color(Typography::MARKER_COLOR.get(tw).map(ColorRgba::from), out);
    }
}

/// Counter-style custom properties (`--nv-mkd-t`, `--nv-mkt`, `--nv-mk-dsuf`), independent of any
/// ancestor or descendant marker template.
pub(crate) fn write_marker_type(kind: ListStyleType, out: &mut String) {
    if kind == ListStyleType::None {
        out.push_str("--nv-mkd-t:none;--nv-mkt:decimal;--nv-mk-dsuf:\"\";");
        return;
    }
    out.push_str("--nv-mkd-t:block;--nv-mkt:");
    out.push_str(kind.counter_style().css_name());
    out.push_str(";--nv-mk-dsuf:");
    write_css_string(kind.suffix(), out);
    out.push(';');
}

/// Template custom properties (`--nv-mkd-m`, `--nv-mk-lit`, `--nv-mk-pre`, `--nv-mk-suf`),
/// independent of any ancestor or descendant `list_style_type`.
///
/// An empty template (`""`) emits guaranteed-invalid `initial` values so a nested list cleanly
/// clears an inherited ancestor template without clobbering its own or inherited `list_style_type`.
pub(crate) fn write_marker_template(template: &str, out: &mut String) {
    if template.is_empty() {
        out.push_str(
            "--nv-mkd-m:initial;--nv-mk-lit:initial;--nv-mk-pre:initial;--nv-mk-suf:initial;\
             --nv-mk-d2:initial;--nv-mk-mid:initial;--nv-mk-suf2:initial;--nv-mk-c3:initial;--nv-mk-suf3:initial;",
        );
        return;
    }
    let ph_len = MARKER_COUNTER_PLACEHOLDER.len();
    let mut segs = [""; 4];
    let mut count = 0usize;
    let mut rest = template;
    while let Some(at) = rest.find(MARKER_COUNTER_PLACEHOLDER) {
        if count < 3 {
            segs[count] = &rest[..at];
        }
        count += 1;
        rest = &rest[at + ph_len..];
    }
    if count <= 3 {
        segs[count] = rest;
    }
    match count {
        0 => {
            out.push_str("--nv-mkd-m:block;--nv-mk-lit:");
            write_css_string(template, out);
            out.push_str(";--nv-mk-d2:none;");
        }
        1 => {
            out.push_str("--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:");
            write_css_string(segs[0], out);
            out.push_str(";--nv-mk-suf:");
            write_css_string(segs[1], out);
            out.push_str(";--nv-mk-d2:none;");
        }
        2 | 3 => {
            out.push_str("--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:");
            write_css_string(segs[0], out);
            out.push_str(";--nv-mk-suf:\"\";--nv-mk-d2:inline;--nv-mk-mid:");
            write_css_string(segs[1], out);
            out.push_str(";--nv-mk-suf2:");
            write_css_string(segs[2], out);
            if count == 2 {
                out.push_str(";--nv-mk-c3:none;--nv-mk-suf3:\"\";");
            } else {
                out.push_str(";--nv-mk-c3:initial;--nv-mk-suf3:");
                write_css_string(segs[3], out);
                out.push(';');
            }
        }
        _ => {
            out.push_str("--nv-mkd-m:block;--nv-mk-d2:none;--nv-mk-lit:");
            let mut first = true;
            for part in marker_parts(template) {
                if !first {
                    out.push(' ');
                }
                first = false;
                match part {
                    MarkerPart::Text(text) => write_css_string(text, out),
                    MarkerPart::Counter => out.push_str("counter(nv-li,var(--nv-mkt,decimal))"),
                }
            }
            out.push(';');
        }
    }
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
