//! Base reset CSS, compact CSS formatting utilities, and direct `NodeStore` word-table CSS
//! emission (`write_store_node_css`).

use core::fmt::Write as _;

use nativeview_abi::num::{write_f32, write_i64, write_u64};
use nativeview_abi::EdgeInsets;
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, ContainerType, Direction, Display,
    FlexDirection, FlexWrap, GridItem, GridLayout, GridLine, GridTracks, JustifyContent, Layout,
    Position,
};
use nativeview_store::{Length, NodeId, NodeStore};

pub mod box_shape;
pub(crate) mod class_tokens;
pub mod layout_ext;
pub mod media;
pub(crate) mod paint;
pub mod patch;
mod resolved_style;
pub mod state;
pub mod stylesheet;
#[cfg(target_arch = "wasm32")] pub(crate) mod stylesheet_wasm;
pub(crate) mod tokens;
mod values;
#[cfg(test)] mod values_tests;
#[cfg(test)] mod tokens_tests;

pub use box_shape::{
    BoxShapeWebTier, SHAPE_CHROME_ATTR, SUPPORTS_CLIP_PATH_SHAPE, classify_box_shape_web,
    native_border_supports_condition, needs_wasm_box_shape_overlay, needs_wasm_clip_path_overlay,
    write_css_border_shape, write_css_clip_shape, write_path_data, write_path_data_view,
};
pub use paint::{
    write_compositor_css, write_font_style_css, write_interaction_css, write_text_decoration_css,
    write_transform_css, write_user_select_css,
};
use values::write_pct;
pub use values::{
    write_background_decl, write_box_shadows, write_calc_px, write_grid_tracks, write_px,
    write_transform_decls, BackgroundValue, Keyword, WriteCss,
};

