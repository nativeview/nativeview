//! Base reset CSS, compact CSS formatting utilities, and direct `NodeStore` word-table CSS
//! emission (`write_store_node_css`).

use core::fmt::Write as _;

use nve_abi::num::{write_f32, write_i64, write_u64};
use nve_abi::{Dimension, EdgeInsets};
use nve_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, ContainerType, Direction, Display,
    FlexDirection, FlexWrap, GridItem, GridLayout, GridLine, GridTracks, JustifyContent, Layout,
    Position,
};
use nve_store::{Length, NodeId, NodeStore};

pub mod layout_ext;
pub mod media;
mod paint;
pub mod patch;
pub mod state;
pub mod stylesheet;
#[cfg(target_arch = "wasm32")] pub(crate) mod stylesheet_wasm;
mod values;
#[cfg(test)] mod values_tests;

pub use paint::{write_compositor_css, write_transform_css, write_user_select_css};
use values::write_pct;
pub use values::{
    write_background_decl, write_box_shadows, write_grid_tracks, write_px, write_transform_decls,
    BackgroundValue, Keyword, WriteCss,
};

/// Compact CSS reset injected once into `<style data-nve-base>`.
///
/// Wraps structural & element-qualified defaults in `:where(...)` (zero specificity) so every
/// deduplicated `.nXXXXXXXX` class rule (`0,1,0`) cleanly overrides defaults such as
/// `display:inline`, `color`, `padding`, and `background-color`, while keeping closed `<dialog>`
/// and `[popover]` overlays hidden at higher specificity.
pub const NVE_BASE_RESET_CSS: &str = concat!(
    "@layer nve-base,nve-s,nve-m,nve-cq,nve-st0,nve-st1,nve-st2,nve-st3,nve-st4;",
    "@layer nve-base{",
    "*,*::before,*::after{box-sizing:border-box}",
    ":where(html,body){margin:0;padding:0;min-height:100%}",
    ":where(body){display:flex;flex-direction:column;min-height:100vh}",
    ":where(#app){display:flex;flex-direction:column;flex:1 1 auto;width:100%}",
    ":where(.nve){display:flex;flex-direction:column;min-width:0;min-height:0}",
    // Scroll content keeps CSS's automatic minimum size on the scrolling axes: with the `min-*:0`
    // reset above, `flex-shrink:1` children would otherwise be squeezed to fit the viewport and
    // the container would never scroll. `auto` only binds on the parent's main axis.
    ":where(.nve-sy>.nve){min-height:auto}",
    ":where(.nve-sx>.nve){min-width:auto}",
    // The surface root fills its host: a flex host container (the web shell's `#app`) grows it
    // to the full viewport, like native surfaces, instead of ending where the content does.
    ":where(.nve-r){display:flex;flex-direction:column;flex:1 1 auto;width:100%;min-width:0}",
    ":where(span.nve){display:inline;color:inherit;font-size:inherit;font-weight:inherit;text-align:inherit;max-width:100%}",
    ":where(.nve-sx span.nve){max-width:none}",
    ":where(.nve-p){display:block}",
    ":where(.nve-i){display:inline}",
    ":where(.nve:is(b,strong,i,em,u,s,code,small,sup,sub,kbd,span)){display:inline}",
    ":where(br.nve){display:inline;width:auto;height:auto}",
    ":where(pre.nve>code){display:flex;flex-direction:column;width:100%;min-width:0}",
    ":where(a.nve){color:inherit;text-decoration:none}",
    ":where(button.nve){background:none;border:none;padding:0;font-family:inherit;color:inherit;text-align:inherit;cursor:pointer}",
    ":where(button.nve:disabled,.nve[aria-disabled=\"true\"]){cursor:not-allowed}",
    ":where([data-nve-capture=\"primary\"]){touch-action:none;user-select:none}",
    ":where(dialog.nve,.nve[popover]){margin:0;padding:0;border:none;background:transparent;color:inherit;inset:auto;max-width:none;max-height:none;overflow:visible}",
    ":where(input.nve,textarea.nve){font-family:inherit;color:inherit;background:transparent;border:none;outline:none}",
    ":where(table.nve){display:table;border-collapse:collapse;border-style:hidden}",
    ":where(caption.nve){display:table-caption;caption-side:top;text-align:left}",
    ":where(colgroup.nve){display:table-column-group}:where(col.nve){display:table-column}",
    ":where(thead.nve){display:table-header-group}:where(tbody.nve){display:table-row-group}:where(tfoot.nve){display:table-footer-group}",
    ":where(tr.nve){display:table-row}",
    ":where(th.nve,td.nve){display:table-cell;vertical-align:top;width:auto}:where(th.nve){text-align:left}",
    ":where([data-nve-numeric]){font-variant-numeric:tabular-nums}",
    // Tier-1 Forced Colors defaults inside `@layer nve-base`: system COLORS only, never border
    // width/style, so toggling forced colors never changes geometry. Components that must stay
    // outlined reserve their own (transparent) border, which these rules then paint.
    "@media (forced-colors:active){",
    ":where(button.nve,.nve[role=\"button\"],.nve[role=\"tab\"],.nve[role=\"menuitem\"]){border-color:ButtonBorder}",
    ":where(input.nve,textarea.nve){border-color:FieldText;background:Field;color:FieldText}",
    ":where(dialog.nve,.nve[popover],.nve[role=\"dialog\"],.nve[role=\"tooltip\"],.nve[role=\"menu\"],.nve[role=\"listbox\"]){border-color:CanvasText;background:Canvas;color:CanvasText}",
    "}",
    "}",
    ".nve:is(dialog:not([open]),[popover]:not(:popover-open)){display:none}",
    "html:has(dialog.nve[open]:modal){overflow:hidden;scrollbar-gutter:stable}",
    // `--nve-backdrop` carries the `Overlay::backdrop_color` scrim (`HtmlSemanticsWebSystem`).
    "dialog.nve::backdrop{background:var(--nve-backdrop,rgba(15,23,42,.55));backdrop-filter:blur(2px)}",
    ".nve-slot,[data-nve-dsd-host]:not([hidden]){display:contents}[data-nve-dsd-host][hidden]{display:none}",
    // Every mount root scopes its CSS anchor names: islands reuse author ids ([INV:web-multi-surface-isolation]).
    "[data-nve-root]{anchor-scope:all}",
    "[dir=\"rtl\"] [data-nve-mirror=\"directional\"],[dir=\"rtl\"][data-nve-mirror=\"directional\"]{transform:scaleX(-1)}",
    // Tier-2 unlayered Forced Colors invariants: focus rings, checked/selected/pressed state
    // highlights, invalid non-color cues, and disabled opacity/GrayText (all wrapped in `:where()`
    // with uniform `0,0,0` specificity so disabled `GrayText` always wins over checked/selected/invalid).
    "@media (forced-colors:active){",
    ":where(button.nve,a.nve,input.nve,textarea.nve,.nve[tabindex]):focus-visible{outline:2px solid Highlight;outline-offset:2px}",
    ":where(.nve[role=\"checkbox\"][aria-checked=\"true\"] > .nve:first-child,.nve[role=\"checkbox\"][aria-checked=\"mixed\"] > .nve:first-child,.nve[role=\"switch\"][aria-checked=\"true\"] > .nve:first-child){border-color:Highlight}",
    ":where(.nve[aria-selected=\"true\"],.nve[aria-pressed=\"true\"]){border-color:Highlight}",
    ":where(input.nve[aria-invalid=\"true\"],textarea.nve[aria-invalid=\"true\"]){border-width:2px;border-style:dashed;border-color:LinkText}",
    ":where(button.nve:disabled,input.nve:disabled,textarea.nve:disabled,.nve[aria-disabled=\"true\"],.nve[aria-disabled=\"true\"] .nve,.nve:has(> input.nve:disabled,> textarea.nve:disabled) > .nve){opacity:1!important;color:GrayText;border-color:GrayText}",
    "dialog.nve::backdrop{background:Canvas;opacity:.75}",
    "svg.nve{forced-color-adjust:auto}",
    "canvas.nve,[data-nve-preserve-color]{forced-color-adjust:none}",
    "}"
);

