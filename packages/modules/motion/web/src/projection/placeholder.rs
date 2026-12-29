//! Responsive/state placeholder CSS compilation, lifted pixel padding resolution, and
//! reparented CSS custom property / theme inheritance for [`super::WebProjection`].
//!
//! Pure Rust against [`NodeStore`] (zero DOM readback, fully host-testable):
//! - Placeholder CSS sits in the backend's Option-5 cascade ladder: measured pixel fallback in
//!   `@layer nv-base`, structural declarations in `@layer nv-s`, `show_on` media hide rules in
//!   `@layer nv-m`, and compiled [`StyleRules`](nativeview_tables::rules::StyleRules) in their
//!   exact `@layer` slots, followed by an unlayered visual-only invisibility shield. Intrinsic
//!   `auto`-sized nodes hold their measured box while authored responsive/container/state sizing
//!   rules continue to respond dynamically during flights.
//! - Lifted (`position: fixed`) nodes with percent or container-unit padding resolve those sides
//!   to pixels against their pre-lift containing block / query container so lifting never inflates
//!   padding to viewport proportions.
//! - Non-popover fallbacks that must reparent out of a transformed/filtered/contained ancestor
//!   inherit their scoped [`TokenPalette`](nativeview_store::TokenPalette) `--nv-*` custom
//!   properties, writing direction (`--nv-rtl`), `color-scheme`, and inherited typography.

use std::fmt::Write as _;

