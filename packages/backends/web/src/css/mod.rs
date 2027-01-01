//! Base reset CSS, compact CSS formatting utilities, and direct `NodeStore` word-table CSS
//! emission (`write_store_node_css`).

use nativeview_abi::num::{write_f32, write_i64};
use nativeview_abi::EdgeInsets;
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, CalcTable, CalcTableView, ContainerType,
    Direction, Display, FlexDirection, FlexWrap, JustifyContent, Layout, Position, ScrollSnapAlign,
    ScrollSnapStop, Typography,
};
use nativeview_store::{Length, NodeId, NodeStore};

pub(crate) mod borders;
pub mod box_shape;
pub mod filter;
pub(crate) mod class_tokens;
pub mod layout_ext;
pub mod media;
pub(crate) mod list;
pub(crate) mod paint;
pub mod patch;
mod resolved_style;
pub mod state;
pub mod stylesheet;
pub(crate) mod text;
pub(crate) mod tokens;
pub(crate) mod values;
pub mod view_transition;
#[cfg(test)] mod tokens_tests;

pub use class_tokens::{
    format_content_class, format_content_class_with, format_plugin_class, CssClassNaming,
};
pub use box_shape::{
    BoxShapeWebTier, SHAPE_CHROME_ATTR, classify_box_shape_web,
    native_border_supports_condition, needs_wasm_box_shape_overlay, needs_wasm_clip_path_overlay,
    write_css_border_shape, write_css_clip_shape, write_path_data, write_path_data_view,
};
pub use paint::{
    compute_fading_edge_alphas, pointer_near_scrollbar_edge, write_compositor_css,
    write_interaction_css, write_transform_css,
};
pub use text::{
    write_font_family_css, write_font_settings, write_font_style_css, write_text_decoration_css,
    write_text_decoration_style_css, write_text_transform_css, write_text_wrap_css,
    write_user_select_css, FontSettingCss,
};
pub use tokens::write_semantic_color_var;

pub use values::{
    write_background_decl, write_background_shorthand, write_box_shadows, write_calc_expr, write_calc_px, write_grid_tracks,
    write_pct, write_px, write_transform_decls, write_transform_patch_decls, write_transform_value,
    Keyword, WriteCss,
};
pub use view_transition::{
    derive_view_transition_name, ViewTransitionNameScope, VIEW_TRANSITION_NAME_PREFIX,
};