/// Canonicalizes an `f32` to deterministic IEEE-754 bits (folding `-0.0` and non-finite to `0`).
#[inline]
pub fn canonical_f32_bits(v: f32) -> u32 {
    if !v.is_finite() || v == 0.0 {
        0
    } else {
        v.to_bits()
    }
}

const BASE62: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Naming style for generated CSS utility and content-addressed classes.
///
/// Defaults to [`Self::Readable`] in debug builds (`cfg!(debug_assertions)`) for self-describing
/// DevTools markup (`nve-c-pointer`, `nve-s-02c9ed85`), and [`Self::Compact`] in release builds
/// for short namespaced tokens (`_c1`, `_s1K9p2a`). Override per [`crate::WebBackend`] or
/// [`crate::StyleSheetCache`] when SSR and client need an explicit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CssClassNaming {
    /// Human-readable prefixes + 8-hex 32-bit XXH64 hash (`n<8hex>`, `nve-s-<8hex>`, `nve-c-pointer`).
    Readable,
    /// Compact namespaced prefixes + 6-char base-62 32-bit XXH64 hash (`_n<6b62>`, `_s<6b62>`, `_c1`).
    Compact,
}

impl Default for CssClassNaming {
    #[inline]
    fn default() -> Self {
        if cfg!(debug_assertions) {
            Self::Readable
        } else {
            Self::Compact
        }
    }
}

