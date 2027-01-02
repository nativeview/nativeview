//! Per-node style resolution straight from `NodeStore` word tables: structural, `@media`,
//! container, state-tier and plugin classes for one node.

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::{node_selectors_of, style_rules_of};
use nativeview_tables::media::container_display_allowed;
use nativeview_tables::tables::{HitOutset, Interaction, Responsive, Scroll, ScrollAxes};
use nativeview_tables::tables::list_marker::is_list_marker;

use crate::css::layout_ext::{node_needs_composed_hpad, node_uses_stylesheet_compositor};
use crate::css::{CssClassNaming, format_content_class_with, write_store_node_css_scoped_opts};
use crate::css::resolved_style::GeometrySpans;
use super::ResolvedNodeStyle;
use crate::media_css::push_show_on_rules;
use crate::state_css::{
    compile_node_style_rules_view_opts, format_cursor_rule_with, group_class_with,
    named_group_class_with, named_peer_class_with, peer_class_with,
};
use crate::table_system::WebTableRegistry;

/// Computes content-addressed classes for `id` directly from `NodeStore` word tables.
pub fn resolve_store_node_style(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    allow_new: bool,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    resolve_store_node_style_with_naming(
        store,
        id,
        systems,
        allow_new,
        None,
        CssClassNaming::default(),
        has_rule,
    )
}

/// Same as [`resolve_store_node_style`], applying `id_scope` to CSS Anchor Positioning names.
#[inline]
pub fn resolve_store_node_style_scoped(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    allow_new: bool,
    id_scope: Option<&str>,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    resolve_store_node_style_with_naming(
        store,
        id,
        systems,
        allow_new,
        id_scope,
        CssClassNaming::default(),
        has_rule,
    )
}

/// Same as [`resolve_store_node_style_scoped`], with an explicit [`CssClassNaming`] mode.
#[inline]
pub fn resolve_store_node_style_with_naming(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    allow_new: bool,
    id_scope: Option<&str>,
    naming: CssClassNaming,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    let active = systems.active_mask(store, id);
    resolve_store_node_style_scoped_with_active(
        store, id, systems, active, allow_new, id_scope, naming, GeometryPlacement::Class, has_rule,
    )
}

/// Where the box geometry of an absolute, fixed, or sticky node goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GeometryPlacement {
    /// Into the structural class like every other declaration.
    Class,
    /// Into the inline `style`, unless a rule may have to override it.
    Inline,
    /// Like [`Self::Inline`], keeping a structural class the document already has.
    InlineUnlessKnown,
}

/// `true` when nothing outside `id`'s own rows can set its box geometry, so inline declarations
/// (which outrank every stylesheet rule) cannot hide another rule. Overlays are sized by the
/// anchor fallback, `Responsive` nodes by their state and conditional rules, and nodes with
/// class tokens by the app's stylesheets.
fn owns_box_geometry(store: &NodeStore, id: NodeId, systems: &WebTableRegistry, active: u128) -> bool {
    use nativeview_tables::tables::{Layout, Position};
    store
        .try_row::<Layout>(id)
        .is_some_and(|l| matches!(l.position(), Position::Absolute | Position::Fixed | Position::Sticky))
        && !store.has::<Responsive>(id)
        && !store.has::<nativeview_tables::tables::Overlay>(id)
        && active & systems.class_tokens_mask() == 0
}