/// Compact CSS reset injected once into `<style data-nv-base>`.
///
/// Wraps structural & element-qualified defaults in `:where(...)` (zero specificity) so every
/// deduplicated `.nXXXXXXXX` class rule (`0,1,0`) cleanly overrides defaults such as
/// `display:inline`, `color`, `padding`, and `background-color`, while keeping closed `<dialog>`
/// and `[popover]` overlays hidden at higher specificity.
pub const NV_BASE_RESET_CSS: &str = concat!(
    "@layer nv-base,nv-s,nv-m,nv-cq,nv-st0,nv-st1,nv-st2,nv-st3,nv-st4,nv-st5,nv-st6,nv-st7,nv-st8;",
    "@property --nv-ft{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-fb{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-fl{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-fr{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-rtl{syntax:\"<number>\";inherits:true;initial-value:0}",
    "@property --nv-pl{syntax:\"<length-percentage>\";inherits:false;initial-value:0px}",
    "@property --nv-pr{syntax:\"<length-percentage>\";inherits:false;initial-value:0px}",
    "@property --nv-pil{syntax:\"<number>\";inherits:false;initial-value:0}",
    "@property --nv-pxl{syntax:\"<length>\";inherits:false;initial-value:0px}",
    "@property --nv-pxr{syntax:\"<length>\";inherits:false;initial-value:0px}",
    "@keyframes nv-fy{0%{--nv-ft:1;--nv-fb:0}2%,98%{--nv-ft:0;--nv-fb:0}100%{--nv-ft:0;--nv-fb:1}}",
    "@keyframes nv-fx{0%{--nv-fl:1;--nv-fr:0}2%,98%{--nv-fl:0;--nv-fr:0}100%{--nv-fl:0;--nv-fr:1}}",
    "@layer nv-base{",
    // `ColorSchemeHint::Auto` follows the OS like Skia does: `light-dark()` resolves to the dark
    // value under a dark OS. Zero specificity in the base layer, so an explicit `Light` / `Dark`
    // hint on any node still wins.
    ":where(:root){color-scheme:light dark}",
    "*,*::before,*::after{box-sizing:border-box}",
    ":where(:root:dir(rtl),[dir=\"rtl\" i],[dir=\"auto\" i]:dir(rtl)){--nv-rtl:1}",
    ":where([dir=\"ltr\" i],[dir=\"auto\" i]:dir(ltr)){--nv-rtl:0}",
    ":where(html,body){margin:0;padding:0;min-height:100%}",
    ":where(body){display:flex;flex-direction:column;min-height:100vh}",
    ":where(#app){display:flex;flex-direction:column;flex:1 1 auto;width:100%}",
    ":where(.nv){display:flex;flex-direction:column;min-width:0;min-height:0}",
    // Scroll content keeps CSS's automatic minimum size on the scrolling axes: with the `min-*:0`
    // reset above, `flex-shrink:1` children would otherwise be squeezed to fit the viewport and
    // the container would never scroll. `auto` only binds on the parent's main axis.
    ":where(.nv-sy>.nv){min-height:auto}",
    ":where(.nv-sx>.nv){min-width:auto}",
    // Virtualized scroll viewports have explicit bounds and high-frequency inner row churn:
    // isolate their layout/style invalidations from the rest of the document.
    ":where(.nv-sv){contain:layout style}",
    // Scroll-driven fading-edge alpha channels (`1` = opaque when not scrollable or at edge).
    "@supports (animation-timeline:scroll()){",
    ":where(.nv-fey){animation-name:nv-fy;animation-timing-function:linear;animation-fill-mode:both;animation-timeline:scroll(self y)}",
    ":where(.nv-fex){animation-name:nv-fx;animation-timing-function:linear;animation-fill-mode:both;animation-timeline:scroll(self x)}",
    ":where(.nv-fey.nv-fex){animation-name:nv-fy,nv-fx;animation-timeline:scroll(self y),scroll(self x)}",
    "}",
    // The surface root fills its host: a flex host container (the web shell's `#app`) grows it
    // to the full viewport, like native surfaces, instead of ending where the content does.
    ":where(.nv-r){display:flex;flex-direction:column;flex:1 1 auto;width:100%;min-width:0}",
    ":where(span.nv){display:inline;color:inherit;font-size:inherit;font-weight:inherit;text-align:inherit;max-width:100%}",
    ":where(.nv-sx span.nv){max-width:none}",
    ":where(.nv-p){display:block}",
    ":where(.nv-i){display:inline}",
    ":where(.nv:is(b,strong,i,em,u,s,code,small,sup,sub,kbd,span)){display:inline}",
    ":where(br.nv){display:inline;width:auto;height:auto}",
    // Margins default to 0 like on native hosts: drop user-agent heading, paragraph, and `pre` margins.
    ":where(h1.nv,h2.nv,h3.nv,h4.nv,h5.nv,h6.nv,p.nv,pre.nv){margin:0}",
    ":where(pre.nv>code){display:flex;flex-direction:column;width:100%;min-width:0}",
    ":where(a.nv){color:inherit;text-decoration:none}",
    ":where(button.nv){background:none;border:none;padding:0;font-family:inherit;color:inherit;text-align:inherit;cursor:pointer}",
    ":where(button.nv:disabled,.nv[aria-disabled=\"true\"]){cursor:not-allowed}",
    ":where([data-nv-capture=\"primary\"]){touch-action:none;user-select:none}",
    // Overlays are their own surfaces on native hosts: text wrapping does not follow the anchor's
    // DOM parent (a hover card inside a code block's `<pre>` must still wrap).
    ":where(dialog.nv,.nv[popover]){margin:0;padding:0;border:none;background:transparent;color:inherit;white-space:normal;inset:auto;max-width:none;max-height:none;overflow:visible}",
    ":where(input.nv,textarea.nv){font-family:inherit}",
    ":where(input.nv:not([type=\"checkbox\"],[type=\"radio\"],[type=\"range\"],[type=\"color\"],[data-nv-date-picker],[data-nv-time-picker]),textarea.nv){color:inherit;background:transparent;border:none;outline:none}",
    ":where(table.nv){display:table;border-collapse:collapse;border-style:hidden}",
    ":where(caption.nv){display:table-caption;caption-side:top;text-align:left}",
    ":where(colgroup.nv){display:table-column-group}:where(col.nv){display:table-column}",
    ":where(thead.nv){display:table-header-group}:where(tbody.nv){display:table-row-group}:where(tfoot.nv){display:table-footer-group}",
    ":where(tr.nv){display:table-row}",
    ":where(th.nv,td.nv){display:table-cell;vertical-align:top;width:auto}:where(th.nv){text-align:left}",
    ":where([data-nv-numeric]){font-variant-numeric:tabular-nums}",
    // Tier-1 Forced Colors defaults inside `@layer nv-base`: system COLORS only, never border
    // width/style, so toggling forced colors never changes geometry. Components that must stay
    // outlined reserve their own (transparent) border, which these rules then paint.
    "@media (forced-colors:active){",
    ":where(button.nv,.nv[role=\"button\"],.nv[role=\"tab\"],.nv[role=\"menuitem\"]){border-color:ButtonBorder}",
    ":where(input.nv,textarea.nv){border-color:FieldText;background:Field;color:FieldText}",
    ":where(dialog.nv,.nv[popover],.nv[role=\"dialog\"],.nv[role=\"tooltip\"],.nv[role=\"menu\"],.nv[role=\"listbox\"]){border-color:CanvasText;background:Canvas;color:CanvasText}",
    "}",
    "}",
    ".nv:is(dialog:not([open]),[popover]:not(:popover-open)){display:none}",
    "html:has(dialog.nv[open]:modal){overflow:hidden;scrollbar-gutter:stable}",
    // `--nv-backdrop` carries the `Overlay::backdrop_color` scrim (`HtmlSemanticsWebSystem`).
    "dialog.nv::backdrop{background:var(--nv-backdrop,rgba(15,23,42,.55));backdrop-filter:blur(2px)}",
    ".nv-slot,[data-nv-dsd-host]:not([hidden]){display:contents}[data-nv-dsd-host][hidden]{display:none}",
    // Every mount root scopes its CSS anchor names: islands reuse author ids ([INV:web-multi-surface-isolation]).
    "[data-nv-root]{anchor-scope:all}",
    "[data-nv-mirror=\"directional\"]:dir(rtl){scale:-1 1}",
    // Tier-2 unlayered Forced Colors invariants: focus rings, checked/selected/pressed state
    // highlights, invalid non-color cues, and disabled opacity/GrayText (all wrapped in `:where()`
    // with uniform `0,0,0` specificity so disabled `GrayText` always wins over checked/selected/invalid).
    "@media (forced-colors:active){",
    ":where(button.nv,a.nv,input.nv,textarea.nv,.nv[tabindex]):focus-visible{outline:2px solid Highlight;outline-offset:2px}",
    ":where(.nv[role=\"checkbox\"][aria-checked=\"true\"] > .nv:first-child,.nv[role=\"checkbox\"][aria-checked=\"mixed\"] > .nv:first-child,.nv[role=\"switch\"][aria-checked=\"true\"] > .nv:first-child){border-color:Highlight}",
    ":where(.nv[aria-selected=\"true\"],.nv[aria-pressed=\"true\"]){border-color:Highlight}",
    ":where(input.nv[aria-invalid=\"true\"],textarea.nv[aria-invalid=\"true\"]){border-width:2px;border-style:dashed;border-color:LinkText}",
    ":where(button.nv:disabled,input.nv:disabled,textarea.nv:disabled,.nv[aria-disabled=\"true\"],.nv[aria-disabled=\"true\"] .nv,.nv:has(> input.nv:disabled,> textarea.nv:disabled) > .nv){opacity:1!important;color:GrayText;border-color:GrayText}",
    "dialog.nv::backdrop{background:Canvas;opacity:.75}",
    "svg.nv{forced-color-adjust:auto}",
    "canvas.nv,[data-nv-preserve-color]{forced-color-adjust:none}",
    "}"
);