/// Compact CSS reset injected once into `<style data-nv-base>`.
///
/// Wraps structural & element-qualified defaults in `:where(...)` (zero specificity) so every
/// deduplicated `.nXXXXXXXX` class rule (`0,1,0`) cleanly overrides defaults such as
/// `display:inline`, `color`, `padding`, and `background-color`, while keeping closed `<dialog>`
/// and `[popover]` overlays hidden at higher specificity.
pub const NV_BASE_RESET_CSS: &str = concat!(
    "@layer nv-base,nv-s,nv-m,nv-cq,nv-mcq,",
    "nv-st0,nv-st0-m,nv-st0-cq,nv-st0-mcq,",
    "nv-st1,nv-st1-m,nv-st1-cq,nv-st1-mcq,",
    "nv-st2,nv-st2-m,nv-st2-cq,nv-st2-mcq,",
    "nv-st3,nv-st3-m,nv-st3-cq,nv-st3-mcq,",
    "nv-st4,nv-st4-m,nv-st4-cq,nv-st4-mcq,",
    "nv-st5,nv-st5-m,nv-st5-cq,nv-st5-mcq,",
    "nv-st6,nv-st6-m,nv-st6-cq,nv-st6-mcq,",
    "nv-st7,nv-st7-m,nv-st7-cq,nv-st7-mcq,",
    "nv-st8,nv-st8-m,nv-st8-cq,nv-st8-mcq;",
    "@property --nv-ft{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-fb{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-fl{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-fr{syntax:\"<number>\";inherits:false;initial-value:1}",
    "@property --nv-rtl{syntax:\"<number>\";inherits:true;initial-value:0}",
    "@property --nv-sb-inline{syntax:\"<length>\";inherits:true;initial-value:0px}",
    "@property --nv-sb-block{syntax:\"<length>\";inherits:true;initial-value:0px}",
    "@property --nv-pl{syntax:\"<length-percentage>\";inherits:false;initial-value:0px}",
    "@property --nv-pr{syntax:\"<length-percentage>\";inherits:false;initial-value:0px}",
    "@property --nv-pil{syntax:\"<number>\";inherits:false;initial-value:0}",
    "@property --nv-pxl{syntax:\"<length>\";inherits:false;initial-value:0px}",
    "@property --nv-pxr{syntax:\"<length>\";inherits:false;initial-value:0px}",
    "@property --nv-bs-eff-bc{syntax:\"*\";inherits:false}",
    "@property --nv-bs-eff-clip{syntax:\"*\";inherits:false}",
    "@property --nv-bg-img{syntax:\"*\";inherits:false}",
    "@keyframes nv-ft{from{--nv-ft:1}to{--nv-ft:0}}",
    "@keyframes nv-fb{from{--nv-fb:0}to{--nv-fb:1}}",
    "@keyframes nv-fl{from{--nv-fl:1}to{--nv-fl:0}}",
    "@keyframes nv-fr{from{--nv-fr:0}to{--nv-fr:1}}",
    "@layer nv-base{",
    // Switch-frame transition suppression (e.g. theme skin/polarity flip): `!important` in the
    // lowest cascade layer wins over every transition across all 40 layers without interrupting
    // ongoing keyframe animations or scroll-driven fading edges.
    ".nv-no-transition,.nv-no-transition *,.nv-no-transition *::before,.nv-no-transition *::after{transition:none!important}",
    // `ColorSchemeHint::Auto` follows the OS like Skia does: `light-dark()` resolves to the dark
    // value under a dark OS. Zero specificity in the base layer, so an explicit `Light` / `Dark`
    // hint on any node still wins.
    ":where(:root){color-scheme:light dark}",
    ":where(:is(.nv svg,svg.nv) :is(path,rect,circle,ellipse,line,polygon,polyline,image,use,text)",
    ":not([transform],[transform-origin])){transform-box:fill-box;transform-origin:center}",
    "*,*::before,*::after{box-sizing:border-box}",
    ":where(:root:dir(rtl),[dir=\"rtl\" i],[dir=\"auto\" i]:dir(rtl)){--nv-rtl:1}",
    ":where([dir=\"ltr\" i],[dir=\"auto\" i]:dir(ltr)){--nv-rtl:0}",
    ":where(html,body){margin:0;padding:0;min-height:100%}",
    ":where(body){display:flex;flex-direction:column;min-height:100dvh}",
    ":where(#app){display:flex;flex-direction:column;flex:1 1 auto;width:100%}",
    ":where(.nv){display:flex;flex-direction:column;min-width:0;min-height:0}",
    // A border without a color is invisible, as on native hosts; CSS would give it the color of the
    // text. No rule below may use the `border` shorthand, which takes this back. Controls the
    // browser draws keep its border.
    ":where(.nv:not(input,select,hr)){border-color:transparent}",
    // Scroll content keeps CSS's automatic minimum size on the scrolling axes: with the `min-*:0`
    // reset above, `flex-shrink:1` children would otherwise be squeezed to fit the viewport and
    // the container would never scroll. `auto` only binds on the parent's main axis.
    ":where(.nv-sy>.nv){min-height:auto}",
    ":where(.nv-sx>.nv){min-width:auto}",
    // Virtualized scroll viewports have explicit bounds and high-frequency inner row churn:
    // isolate their layout/style invalidations from the rest of the document.
    ":where(.nv-sv){contain:layout style}",
    // Scroll-driven fading-edge alpha channels (`1` = opaque when not scrollable or at edge).
    // Pixel-bounded `animation-range` ramps linearly over `0..var(--nv-fe)` on long feeds and
    // proportionally on short overflows, matching native Skia/UIKit/Android fading physics.
    "@supports (animation-timeline:scroll()){",
    ":where(.nv-fey){animation-name:nv-ft,nv-fb;animation-timing-function:linear;animation-fill-mode:both;animation-timeline:scroll(self y),scroll(self y);animation-range:0px var(--nv-fe,0px),calc(100% - var(--nv-fe,0px)) 100%}",
    ":where(.nv-fex){animation-name:nv-fl,nv-fr;animation-timing-function:linear;animation-fill-mode:both;animation-timeline:scroll(self inline),scroll(self inline);animation-range:0px var(--nv-fe,0px),calc(100% - var(--nv-fe,0px)) 100%}",
    ":where(.nv-fey.nv-fex){animation-name:nv-ft,nv-fb,nv-fl,nv-fr;animation-timeline:scroll(self y),scroll(self y),scroll(self inline),scroll(self inline);animation-range:0px var(--nv-fe,0px),calc(100% - var(--nv-fe,0px)) 100%,0px var(--nv-fe,0px),calc(100% - var(--nv-fe,0px)) 100%}",
    "}",
    // On overlay-scrollbar hosts (`offsetWidth - clientWidth == 0`), standardize visible native
    // fading-edge scrollbars to `scrollbar-width: thin`. Idle `Scrollbars::Auto` containers keep
    // `--nv-sb-inline/block: 0px` (zero unfaded notch); `Scrollbars::Always` (`.nv-sba`) reserves
    // the 12px thin overlay strip persistently while active `Auto` containers reserve it on scroll/hover.
    ":where(:root[data-nv-overlay-scrollbars=\"true\"] .nv-fey,:root[data-nv-overlay-scrollbars=\"true\"] .nv-fex){scrollbar-width:thin}",
    ":where(:root[data-nv-overlay-scrollbars=\"true\"] .nv-sba){--nv-sb-inline:12px;--nv-sb-block:12px}",
    // The surface root fills its host: a flex host container (the web shell's `#app`) grows it
    // to the full viewport, like native surfaces, instead of ending where the content does.
    ":where(.nv-r){display:flex;flex-direction:column;flex:1 1 auto;width:100%;min-width:0}",
    ":where(span.nv){display:inline;color:inherit;font-size:inherit;font-weight:inherit;text-align:inherit;max-width:100%}",
    ":where(.nv-sx span.nv){max-width:none}",
    ":where(.nv-p){display:block}",
    ":where(.nv-i){display:inline}",
    ":where(.nv:is(b,strong,i,em,u,s,code,small,sup,sub,kbd,span)){display:inline}",
    ":where(br.nv){display:inline;width:auto;height:auto}",
    crate::css::list::list_base_css!(),
    // Margins default to 0 like on native hosts: drop user-agent heading, paragraph, and `pre` margins.
    ":where(h1.nv,h2.nv,h3.nv,h4.nv,h5.nv,h6.nv,p.nv,pre.nv){margin:0}",
    // A heading is as large and as bold as its style says. Without one it looks like the text around it, as on native hosts.
    ":where(h1.nv,h2.nv,h3.nv,h4.nv,h5.nv,h6.nv){font-size:inherit;font-weight:inherit}",
    ":where(pre.nv>code){display:flex;flex-direction:column;width:100%;min-width:0}",
    ":where(a.nv){color:inherit;text-decoration:none}",
    ":where(button.nv){background:none;border-style:none;padding:0;font-family:inherit;color:inherit;text-align:inherit;cursor:pointer}",
    ":where(button.nv:disabled,.nv[aria-disabled=\"true\"]){cursor:not-allowed}",
    ":where([data-nv-capture=\"primary\"]){touch-action:none;user-select:none}",
    // Hit outset (`Interaction::hit_outset_*`): an invisible, unpainted `::before` ring grown by the
    // four `--nv-ho*` sides (`:not(.nv-mk)` avoids list-marker `::before`). A static node becomes
    // `position: relative` to anchor it.
    ":where(.nv-ho){position:relative}",
    ":where(.nv-ho:not(.nv-mk))::before{content:\"\";position:absolute;top:calc(-1*var(--nv-hot,0px));right:calc(-1*var(--nv-hor,0px));bottom:calc(-1*var(--nv-hob,0px));left:calc(-1*var(--nv-hol,0px))}",
    // Overlays are their own surfaces on native hosts: text wrapping does not follow the anchor's
    // DOM parent (a hover card inside a code block's `<pre>` must still wrap).
    ":where(dialog.nv,.nv[popover]){margin:0;padding:0;border-style:none;background:transparent;color:inherit;white-space:normal;inset:auto;max-width:none;max-height:none;overflow:visible}",
    ":where(input.nv,textarea.nv){font-family:inherit}:where(textarea.nv){resize:none}",
    ":where(input.nv:not([type=\"checkbox\"],[type=\"radio\"],[type=\"range\"],[type=\"color\"],[data-nv-date-picker],[data-nv-time-picker]),textarea.nv){margin:0;padding:0;color:inherit;background:transparent;border-style:none;border-color:transparent;outline:none}",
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
    ":where(dialog.nv,.nv[popover],.nv[role=\"dialog\"],.nv[role=\"tooltip\"],.nv[role=\"menu\"],.nv[role=\"listbox\"],.nv[data-slot=\"popover-arrow\"],.nv[data-slot=\"tooltip-arrow\"]){border-color:CanvasText;background:Canvas;color:CanvasText}",
    "}",
    "}",
    ".nv:is(dialog:not([open]),[popover]:not(:popover-open)){display:none!important}",
    "html:has(dialog.nv[open]:modal){overflow:hidden;scrollbar-gutter:stable}",
    "html:has(dialog.nv[open]:modal) body,html[data-nv-scroll-locked=\"true\"],html[data-nv-scroll-locked=\"true\"] body{overflow:hidden;overscroll-behavior:none;scrollbar-gutter:stable}",
    // `--nv-backdrop` / `--nv-backdrop-filter` carry scrim & blur from `HtmlSemanticsWebSystem`.
    "dialog.nv::backdrop{background:var(--nv-backdrop,rgba(15,23,42,.55));backdrop-filter:var(--nv-backdrop-filter,blur(2px))}",
    ".nv[data-nv-plain-popover]::backdrop{background:var(--nv-backdrop,transparent);backdrop-filter:var(--nv-backdrop-filter,none)}",
    ".nv-slot,[data-nv-dsd-host]:not([hidden]){display:contents}[data-nv-dsd-host][hidden]{display:none}",
    // A root is where an open overlay with `position:absolute` starts, see `overlay_anchor.rs`.
    "[data-nv-root]{anchor-scope:all;anchor-name:--nv-surface}",
    "[data-nv-mirror=\"directional\"]:dir(rtl){scale:-1 1}",
    // Tier-2 unlayered Forced Colors invariants (`:where()` uniform 0,0,0 specificity so disabled wins).
    "@media (forced-colors:active){",
    ":where(button.nv,a.nv,input.nv,textarea.nv,.nv[tabindex]):focus-visible{outline:2px solid Highlight!important;outline-offset:2px!important}",
    ":where(.nv[role=\"checkbox\"][aria-checked=\"true\"] > .nv:first-child,.nv[role=\"checkbox\"][aria-checked=\"mixed\"] > .nv:first-child,.nv[role=\"switch\"][aria-checked=\"true\"] > .nv:first-child){border-color:Highlight!important}",
    ":where(.nv[aria-selected=\"true\"],.nv[aria-pressed=\"true\"]){border-color:Highlight!important}",
    ":where(input.nv[aria-invalid=\"true\"],textarea.nv[aria-invalid=\"true\"]){border-width:2px!important;border-style:dashed!important;border-color:LinkText!important}",
    ":where(.nv[data-slot=\"slider-rail\"],.nv[data-slot=\"range-slider-rail\"]){forced-color-adjust:none!important;background:Canvas!important;border-color:CanvasText!important}",
    ":where(.nv[data-slot=\"slider-fill\"],.nv[data-slot=\"range-slider-fill\"]){forced-color-adjust:none!important;background:Highlight!important;border-color:Highlight!important}",
    ":where(.nv[data-slot=\"slider-thumb\"],.nv[data-slot=\"range-slider-thumb-low\"],.nv[data-slot=\"range-slider-thumb-high\"]){forced-color-adjust:none!important;background:Canvas!important;border-color:Highlight!important}",
    ":where(.nv[data-slot=\"slider-tick\"],.nv[data-slot=\"slider-neutral-marker\"]){forced-color-adjust:none!important;background:CanvasText!important}",
    ":where(.nv[data-slot=\"spinner-ring\"]){forced-color-adjust:none!important;border-color:CanvasText!important;border-top-color:Highlight!important}",
    ":where(.nv[data-slot=\"skeleton-line\"]){border-color:GrayText!important}",
    ":where(.nv[data-slot=\"hold-to-confirm-fill\"]){forced-color-adjust:none!important;opacity:1!important;background:transparent!important;border-bottom:3px solid Highlight!important;border-inline-end-color:Highlight!important}",
    ":where(svg.nv){color:CanvasText!important}",
    ":where(button.nv svg.nv){color:ButtonText!important}",
    ":where(a.nv svg.nv){color:LinkText!important}",
    ":where(button.nv:disabled,button.nv:disabled svg.nv,input.nv:disabled,textarea.nv:disabled,.nv[aria-disabled=\"true\"],.nv[aria-disabled=\"true\"] .nv,.nv:has(> input.nv:disabled,> textarea.nv:disabled) > .nv){opacity:1!important;color:GrayText!important;border-color:GrayText!important}",
    ":where(.nv[aria-disabled=\"true\"] .nv[data-slot=\"slider-fill\"],.nv[aria-disabled=\"true\"] .nv[data-slot=\"range-slider-fill\"]){background:GrayText!important;border-color:GrayText!important}",
    ":where(.nv[aria-disabled=\"true\"] .nv[data-slot=\"hold-to-confirm-fill\"]){background:transparent!important;border-color:GrayText!important}",
    ":where(.nv[aria-disabled=\"true\"] .nv[data-slot=\"slider-thumb\"],.nv[aria-disabled=\"true\"] .nv[data-slot=\"range-slider-thumb-low\"],.nv[aria-disabled=\"true\"] .nv[data-slot=\"range-slider-thumb-high\"],.nv[data-slot=\"range-slider-thumb-low\"][aria-disabled=\"true\"],.nv[data-slot=\"range-slider-thumb-high\"][aria-disabled=\"true\"]){background:Canvas!important;border-color:GrayText!important}",
    "dialog.nv::backdrop,.nv[data-nv-plain-popover=\"modal\"]::backdrop,.nv[data-nv-plain-popover][aria-modal=\"true\"]::backdrop{background:Canvas;opacity:.75}",
    "svg.nv{forced-color-adjust:auto}",
    "canvas.nv,[data-nv-preserve-color]{forced-color-adjust:none}",
    "}"
);