/// Same as [`resolve_store_node_style_with_naming`], reusing a precomputed `active` plugin bitmask.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_store_node_style_scoped_with_active(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    active: u128,
    allow_new: bool,
    id_scope: Option<&str>,
    naming: CssClassNaming,
    placement: GeometryPlacement,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    let mut out = ResolvedNodeStyle::with_naming(naming);
    out.classes.push_str(crate::css::class_tokens::structural_classes(store, id));
    if id != NodeId::ROOT && nativeview_tables::usage::list_style_used() && is_list_marker(store, id) {
        out.classes.push_str(" nv-mk");
    }
    // Scroll-container marker: snapshot restore, hydration DSD promotion, and `wasm_snapshot`
    // locate scroll offsets via `.nv-s` in DOM order. `nv-sy` / `nv-sx` name the scrolling
    // axes so the base layer can keep scroll content at its natural size on those axes.
    let mut has_sy = false;
    let mut has_sx = false;
    if nativeview_tables::usage::scroll_used()
        && let Some(scroll) = store.try_row::<Scroll>(id)
    {
        let axes = scroll.axes();
        has_sy = matches!(axes, ScrollAxes::Vertical | ScrollAxes::Both);
        has_sx = matches!(axes, ScrollAxes::Horizontal | ScrollAxes::Both);
        out.classes.push_str(match axes {
            ScrollAxes::Vertical => " nv-s nv-sy",
            ScrollAxes::Horizontal => " nv-s nv-sx",
            ScrollAxes::Both => " nv-s nv-sy nv-sx",
            ScrollAxes::None => " nv-s",
        });
        if scroll.virtual_total_height().is_some() || scroll.virtual_total_width().is_some() {
            out.classes.push_str(" nv-sv");
        }
    }
    if let Some(vis) = store.try_row::<nativeview_tables::tables::Visual>(id) {
        use nativeview_tables::tables::Overflow::{Auto, Scroll};
        let vis_sy = matches!(vis.overflow_y(), Auto | Scroll);
        let vis_sx = matches!(vis.overflow_x(), Auto | Scroll);
        if !has_sy && vis_sy {
            out.classes.push_str(" nv-sy");
        }
        if !has_sx && vis_sx {
            out.classes.push_str(" nv-sx");
        }
    }
    let fade_plan = crate::css::paint::fading_edge::node_fading_edge_plan(store, id);
    if fade_plan.fey {
        out.classes.push_str(" nv-fey");
    }
    if fade_plan.fex {
        out.classes.push_str(" nv-fex");
    }
    if fade_plan.always_scrollbars {
        out.classes.push_str(" nv-sba");
    }
    let mut has_hit_outset = store
        .try_row::<nativeview_tables::tables::Interaction>(id)
        .is_some_and(|i| !HitOutset::of(i).is_zero());
    if has_hit_outset {
        out.classes.push_str(crate::css::paint::HIT_OUTSET_CLASS);
    }

    let composed_hpad = node_needs_composed_hpad(store, id);
    let include_compositor = node_uses_stylesheet_compositor(store, id)
        || systems.uses_stylesheet_compositor_with_active(store, id, active);
    out.compositor_in_stylesheet = include_compositor;
    let patch_node = crate::patch_css::PatchNodeCtx::of(store, id, composed_hpad, naming, systems);
    let mut decls = String::new();
    let mut geometry = GeometrySpans::default();
    let struct_mask = active & systems.structural_css_mask();
    let replaced_box = systems.is_replaced_box_with_active(store, id, active);
    write_store_node_css_scoped_opts(
        store,
        id,
        include_compositor,
        id_scope,
        composed_hpad,
        replaced_box,
        |decls| {
            if struct_mask != 0 {
                systems.for_each_in_mask(struct_mask, |sys| {
                    sys.write_structural_css(store, id, id_scope, decls);
                });
            }
        },
        &mut geometry,
        &mut decls,
    );
    let inline_geometry =
        placement != GeometryPlacement::Class && owns_box_geometry(store, id, systems, active);
    if !decls.is_empty() {
        let cls = format_content_class_with(naming, "n", "_n", &[decls.as_bytes()]);
        // Inline geometry changes the class, so whether its rule exists is asked after that.
        if inline_geometry || allow_new || has_rule(&cls) {
            out.classes.push(' ');
            out.classes.push_str(&cls);
            out.structural_rule = Some((cls, decls));
        } else {
            out.inline_fallback = decls;
        }
    }
    if nativeview_tables::usage::box_shape_used() {
        crate::css::box_shape::push_border_shape_supports_rule(store, id, naming, allow_new, &has_rule, &mut out);
    }
    if nativeview_tables::usage::concentric_corners_used() {
        crate::css::paint::push_concentric_supports_rule(store, id, naming, allow_new, &has_rule, &mut out);
    }

    if nativeview_tables::usage::anchor_used() {
        crate::css::stacked::push_list_rule(store, id, naming, allow_new, &has_rule, &mut out);
    }

    if let Some(inter) = store.try_row::<Interaction>(id) {
        if inter.is_group() {
            out.classes.push(' ');
            out.classes.push_str(group_class_with(naming));
        }
        if inter.is_peer() {
            out.classes.push(' ');
            out.classes.push_str(peer_class_with(naming));
        }
        if let Some((cls, decl)) = format_cursor_rule_with(inter.cursor(), naming) {
            out.classes.push(' ');
            out.classes.push_str(cls);
            out.cursor_rule = Some((cls, decl));
        }
    }

    if nativeview_tables::usage::selector_meta_used()
        && let Some(sel) = node_selectors_of(store, id)
    {
        if let Some(name) = sel.group_name() {
            out.classes.push(' ');
            out.classes.push_str(&named_group_class_with(naming, name));
        }
        if let Some(name) = sel.peer_name() {
            out.classes.push(' ');
            out.classes.push_str(&named_peer_class_with(naming, name));
        }
    }

    if (nativeview_tables::usage::show_on_used() || nativeview_tables::usage::style_rules_used())
        && let Some(resp) = store.try_row::<Responsive>(id)
    {
        if nativeview_tables::usage::show_on_used() {
            let m_start = out.media_rules.len();
            push_show_on_rules(resp.show_on(), naming, &mut out.media_rules);
            for compiled in &out.media_rules[m_start..] {
                out.classes.push(' ');
                out.classes.push_str(&compiled.class_name);
            }
        }
        if nativeview_tables::usage::style_rules_used()
            && let Some(rules) = style_rules_of(store, id)
        {
            for rv in rules.iter() {
                systems.resolve_patch_resources(store, id, rv.patch, &mut out);
            }
            let s_start = out.style_rules.len();
            compile_node_style_rules_view_opts(
                rules,
                Some(store),
                !container_display_allowed(store, id),
                true,
                naming,
                patch_node,
                &mut out.style_rules,
            );
            for compiled in &out.style_rules[s_start..] {
                if !has_hit_outset && compiled.has_hit_outset {
                    has_hit_outset = true;
                    out.classes.push_str(crate::css::paint::HIT_OUTSET_CLASS);
                }
                out.classes.push(' ');
                out.classes.push_str(&compiled.class_name);
            }
        }
    }

    out.resolve_plugins(store, id, id_scope, systems, active, (allow_new, &has_rule));
    if inline_geometry {
        if out.class_rules.is_empty() && out.media_rules.is_empty() {
            let keep_known = placement == GeometryPlacement::InlineUnlessKnown;
            out.move_geometry_inline(&geometry, |cls| keep_known && has_rule(cls));
        }
        if !allow_new {
            out.inline_unknown_structural_rule(&has_rule);
        }
    }
    // A rule rejection must never revoke an independently supplied attribute token.
    systems.append_class_tokens(store, id, active, &mut out.classes);
    out
}