use nativeview_abi::num::{write_f32, write_u64};
use nativeview_abi::{ColorRgba, SemanticColor};
use nativeview_backend_web::css::media::write_negated_media_css_conditions;
use nativeview_backend_web::css::state::{compile_node_style_rules_view_with, CompiledStyleRule};
use nativeview_backend_web::css::{
    write_font_family_css, write_font_style_css, write_px, write_semantic_color_var,
    write_store_node_css, write_text_transform_css, CssClassNaming, Keyword, WriteCss,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{ContainerUnit, Length, NodeId, NodeStore};
use nativeview_tables::interaction::{node_selectors_of, style_rules_of};
use nativeview_tables::tables::{
    ColorSchemeHint, ContainerType, Direction, Display, Layout, Responsive, Typography, Visual,
    WhiteSpace,
};

/// Pre-computed placeholder stylesheet inputs and lifted-geometry overrides for one node.
#[derive(Debug, Clone, Default)]
pub(crate) struct PlaceholderSpec {
    /// Base structural CSS declarations from `write_store_node_css`.
    pub(crate) structural_css: String,
    /// Negated `@media` conditions from `Responsive::show_on` (each hides the placeholder).
    pub(crate) show_on_hide_conditions: Vec<String>,
    /// Compiled `Responsive::style_rules` in Option-5 layer order.
    pub(crate) style_rules: Vec<CompiledStyleRule>,
    /// Non-core `data-*` selector attributes copied onto the placeholder so `[data-*]` rules match.
    pub(crate) data_attrs: Vec<(String, String)>,
    /// Per-side resolved physical `[top, right, bottom, left]` pixel padding for sides authored
    /// with `%` or container-query units (`None` sides remain untouched so `px`/`vw`/`vh`/`calc`
    /// are never clobbered).
    pub(crate) resolved_padding: Option<[Option<f32>; 4]>,
    /// Whether any ancestor traps `position: fixed` (requiring reparenting to `<body>` when
    /// top-layer `popover="manual"` is unavailable).
    pub(crate) needs_reparent_fallback: bool,
    /// Ancestor-inherited CSS declarations (scoped `--nv-*` palette tokens, `direction`,
    /// `--nv-rtl`, `color-scheme`, inherited typography) applied only when reparented.
    pub(crate) inherited_css: String,
}

impl PlaceholderSpec {
    /// Builds the complete Option-5 `@layer` stylesheet for a placeholder (`[{ph_attr}="{key}"]`)
    /// and, when `include_inherited_lift` is `true`, the `@layer nv-base` rule inheriting
    /// ancestor custom properties and theme context onto `[{lift_attr}="{key}"]`.
    pub(crate) fn build_css(
        &self,
        ph_attr: &str,
        lift_attr: &str,
        key: u64,
        rect: LayoutRect,
        include_inherited_lift: bool,
    ) -> String {
        let ph_sel = format!("[{ph_attr}=\"{key}\"]");
        let mut css = String::with_capacity(self.structural_css.len() + self.inherited_css.len() + 512);

        // 1. `@layer nv-base`: measured border-box fallback for `auto`-sized nodes (overridden by
        //    any explicit structural, `@media`, `@container`, or state sizing rule in higher layers).
        css.push_str("@layer nv-base{");
        css.push_str(&ph_sel);
        css.push_str("{width:");
        write_f32(&mut css, if rect.width.is_finite() { rect.width.max(0.0) } else { 0.0 });
        css.push_str("px;height:");
        write_f32(&mut css, if rect.height.is_finite() { rect.height.max(0.0) } else { 0.0 });
        css.push_str("px;box-sizing:border-box;min-width:0;min-height:0}");
        if include_inherited_lift && !self.inherited_css.is_empty() {
            let _ = write!(css, "[{lift_attr}=\"{key}\"]{{{}}}", self.inherited_css);
        }
        css.push('}');

        // 2. `@layer nv-s`: authored structural layout & placement rules.
        if !self.structural_css.is_empty() {
            let _ = write!(css, "@layer nv-s{{{ph_sel}{{{}}}}}", self.structural_css);
        }

        // 3. `@layer nv-m`: `Responsive::show_on` hide rules.
        if !self.show_on_hide_conditions.is_empty() {
            css.push_str("@layer nv-m{");
            for cond in &self.show_on_hide_conditions {
                let _ = write!(css, "@media {cond}{{{ph_sel}{{display:none!important}}}}");
            }
            css.push('}');
        }

        // 4. Option-5 conditional/container/state rules in their exact `@layer` slots.
        for rule in &self.style_rules {
            let rewritten = replace_class_selector(&rule.css_rule, &rule.class_name, &ph_sel);
            let _ = write!(css, "@layer {}{{{rewritten}}}", rule.layer_name());
        }

        // 5. Unlayered visual-only invisibility shield (preserves all layout/sizing/flex/grid/margin
        //    properties so responsive and state rules keep resizing the placeholder cleanly).
        let _ = write!(
            css,
            "{ph_sel}{{visibility:hidden!important;pointer-events:none!important;transform:none!important;\
             transition:none!important;animation:none!important;anchor-name:none!important;\
             view-transition-name:none!important;contain:none!important;background:transparent!important;\
             border-color:transparent!important;box-shadow:none!important;color:transparent!important}}",
        );
        css
    }
}

/// Replaces every CSS class selector token `.{class_name}` in `rule` with `replacement`,
/// verifying token boundaries so a prefix match can never occur.
fn replace_class_selector(rule: &str, class_name: &str, replacement: &str) -> String {
    let mut needle = String::with_capacity(class_name.len() + 1);
    needle.push('.');
    needle.push_str(class_name);
    let mut out = String::with_capacity(rule.len() + 32);
    let bytes = rule.as_bytes();
    let mut pos = 0usize;
    while let Some(rel) = rule[pos..].find(&needle) {
        let start = pos + rel;
        let end = start + needle.len();
        let next_is_ident = bytes
            .get(end)
            .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if next_is_ident {
            out.push_str(&rule[pos..end]);
        } else {
            out.push_str(&rule[pos..start]);
            out.push_str(replacement);
        }
        pos = end;
    }
    out.push_str(&rule[pos..]);
    out
}

/// Finds the nearest `NodeStore` ancestor query container (`ContainerType::Size` when
/// `size_only` is `true` for block-axis `cqh`/`cqb`, else any `ContainerType != Normal` for
/// inline-axis `cqw`/`cqi`).
pub(crate) fn nearest_container_ancestor(
    store: &NodeStore,
    node: NodeId,
    size_only: bool,
) -> Option<NodeId> {
    let mut cur = store.parent(node);
    while let Some(anc) = cur {
        if store.try_row::<Layout>(anc).is_some_and(|l| {
            let ct = l.container_type();
            if size_only { ct == ContainerType::Size } else { ct != ContainerType::Normal }
        }) {
            return Some(anc);
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    None
}

/// Returns `true` when any `NodeStore` ancestor traps `position: fixed` (CSS transform or
/// `perspective`, `filter`, `backdrop-filter` / glass plugin, `container-type != Normal`, or
/// virtualized `.nv-sv` containment).
pub(crate) fn has_fixed_trapping_ancestor(store: &NodeStore, node: NodeId) -> bool {
    let mut cur = store.parent(node);
    while let Some(anc) = cur {
        if crate::establishes_containing_block(store, anc) {
            return true;
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    false
}

/// Resolves ONLY the physical `[top, right, bottom, left]` padding sides authored with `%` or
/// container-query units (`cqw`/`cqh`/`cqi`/`cqb`), leaving `px`/`vw`/`vh`/`calc(...)` sides as
/// `None` so lifted geometry holds never clobber non-relative padding.
pub(crate) fn resolve_lifted_padding(
    store: &NodeStore,
    node: NodeId,
    parent_cb_w: f32,
    inline_container: Option<(f32, f32)>,
    size_container: Option<(f32, f32)>,
    viewport_size: (f32, f32),
) -> Option<[Option<f32>; 4]> {
    let l = store.try_row::<Layout>(node)?;
    let raw = [l.padding_top(), l.padding_right(), l.padding_bottom(), l.padding_left()];
    if !raw.iter().any(|len| len.is_percent() || len.is_container_relative()) {
        return None;
    }
    let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let cb_w = clean(parent_cb_w);
    let cq_w = clean(inline_container.map_or(viewport_size.0, |(w, _)| w));
    let cq_h = clean(size_container.map_or(viewport_size.1, |(_, h)| h));
    let resolve_relative = |len: Length| -> Option<f32> {
        if len.is_percent() {
            let v = len.value();
            Some(if v.is_finite() { (v / 100.0 * cb_w).max(0.0) } else { 0.0 })
        } else if let Some(u) = len.container_unit() {
            let basis = match u {
                ContainerUnit::Cqw | ContainerUnit::Cqi => cq_w,
                ContainerUnit::Cqh | ContainerUnit::Cqb => cq_h,
            };
            let v = len.value();
            Some(if v.is_finite() { (v / 100.0 * basis).max(0.0) } else { 0.0 })
        } else {
            None
        }
    };
    let top = resolve_relative(raw[0]);
    let bottom = resolve_relative(raw[2]);
    let rtl = effective_direction_is_rtl(store, node);
    let (raw_left, raw_right) = if l.padding_inline_logical() && rtl {
        (raw[1], raw[3])
    } else {
        (raw[3], raw[1])
    };
    let ex_l = clean(l.padding_phys_left());
    let ex_r = clean(l.padding_phys_right());
    let left = resolve_relative(raw_left).map(|v| v + ex_l);
    let right = resolve_relative(raw_right).map(|v| v + ex_r);
    let sides = [top, right, bottom, left];
    sides.iter().any(Option::is_some).then_some(sides)
}

fn effective_direction_is_rtl(store: &NodeStore, node: NodeId) -> bool {
    let mut cur = Some(node);
    while let Some(id) = cur {
        if let Some(l) = store.try_row::<Layout>(id) {
            match l.direction() {
                Direction::Rtl => return true,
                Direction::Ltr => return false,
                Direction::Inherit => {}
            }
        }
        cur = store.parent(id).filter(|&p| p != id);
    }
    false
}

/// Collects ancestor-inherited CSS custom properties (scoped `TokenPalette` `--nv-*` variables),
/// writing direction (`direction`, `--nv-rtl`), `color-scheme`, and inherited `Typography` for a
/// lifted element reparented out of its ancestor subtree.
pub(crate) fn collect_inherited_lift_css(store: &NodeStore, node: NodeId) -> String {
    let mut out = String::new();
    // 1. Scoped semantic color token palette (`[data-nv-theme="..."]`) differing from `:root`.
    if let Some(resolved) = store.resolve_node_palette(node) {
        let root_colors = store.tokens().root_palette().map(|p| &p.colors);
        for (idx, &color) in resolved.colors.iter().enumerate() {
            if root_colors.is_some_and(|rc| rc[idx] == color) {
                continue;
            }
            out.push_str("--nv-");
            out.push_str(SemanticColor::NAMES[idx]);
            out.push(':');
            color.write_css(&mut out);
            out.push(';');
        }
    }
    // 2. Walk ancestors (nearest ancestor wins for each inherited property).
    enum InheritedColor {
        Semantic(nativeview_store::SemanticColorSlot),
        Rgba(ColorRgba),
    }
    let (mut dir, mut scheme) = (None, None);
    let (mut color, mut font_size, mut font_weight, mut line_height, mut letter_spacing) =
        (None, None, None, None, None);
    let (mut font_family, mut font_style, mut text_align, mut white_space, mut text_transform) =
        (None, None, None, None, None);
    let has_palette = nativeview_tables::usage::token_palette_used() && store.tokens().has_any_palette();
    let mut cur = store.parent(node);
    while let Some(anc) = cur {
        if dir.is_none()
            && let Some(l) = store.try_row::<Layout>(anc)
            && l.direction() != Direction::Inherit
        {
            dir = Some(l.direction());
        }
        if scheme.is_none()
            && let Some(v) = store.try_row::<Visual>(anc)
            && v.color_scheme() != ColorSchemeHint::Auto
        {
            scheme = Some(v.color_scheme());
        }
        if color.is_none()
            && has_palette
            && let Some(slot) = store
                .semantic_color_bindings(anc)
                .map(|b| b.text_color)
                .filter(|s| s.is_some())
        {
            color = Some(InheritedColor::Semantic(slot));
        }
        if let Some(t) = store.try_row::<Typography>(anc) {
            if color.is_none() && t.is_color_explicit() {
                color = Some(InheritedColor::Rgba(ColorRgba::from(t.color())));
            }
            if font_size.is_none() && t.is_font_size_explicit() {
                font_size = Some(t.font_size());
            }
            if font_weight.is_none() && t.is_font_weight_explicit() {
                font_weight = Some(t.font_weight());
            }
            if line_height.is_none() && t.is_line_height_explicit() {
                line_height = Some(t.line_height());
            }
            if letter_spacing.is_none() && t.is_letter_spacing_explicit() {
                letter_spacing = Some(t.letter_spacing());
            }
            if font_family.is_none() && t.is_font_family_explicit() {
                font_family = Some(store.text_res(t.font_family()));
            }
            if font_style.is_none() && t.is_font_style_explicit() {
                font_style = Some(t.font_style());
            }
            if text_align.is_none() && t.is_text_align_explicit() {
                text_align = Some(t.text_align());
            }
            if white_space.is_none() && t.is_white_space_explicit() {
                white_space = Some(t.white_space());
            }
            if text_transform.is_none() && t.is_text_transform_explicit() {
                text_transform = Some(t.text_transform());
            }
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    if let Some(d) = dir {
        match d {
            Direction::Rtl => out.push_str("direction:rtl;--nv-rtl:1;"),
            Direction::Ltr => out.push_str("direction:ltr;--nv-rtl:0;"),
            Direction::Inherit => {}
        }
    }
    if let Some(s) = scheme {
        match s {
            ColorSchemeHint::Light => out.push_str("color-scheme:light;"),
            ColorSchemeHint::Dark => out.push_str("color-scheme:dark;"),
            ColorSchemeHint::Auto => {}
        }
    }
    if let Some(c) = color {
        out.push_str("color:");
        match c {
            InheritedColor::Semantic(slot) => {
                let _ = write_semantic_color_var(slot, &mut out);
            }
            InheritedColor::Rgba(rgba) => rgba.write_css(&mut out),
        }
        out.push(';');
    }
    if let Some(fs) = font_size {
        out.push_str("font-size:");
        write_px(fs, &mut out);
        out.push(';');
    }
    if let Some(fw) = font_weight {
        out.push_str("font-weight:");
        write_u64(&mut out, u64::from(fw));
        out.push(';');
    }
    if let Some(lh) = line_height {
        out.push_str("line-height:");
        if lh.is_auto() {
            out.push_str("normal");
        } else if lh.is_points() {
            write_px(lh.value(), &mut out);
        } else {
            write_f32(&mut out, lh.value() / 100.0);
        }
        out.push(';');
    }
    if let Some(ls) = letter_spacing {
        out.push_str("letter-spacing:");
        write_px(ls, &mut out);
        out.push(';');
    }
    if let Some(ff) = font_family {
        write_font_family_css(ff, &mut out);
    }
    if let Some(st) = font_style {
        write_font_style_css(st, &mut out);
    }
    if let Some(ta) = text_align {
        out.push_str("text-align:");
        out.push_str(ta.keyword());
        out.push(';');
    }
    if let Some(ws) = white_space {
        out.push_str(match ws {
            WhiteSpace::Normal => "white-space:normal;",
            WhiteSpace::NoWrap => "white-space:nowrap;",
            WhiteSpace::Pre => "white-space:pre;",
            WhiteSpace::PreWrap => "white-space:pre-wrap;",
            WhiteSpace::PreLine => "white-space:pre-line;",
            WhiteSpace::BreakSpaces => "white-space:break-spaces;",
        });
    }
    if let Some(tt) = text_transform {
        write_text_transform_css(tt, &mut out);
    }
    out
}

/// Builds the full [`PlaceholderSpec`] for `node` from `store` and pre-lift container sizes.
pub(crate) fn build_placeholder_spec(
    store: &NodeStore,
    node: NodeId,
    parent_cb_w: f32,
    inline_container: Option<(f32, f32)>,
    size_container: Option<(f32, f32)>,
    viewport_size: (f32, f32),
) -> PlaceholderSpec {
    let mut structural_css = String::new();
    write_store_node_css(store, node, false, &mut structural_css);

    let mut show_on_hide_conditions = Vec::new();
    let mut style_rules = Vec::new();
    if let Some(resp) = store.try_row::<Responsive>(node) {
        if let Some(q) = resp.show_on() {
            write_negated_media_css_conditions(&q, &mut show_on_hide_conditions);
        }
        if let Some(rules) = style_rules_of(store, node) {
            let is_contents = store
                .try_row::<Layout>(node)
                .is_some_and(|l| l.display() == Display::Contents);
            compile_node_style_rules_view_with(
                rules,
                Some(store),
                is_contents,
                true,
                CssClassNaming::Readable,
                &mut style_rules,
            );
        }
    }

    let mut data_attrs = Vec::new();
    if let Some(sel) = node_selectors_of(store, node) {
        for attr in sel.iter_attrs() {
            if attr.key == "testid" || attr.key.starts_with("nv-") {
                continue;
            }
            let name = format!("data-{}", attr.key);
            let value = attr.value.map_or_else(String::new, |(_, v)| v.to_owned());
            data_attrs.push((name, value));
        }
    }

    let resolved_padding = resolve_lifted_padding(
        store,
        node,
        parent_cb_w,
        inline_container,
        size_container,
        viewport_size,
    );
    let needs_reparent_fallback = has_fixed_trapping_ancestor(store, node);
    let inherited_css = if needs_reparent_fallback {
        collect_inherited_lift_css(store, node)
    } else {
        String::new()
    };

    PlaceholderSpec {
        structural_css,
        show_on_hide_conditions,
        style_rules,
        data_attrs,
        resolved_padding,
        needs_reparent_fallback,
        inherited_css,
    }
}

#[cfg(test)]
#[path = "placeholder_tests.rs"]
mod tests;