impl CssClassNaming {
    /// Parses `"readable"` / `"dev"` or `"compact"` / `"short"` / `"prod"` (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("readable") || trimmed.eq_ignore_ascii_case("dev") {
            Some(Self::Readable)
        } else if trimmed.eq_ignore_ascii_case("compact")
            || trimmed.eq_ignore_ascii_case("short")
            || trimmed.eq_ignore_ascii_case("prod")
        {
            Some(Self::Compact)
        } else {
            None
        }
    }

    /// Infers the naming mode from an SSR-emitted class token in `data-nve-hashes`, returning
    /// `None` for shared static classes (such as `nve-ch`) or unrelated tokens.
    pub(crate) fn infer_from_class(cls: &str) -> Option<Self> {
        let bytes = cls.as_bytes();
        if matches!(
            bytes.get(..2),
            Some(b"_n" | b"_s" | b"_m" | b"_q" | b"_p" | b"_c")
        ) {
            return Some(Self::Compact);
        }
        if cls.starts_with("nve-") && cls != "nve-ch" {
            return Some(Self::Readable);
        }
        if bytes.len() == 9
            && bytes[0] == b'n'
            && bytes[1..].iter().all(u8::is_ascii_hexdigit)
        {
            return Some(Self::Readable);
        }
        None
    }
}

#[inline]
fn digest_u32(parts: &[&[u8]]) -> u32 {
    let mut h = nve_abi::Xxh64Hasher::new(0);
    for part in parts {
        h.update(part);
    }
    let d = h.digest();
    (d ^ (d >> 32)) as u32
}

#[inline]
fn write_u32_base62_6(mut v: u32, out: &mut String) {
    let mut buf = [b'0'; 6];
    for slot in buf.iter_mut().rev() {
        *slot = BASE62[(v % 62) as usize];
        v /= 62;
    }
    for &b in &buf {
        out.push(b as char);
    }
}

/// Formats a deterministic content-addressed class token under `naming`:
/// `<readable_prefix><8hex>` in [`CssClassNaming::Readable`] or `<compact_prefix><6base62>`
/// in [`CssClassNaming::Compact`], from the same 32-bit folded XXH64 digest (`62^6 > 2^32`).
pub fn format_content_class_with(
    naming: CssClassNaming,
    readable_prefix: &str,
    compact_prefix: &str,
    parts: &[&[u8]],
) -> String {
    let v = digest_u32(parts);
    match naming {
        CssClassNaming::Readable => {
            let mut out = String::with_capacity(readable_prefix.len() + 8);
            let _ = write!(&mut out, "{readable_prefix}{v:08x}");
            out
        }
        CssClassNaming::Compact => {
            let mut out = String::with_capacity(compact_prefix.len() + 6);
            out.push_str(compact_prefix);
            write_u32_base62_6(v, &mut out);
            out
        }
    }
}

/// Formats a deterministic plugin content-addressed class token under `naming`:
/// `<readable_prefix><8hex>` in [`CssClassNaming::Readable`] or `_p<6base62>` (with
/// `readable_prefix` mixed into the digest to keep plugin namespaces distinct) in
/// [`CssClassNaming::Compact`].
pub fn format_plugin_class(
    naming: CssClassNaming,
    readable_prefix: &str,
    parts: &[&[u8]],
) -> String {
    match naming {
        CssClassNaming::Readable => {
            format_content_class_with(naming, readable_prefix, readable_prefix, parts)
        }
        CssClassNaming::Compact => {
            let mut h = nve_abi::Xxh64Hasher::new(0);
            h.update(readable_prefix.as_bytes());
            h.update(&[0]);
            for part in parts {
                h.update(part);
            }
            let d = h.digest();
            let v = (d ^ (d >> 32)) as u32;
            let mut out = String::with_capacity(8);
            out.push_str("_p");
            write_u32_base62_6(v, &mut out);
            out
        }
    }
}