pub use nativeview_abi::num::canonical_f32_bits;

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

/// Two-layer `CalcTableView` lookup (patch table with per-slot fallback to the node's base table).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CalcTables<'a> {
    pub(crate) primary: Option<CalcTableView<'a>>,
    pub(crate) fallback: Option<CalcTableView<'a>>,
}

impl<'a> CalcTables<'a> {
    pub(crate) const EMPTY: Self = Self { primary: None, fallback: None };

    #[inline(always)]
    pub(crate) const fn single(table: Option<CalcTableView<'a>>) -> Self {
        Self { primary: table, fallback: None }
    }

    #[inline(always)]
    pub(crate) fn get(self, slot: u16) -> Option<nativeview_tables::tables::CalcExprView<'a>> {
        self.primary
            .and_then(|t| t.get(slot))
            .or_else(|| self.fallback.and_then(|t| t.get(slot)))
    }
}

#[inline]
pub(crate) fn write_compact_length(l: Length, out: &mut String) {
    write_compact_length_with_calc(l, CalcTables::EMPTY, out);
}

#[inline]
pub(crate) fn write_compact_length_with_calc(
    l: Length,
    calc_table: CalcTables<'_>,
    out: &mut String,
) {
    if l.is_points() {
        write_px(l.value(), out);
    } else if l.is_percent() {
        write_pct(l.value(), out);
    } else if let Some(unit) = l.container_unit() {
        write_f32(out, canonical_f32(l.value()));
        out.push_str(unit.css_suffix());
    } else if let Some(unit) = l.viewport_unit() {
        write_f32(out, canonical_f32(l.value()));
        out.push_str(unit.css_suffix());
    } else if l.is_min_content() {
        out.push_str("min-content");
    } else if l.is_max_content() {
        out.push_str("max-content");
    } else if l.is_fit_content() {
        match l.fit_content_limit() {
            Some(px) => {
                out.push_str("fit-content(");
                write_px(px, out);
                out.push(')');
            }
            None => out.push_str("fit-content"),
        }
    } else if (cfg!(not(target_arch = "wasm32")) || nativeview_tables::usage::calc_exprs_used())
        && let Some(slot) = l.calc_slot()
    {
        if let Some(expr) = calc_table.get(slot) {
            write_calc_expr(expr, out);
        } else {
            out.push_str("auto");
        }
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

/// Emits structural + paint CSS declarations for `id` directly from `NodeStore` word tables.
pub fn write_store_node_css(store: &NodeStore, id: NodeId, include_compositor: bool, out: &mut String) {
    write_store_node_css_scoped(store, id, include_compositor, None, out);
}

/// Same as [`write_store_node_css`], applying `id_scope` to CSS Anchor Positioning names.
pub fn write_store_node_css_scoped(store: &NodeStore, id: NodeId, include_compositor: bool, id_scope: Option<&str>, out: &mut String) {
    let composed_hpad = layout_ext::node_needs_composed_hpad(store, id);
    write_store_node_css_scoped_opts(store, id, include_compositor, id_scope, composed_hpad, false, |_| {}, &mut resolved_style::GeometrySpans::default(), out);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn write_store_node_css_scoped_opts(
    store: &NodeStore,
    id: NodeId,
    include_compositor: bool,
    id_scope: Option<&str>,
    composed_hpad: bool,
    replaced_box: bool,
    write_plugin_decls: impl FnOnce(&mut String),
    geometry: &mut resolved_style::GeometrySpans,
    out: &mut String,
) {
    let size_ct = store
        .try_row::<Layout>(id)
        .map_or(ContainerType::Normal, |l| l.container_type());
    let anchored_ct = nativeview_tables::usage::anchor_used()
        && crate::overlay_anchor::is_anchored_query_container(store, id);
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
        let calc_table = CalcTables::single(
            if !nativeview_tables::usage::calc_exprs_used() || l.calc_exprs().is_none() {
                None
            } else {
                store.resource::<CalcTable>(l.calc_exprs())
            },
        );
        if !l.flex_basis().is_auto() {
            out.push_str("flex-basis:");
            write_compact_length_with_calc(l.flex_basis(), calc_table, out);
            out.push(';');
        }
        if l.order() != 0 {
            out.push_str("order:");
            write_i64(out, i64::from(l.order()));
            out.push(';');
        }
        let (stretch_x, stretch_y) = if replaced_box {
            (false, false)
        } else {
            crate::table::css_lock::inset_stretched_axes(l)
        };
        let size_start = out.len();
        for (prop, len, force_auto) in [
            ("width:", l.width(), stretch_x),
            ("height:", l.height(), stretch_y),
            ("min-width:", l.min_width(), false),
            ("min-height:", l.min_height(), false),
            ("max-width:", l.max_width(), false),
            ("max-height:", l.max_height(), false),
        ] {
            if !len.is_auto() {
                out.push_str(prop);
                write_compact_length_with_calc(len, calc_table, out);
                out.push(';');
            } else if force_auto {
                out.push_str(prop);
                out.push_str("auto;");
            }
        }
        geometry.size = size_start..out.len();
        if let Some(ar) = l.aspect_ratio().filter(|&r| r.is_finite() && r > 0.0) {
            out.push_str("aspect-ratio:");
            write_compact_num(ar, out);
            out.push(';');
        }
        let inset_start = out.len();
        for (prop, len) in [
            ("top:", l.inset_top()),
            ("right:", l.inset_right()),
            ("bottom:", l.inset_bottom()),
            ("left:", l.inset_left()),
        ] {
            if !len.is_auto() {
                out.push_str(prop);
                write_compact_length_with_calc(len, calc_table, out);
                out.push(';');
            }
        }
        geometry.inset = inset_start..out.len();
        let non_zero_len = |len: Length| {
            !len.is_auto() && (len.is_calc() || len.is_intrinsic_keyword() || len.value() != 0.0)
        };
        if !l.row_gap().is_auto() {
            out.push_str("row-gap:");
            write_compact_length_with_calc(l.row_gap(), calc_table, out);
            out.push(';');
        }
        if !l.column_gap().is_auto() {
            out.push_str("column-gap:");
            write_compact_length_with_calc(l.column_gap(), calc_table, out);
            out.push(';');
        }
        let emit_edge = |prop: &str, len: Length, allow_auto: bool, out: &mut String| {
            if (allow_auto && len.is_auto()) || non_zero_len(len) {
                out.push_str(prop);
                write_compact_length_with_calc(len, calc_table, out);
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
            layout_ext::write_composed_base_hpad(Some(l), calc_table, out);
        } else if ex_l > 0.0 || ex_r > 0.0 {
            emit_edge("padding-top:", pad_lens[0], false, out);
            emit_edge("padding-bottom:", pad_lens[2], false, out);
            layout_ext::write_directional_padding_css_with_calc(
                l.direction(),
                l.padding_inline_logical(),
                pad_lens[3],
                pad_lens[1],
                ex_l,
                ex_r,
                calc_table,
                out,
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
        match l.scroll_snap_align() {
            ScrollSnapAlign::None => {}
            ScrollSnapAlign::Start => out.push_str("scroll-snap-align:start;"),
            ScrollSnapAlign::Center => out.push_str("scroll-snap-align:center;"),
            ScrollSnapAlign::End => out.push_str("scroll-snap-align:end;"),
        }
        if l.scroll_snap_stop() == ScrollSnapStop::Always {
            out.push_str("scroll-snap-stop:always;");
        }
    } else if composed_hpad {
        layout_ext::write_composed_base_hpad(None, CalcTables::EMPTY, out);
    }

    paint::write_grid_layout_and_item_css(store, id, out);
    paint::write_visual_and_typography_css(store, id, include_compositor, write_plugin_decls, out);
    if let Some(t) = store.try_row::<Typography>(id) && t.is_text_wrap_explicit() {
        write_text_wrap_css(t.text_wrap(), out);
    }
    if nativeview_tables::usage::anchor_used() {
        crate::overlay_anchor::write_overlay_anchor_css_scoped(store, id, id_scope, out);
    }
}

/// Fallback CSS length for `--nv-sb-inline` / `--nv-sb-block` fading-edge scrollbar exemption:
/// - `classic_gutter_px > 0`: classic scrollbars occupy `border-box \ padding-box` (exempted with
///   exact browser geometry by the mask), so the inside-padding strip is `"0px"`.
/// - `classic_gutter_px <= 0`: browsers expose no DOM metric for overlay scrollbar thickness;
///   paired with `scrollbar-width: thin`, `"12px"` clears hover-expanded macOS/WebKit thin overlay
///   thumbs without leaving a wide unfaded band (hosts may override `--nv-sb-inline`/`--nv-sb-block`
///   with `data-nv-sb-custom`, and `ScrollArea::ThinOverlay` avoids masking thumbs structurally
///   via sibling tracks).
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) const fn overlay_scrollbar_exemption_css(classic_gutter_px: i32) -> &'static str {
    if classic_gutter_px > 0 { "0px" } else { "12px" }
}

#[cfg(test)]
mod overlay_scrollbar_exemption_tests {
    use super::overlay_scrollbar_exemption_css;

    #[test]
    fn overlay_scrollbar_exemption_distinguishes_classic_vs_standardized_thin_overlay() {
        assert_eq!(overlay_scrollbar_exemption_css(15), "0px");
        assert_eq!(overlay_scrollbar_exemption_css(1), "0px");
        assert_eq!(overlay_scrollbar_exemption_css(0), "12px");
    }
}