pub use nativeview_abi::num::canonical_f32_bits;

const BASE62: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Naming style for generated CSS utility and content-addressed classes.
///
/// Defaults to [`Self::Readable`] in debug builds (`cfg!(debug_assertions)`) for self-describing
/// DevTools markup (`nv-c-pointer`, `nv-s-02c9ed85`), and [`Self::Compact`] in release builds
/// for short namespaced tokens (`_c1`, `_s1K9p2a`). Override per [`crate::WebBackend`] or
/// [`crate::StyleSheetCache`] when SSR and client need an explicit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CssClassNaming {
    /// Human-readable prefixes + 8-hex 32-bit XXH64 hash (`n<8hex>`, `nv-s-<8hex>`, `nv-c-pointer`).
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

    /// Infers the naming mode from an SSR-emitted class token in `data-nv-hashes`, returning
    /// `None` for shared static classes (such as `nv-ch`) or unrelated tokens.
    pub(crate) fn infer_from_class(cls: &str) -> Option<Self> {
        let bytes = cls.as_bytes();
        // Match complete compact tokens, so app classes like `_card` or `_nav` stay available.
        if matches!(bytes, [b'_', b'c', b'0'..=b'9' | b'a'..=b'd'])
            || (bytes.len() == 8
                && matches!(bytes.get(..2), Some(b"_n" | b"_s" | b"_m" | b"_q" | b"_p"))
                && matches!(bytes[2], b'0'..=b'4') // Leading digit of a six-digit base62 u32.
                && bytes[3..].iter().all(u8::is_ascii_alphanumeric))
        {
            return Some(Self::Compact);
        }
        if cls.starts_with("nv-") {
            // Static naming-agnostic base classes (`nv-ch`, `nv-pressable`, etc.) are identical in
            // both `Compact` and `Readable` builds; only cursor utilities (`nv-c-*`) and hashed
            // readable classes (`nv-*-<8hex>`) identify `Readable`.
            if cls.starts_with("nv-c-")
                || (bytes.len() >= 12
                    && bytes[bytes.len() - 9] == b'-'
                    && bytes[bytes.len() - 8..].iter().all(u8::is_ascii_hexdigit))
            {
                return Some(Self::Readable);
            }
            return None;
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
    let mut h = nativeview_abi::Xxh64Hasher::new(0);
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
            let mut h = nativeview_abi::Xxh64Hasher::new(0);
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
pub(crate) fn write_compact_length(l: Length, out: &mut String) {
    if l.is_points() {
        write_px(l.value(), out);
    } else if l.is_percent() {
        write_pct(l.value(), out);
    } else if let Some(unit) = l.container_unit() {
        write_f32(out, canonical_f32(l.value()));
        out.push_str(unit.css_suffix());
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
    let composed_hpad = layout_ext::node_needs_composed_hpad(store, id);
    write_store_node_css_scoped_opts(store, id, include_compositor, id_scope, composed_hpad, |_| {}, out);
}

pub(crate) fn write_store_node_css_scoped_opts(
    store: &NodeStore,
    id: NodeId,
    include_compositor: bool,
    id_scope: Option<&str>,
    composed_hpad: bool,
    write_plugin_decls: impl FnOnce(&mut String),
    out: &mut String,
) {
    let size_ct = store
        .try_row::<Layout>(id)
        .map_or(ContainerType::Normal, |l| l.container_type());
    let anchored_ct = crate::overlay_anchor::is_anchored_query_container(store, id);
    if size_ct != ContainerType::Normal || anchored_ct {
        out.push_str("container-type:");
        if size_ct != ContainerType::Normal {
            out.push_str(size_ct.keyword());
            if anchored_ct {
                out.push(' ');
            }
        }
        if anchored_ct {
            out.push_str("anchored");
        }
        out.push(';');
    }
    if let Some(resp) = store.try_row::<nativeview_tables::tables::Responsive>(id) {
        let cname = resp.container_name();
        if nativeview_tables::container::is_valid_container_name(cname) {
            out.push_str("container-name:");
            out.push_str(cname);
            out.push(';');
        }
    }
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
        match l.direction() {
            Direction::Inherit => {}
            Direction::Ltr => out.push_str("direction:ltr;--nv-rtl:0;"),
            Direction::Rtl => out.push_str("direction:rtl;--nv-rtl:1;"),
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
        for (prop, len) in [
            ("flex-basis:", l.flex_basis()),
            ("width:", l.width()),
            ("height:", l.height()),
            ("min-width:", l.min_width()),
            ("min-height:", l.min_height()),
            ("max-width:", l.max_width()),
            ("max-height:", l.max_height()),
        ] {
            if !len.is_auto() {
                out.push_str(prop);
                write_compact_length(len, out);
                out.push(';');
            }
        }
        if let Some(ar) = l.aspect_ratio().filter(|&r| r.is_finite() && r > 0.0) {
            out.push_str("aspect-ratio:");
            write_compact_num(ar, out);
            out.push(';');
        }
        for (prop, len) in [
            ("top:", l.inset_top()),
            ("right:", l.inset_right()),
            ("bottom:", l.inset_bottom()),
            ("left:", l.inset_left()),
        ] {
            if !len.is_auto() {
                out.push_str(prop);
                write_compact_length(len, out);
                out.push(';');
            }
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
        let emit_edge = |prop: &str, len: Length, allow_auto: bool, out: &mut String| {
            if (allow_auto && len.is_auto()) || (!len.is_auto() && len.value() != 0.0) {
                out.push_str(prop);
                write_compact_length(len, out);
                out.push(';');
            }
        };
        let px = |len: Length| if len.is_points() { len.value() } else { 0.0 };
        let pad_lens = [l.padding_top(), l.padding_right(), l.padding_bottom(), l.padding_left()];
        let ex_l = layout_ext::snap_non_neg_px(l.padding_phys_left());
        let ex_r = layout_ext::snap_non_neg_px(l.padding_phys_right());
        if composed_hpad {
            emit_edge("padding-top:", pad_lens[0], false, out);
            emit_edge("padding-bottom:", pad_lens[2], false, out);
            layout_ext::write_composed_base_hpad(Some(l), out);
        } else if ex_l > 0.0 || ex_r > 0.0 {
            emit_edge("padding-top:", pad_lens[0], false, out);
            emit_edge("padding-bottom:", pad_lens[2], false, out);
            layout_ext::write_directional_padding_css(
                l.direction(), l.padding_inline_logical(), pad_lens[3], pad_lens[1], ex_l, ex_r, out,
            );
        } else if l.padding_inline_logical() || pad_lens.iter().any(|x| !x.is_points()) {
            emit_edge("padding-top:", pad_lens[0], false, out);
            emit_edge("padding-bottom:", pad_lens[2], false, out);
            emit_edge(if l.padding_inline_logical() { "padding-inline-start:" } else { "padding-left:" }, pad_lens[3], false, out);
            emit_edge(if l.padding_inline_logical() { "padding-inline-end:" } else { "padding-right:" }, pad_lens[1], false, out);
        } else {
            let pad = EdgeInsets { top: px(pad_lens[0]), right: px(pad_lens[1]), bottom: px(pad_lens[2]), left: px(pad_lens[3]) };
            if pad.top != 0.0 || pad.right != 0.0 || pad.bottom != 0.0 || pad.left != 0.0 {
                out.push_str("padding:");
                write_compact_edges(pad, out);
                out.push(';');
            }
        }
        let mar_lens = [l.margin_top(), l.margin_right(), l.margin_bottom(), l.margin_left()];
        if l.margin_inline_logical() || mar_lens.iter().any(|x| !x.is_points()) {
            emit_edge("margin-top:", mar_lens[0], true, out);
            emit_edge("margin-bottom:", mar_lens[2], true, out);
            emit_edge(if l.margin_inline_logical() { "margin-inline-start:" } else { "margin-left:" }, mar_lens[3], true, out);
            emit_edge(if l.margin_inline_logical() { "margin-inline-end:" } else { "margin-right:" }, mar_lens[1], true, out);
        } else {
            let mar = EdgeInsets { top: px(mar_lens[0]), right: px(mar_lens[1]), bottom: px(mar_lens[2]), left: px(mar_lens[3]) };
            if mar.top != 0.0 || mar.right != 0.0 || mar.bottom != 0.0 || mar.left != 0.0 {
                out.push_str("margin:");
                write_compact_edges(mar, out);
                out.push(';');
            }
        }
    } else if composed_hpad {
        layout_ext::write_composed_base_hpad(None, out);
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

    paint::write_visual_and_typography_css(store, id, include_compositor, write_plugin_decls, out);
    crate::overlay_anchor::write_overlay_anchor_css_scoped(store, id, id_scope, out);
}