/// Formats a deterministic content-addressed class token using [`CssClassNaming::default`].
pub fn format_content_class(prefix: &str, parts: &[&[u8]]) -> String {
    format_plugin_class(CssClassNaming::default(), prefix, parts)
}

#[inline]
pub(crate) fn canonical_f32(v: f32) -> f32 {
    if !v.is_finite() || v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
pub(crate) fn write_compact_num(v: f32, out: &mut String) {
    write_f32(out, canonical_f32(v));
}


#[inline]
pub(crate) fn write_compact_dim(d: Dimension, out: &mut String) {
    match d {
        Dimension::Auto => out.push_str("auto"),
        Dimension::Points(v) => write_px(v, out),
        Dimension::Percent(v) => write_pct(v, out),
    }
}

#[inline]
pub(crate) fn write_compact_length(l: Length, out: &mut String) {
    if l.is_points() {
        write_px(l.value(), out);
    } else if l.is_percent() {
        write_pct(l.value(), out);
    } else {
        out.push_str("auto");
    }
}


#[inline]
pub(crate) fn write_compact_edges(e: EdgeInsets, out: &mut String) {
    let t = canonical_f32(e.top);
    let r = canonical_f32(e.right);
    let b = canonical_f32(e.bottom);
    let l = canonical_f32(e.left);
    if t == r && r == b && b == l {
        crate::css::write_px(t, out);
    } else if t == b && r == l {
        crate::css::write_px(t, out);
        out.push(' ');
        crate::css::write_px(r, out);
    } else if r == l {
        crate::css::write_px(t, out);
        out.push(' ');
        crate::css::write_px(r, out);
        out.push(' ');
        crate::css::write_px(b, out);
    } else {
        crate::css::write_px(t, out);
        out.push(' ');
        crate::css::write_px(r, out);
        out.push(' ');
        crate::css::write_px(b, out);
        out.push(' ');
        crate::css::write_px(l, out);
    }
}

fn write_grid_line(l: GridLine, out: &mut String) {
    match l {
        GridLine::Auto => out.push_str("auto"),
        GridLine::Line(n) => write_i64(out, i64::from(n)),
        GridLine::Span(n) => {
            out.push_str("span ");
            write_u64(out, u64::from(n));
        }
    }
}

/// Emits structural + paint CSS declarations for `id` directly from `NodeStore` word tables
/// (excluding compositor-only `opacity`/`z-index`/`transform` when emitted inline for the 120 Hz
/// fast lane, unless `include_compositor` is true).
pub fn write_store_node_css(
    store: &NodeStore,
    id: NodeId,
    include_compositor: bool,
    out: &mut String,
) {
    write_store_node_css_scoped(store, id, include_compositor, None, out);
}

/// Same as [`write_store_node_css`], applying `id_scope` to CSS Anchor Positioning names.
pub fn write_store_node_css_scoped(
    store: &NodeStore,
    id: NodeId,
    include_compositor: bool,
    id_scope: Option<&str>,
    out: &mut String,
) {
    if let Some(l) = store.try_row::<Layout>(id) {
        if l.display() != Display::Flex {
            out.push_str("display:");
            out.push_str(l.display().keyword());
            out.push(';');
        }
        if l.position() != Position::Static {
            out.push_str("position:");
            out.push_str(l.position().keyword());
            out.push(';');
        }
        if l.box_sizing() == BoxSizing::ContentBox {
            out.push_str("box-sizing:content-box;");
        }
        if l.container_type() != ContainerType::Normal {
            out.push_str("container-type:");
            out.push_str(l.container_type().keyword());
            out.push(';');
        }
        match l.direction() {
            Direction::Inherit => {}
            Direction::Ltr => out.push_str("direction:ltr;"),
            Direction::Rtl => out.push_str("direction:rtl;"),
        }
        match l.flex_direction() {
            FlexDirection::Column => {}
            FlexDirection::Row => out.push_str("flex-direction:row;"),
            FlexDirection::ColumnReverse => out.push_str("flex-direction:column-reverse;"),
            FlexDirection::RowReverse => out.push_str("flex-direction:row-reverse;"),
        }
        match l.flex_wrap() {
            FlexWrap::NoWrap => {}
            FlexWrap::Wrap => out.push_str("flex-wrap:wrap;"),
            FlexWrap::WrapReverse => out.push_str("flex-wrap:wrap-reverse;"),
        }
        match l.justify_content() {
            JustifyContent::FlexStart => {}
            JustifyContent::Center => out.push_str("justify-content:center;"),
            JustifyContent::FlexEnd => out.push_str("justify-content:flex-end;"),
            JustifyContent::SpaceBetween => out.push_str("justify-content:space-between;"),
            JustifyContent::SpaceAround => out.push_str("justify-content:space-around;"),
            JustifyContent::SpaceEvenly => out.push_str("justify-content:space-evenly;"),
        }
        match l.align_items() {
            AlignItems::Stretch => {}
            AlignItems::FlexStart => out.push_str("align-items:flex-start;"),
            AlignItems::Center => out.push_str("align-items:center;"),
            AlignItems::FlexEnd => out.push_str("align-items:flex-end;"),
            AlignItems::Baseline => out.push_str("align-items:baseline;"),
        }
        match l.align_self() {
            AlignSelf::Auto => {}
            AlignSelf::Stretch => out.push_str("align-self:stretch;"),
            AlignSelf::FlexStart => out.push_str("align-self:flex-start;"),
            AlignSelf::Center => out.push_str("align-self:center;"),
            AlignSelf::FlexEnd => out.push_str("align-self:flex-end;"),
            AlignSelf::Baseline => out.push_str("align-self:baseline;"),
        }
        match l.align_content() {
            AlignContent::Stretch => {}
            AlignContent::FlexStart => out.push_str("align-content:flex-start;"),
            AlignContent::Center => out.push_str("align-content:center;"),
            AlignContent::FlexEnd => out.push_str("align-content:flex-end;"),
            AlignContent::SpaceBetween => out.push_str("align-content:space-between;"),
            AlignContent::SpaceAround => out.push_str("align-content:space-around;"),
            AlignContent::SpaceEvenly => out.push_str("align-content:space-evenly;"),
        }
        if l.flex_grow() != 0.0 {
            out.push_str("flex-grow:");
            write_compact_num(l.flex_grow(), out);
            out.push(';');
        }
        if (l.flex_shrink() - 1.0).abs() > 1e-4 {
            out.push_str("flex-shrink:");
            write_compact_num(l.flex_shrink(), out);
            out.push(';');
        }
        if !l.flex_basis().is_auto() {
            out.push_str("flex-basis:");
            write_compact_length(l.flex_basis(), out);
            out.push(';');
        }
        if !l.width().is_auto() {
            out.push_str("width:");
            write_compact_length(l.width(), out);
            out.push(';');
        }
        if !l.height().is_auto() {
            out.push_str("height:");
            write_compact_length(l.height(), out);
            out.push(';');
        }
        if !l.min_width().is_auto() {
            out.push_str("min-width:");
            write_compact_length(l.min_width(), out);
            out.push(';');
        }
        if !l.min_height().is_auto() {
            out.push_str("min-height:");
            write_compact_length(l.min_height(), out);
            out.push(';');
        }
        if !l.max_width().is_auto() {
            out.push_str("max-width:");
            write_compact_length(l.max_width(), out);
            out.push(';');
        }
        if !l.max_height().is_auto() {
            out.push_str("max-height:");
            write_compact_length(l.max_height(), out);
            out.push(';');
        }
        if let Some(ar) = l.aspect_ratio().filter(|&r| r.is_finite() && r > 0.0) {
            out.push_str("aspect-ratio:");
            write_compact_num(ar, out);
            out.push(';');
        }
        if !l.inset_top().is_auto() {
            out.push_str("top:");
            write_compact_length(l.inset_top(), out);
            out.push(';');
        }
        if !l.inset_right().is_auto() {
            out.push_str("right:");
            write_compact_length(l.inset_right(), out);
            out.push(';');
        }
        if !l.inset_bottom().is_auto() {
            out.push_str("bottom:");
            write_compact_length(l.inset_bottom(), out);
            out.push(';');
        }
        if !l.inset_left().is_auto() {
            out.push_str("left:");
            write_compact_length(l.inset_left(), out);
            out.push(';');
        }
        if !l.row_gap().is_auto() && l.row_gap().value() != 0.0 {
            out.push_str("row-gap:");
            write_compact_length(l.row_gap(), out);
            out.push(';');
        }
        if !l.column_gap().is_auto() && l.column_gap().value() != 0.0 {
            out.push_str("column-gap:");
            write_compact_length(l.column_gap(), out);
            out.push(';');
        }
        let px = |len: Length| if len.is_points() { len.value() } else { 0.0 };
        let pad = EdgeInsets {
            top: px(l.padding_top()),
            right: px(l.padding_right()),
            bottom: px(l.padding_bottom()),
            left: px(l.padding_left()),
        };
        if l.padding_inline_logical() {
            if pad.top != 0.0 {
                out.push_str("padding-top:");
                crate::css::write_px(pad.top, out);
                out.push(';');
            }
            if pad.bottom != 0.0 {
                out.push_str("padding-bottom:");
                crate::css::write_px(pad.bottom, out);
                out.push(';');
            }
            if pad.left != 0.0 {
                out.push_str("padding-inline-start:");
                crate::css::write_px(pad.left, out);
                out.push(';');
            }
            if pad.right != 0.0 {
                out.push_str("padding-inline-end:");
                crate::css::write_px(pad.right, out);
                out.push(';');
            }
        } else if pad.top != 0.0 || pad.right != 0.0 || pad.bottom != 0.0 || pad.left != 0.0 {
            out.push_str("padding:");
            write_compact_edges(pad, out);
            out.push(';');
        }
        let mar = EdgeInsets {
            top: px(l.margin_top()),
            right: px(l.margin_right()),
            bottom: px(l.margin_bottom()),
            left: px(l.margin_left()),
        };
        if l.margin_inline_logical() {
            if mar.top != 0.0 {
                out.push_str("margin-top:");
                crate::css::write_px(mar.top, out);
                out.push(';');
            }
            if mar.bottom != 0.0 {
                out.push_str("margin-bottom:");
                crate::css::write_px(mar.bottom, out);
                out.push(';');
            }
            if mar.left != 0.0 {
                out.push_str("margin-inline-start:");
                crate::css::write_px(mar.left, out);
                out.push(';');
            }
            if mar.right != 0.0 {
                out.push_str("margin-inline-end:");
                crate::css::write_px(mar.right, out);
                out.push(';');
            }
        } else if mar.top != 0.0 || mar.right != 0.0 || mar.bottom != 0.0 || mar.left != 0.0 {
            out.push_str("margin:");
            write_compact_edges(mar, out);
            out.push(';');
        }
    }

    if let Some(gl) = store.try_row::<GridLayout>(id) {
        if !gl.template_columns().is_none()
            && let Some(tracks) = store.resource::<GridTracks>(gl.template_columns())
            && !tracks.is_empty()
        {
            out.push_str("grid-template-columns:");
            tracks.write_css(out);
            out.push(';');
        }
        if !gl.template_rows().is_none()
            && let Some(tracks) = store.resource::<GridTracks>(gl.template_rows())
            && !tracks.is_empty()
        {
            out.push_str("grid-template-rows:");
            tracks.write_css(out);
            out.push(';');
        }
    }

    if let Some(gi) = store.try_row::<GridItem>(id) {
        if gi.column_start() != GridLine::Auto || gi.column_end() != GridLine::Auto {
            out.push_str("grid-column:");
            write_grid_line(gi.column_start(), out);
            if gi.column_end() != GridLine::Auto {
                out.push('/');
                write_grid_line(gi.column_end(), out);
            }
            out.push(';');
        }
        if gi.row_start() != GridLine::Auto || gi.row_end() != GridLine::Auto {
            out.push_str("grid-row:");
            write_grid_line(gi.row_start(), out);
            if gi.row_end() != GridLine::Auto {
                out.push('/');
                write_grid_line(gi.row_end(), out);
            }
            out.push(';');
        }
    }

    paint::write_visual_and_typography_css(store, id, include_compositor, out);
    crate::overlay_anchor::write_overlay_anchor_css_scoped(store, id, id_scope, out);
}
