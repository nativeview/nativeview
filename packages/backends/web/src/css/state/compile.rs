//! The rules of a node as CSS rules in the order of the cascade.

use nativeview_store::NodeStore;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicateView, StructuralFlags, StyleRulesView};

use super::{write_container_and_selector_body, CompiledStyleRule};
use crate::css::media::write_with_media_wrappers;
use crate::css::{CssClassNaming, format_content_class_with};
use crate::patch_css::{PatchNodeCtx, write_patch_decls_opts};

/// The layer of the node's own class.
const OWN_LAYER: u8 = 0;

fn class_prefixes_for(pred: &RulePredicateView<'_>) -> (&'static str, &'static str) {
    let has_media = pred.media.is_some();
    let has_cont = pred.has_containers();
    let has_state = pred.state_tier().is_some();
    match (has_media, has_cont, has_state) {
        (true, false, false) => ("nv-m-", "_m"),
        (false, true, false) => ("nv-cq-", "_q"),
        (false, false, true) => ("nv-s-", "_s"),
        _ => ("nv-r-", "_r"),
    }
}

/// Compiles a zero-copy [`StyleRulesView`] into content-addressed [`CompiledStyleRule`]s in
/// deterministic `(layer_rank, cascade_sub_order, decl_order)` order under `naming`.
pub fn compile_node_style_rules_view_with(
    rules: StyleRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    guard_hover_media: bool,
    naming: CssClassNaming,
    out: &mut Vec<CompiledStyleRule>,
) {
    compile_node_style_rules_view_opts(
        rules,
        store,
        node_is_contents,
        guard_hover_media,
        naming,
        PatchNodeCtx::default(),
        out,
    );
}

fn push_compiled_style_rule(
    pred: &RulePredicateView<'_>,
    layer_rank: u8,
    decls: &str,
    guard_hover_media: bool,
    naming: CssClassNaming,
    out: &mut Vec<CompiledStyleRule>,
) {
    let wrap_hover = guard_hover_media && pred.has_hover();
    let mut key_body = String::new();
    let mut ok = true;
    write_with_media_wrappers(pred.media, wrap_hover, &mut key_body, |buf| {
        ok = write_container_and_selector_body(pred, "_", decls, naming, buf);
    });
    if !ok || key_body.is_empty() {
        return;
    }
    let (r_pref, c_pref) = class_prefixes_for(pred);
    // A class is shared by every node with the same rule and stands in the sheet where the first of
    // them put it, so sheet order says nothing about the order of one node's rules. Every selector
    // here weighs one class (states sit in `:where()`): the n-th rule of a node in a layer names its
    // class n times and thereby wins over the ones before it. In the layer of the node's own class,
    // that one is the first.
    let place = out.iter().filter(|earlier| earlier.layer_rank == layer_rank).count()
        + usize::from(layer_rank == OWN_LAYER);
    let place_byte = [u8::try_from(place).unwrap_or(u8::MAX)];
    let class_name = format_content_class_with(
        naming,
        r_pref,
        c_pref,
        &[&[layer_rank], &place_byte, key_body.as_bytes()],
    );
    if out.iter().any(|existing| existing.class_name == class_name) {
        return;
    }
    let mut css_rule = String::with_capacity(key_body.len() + class_name.len() * 2);
    let selector = vec![class_name.as_str(); place + 1].join(".");
    write_with_media_wrappers(pred.media, wrap_hover, &mut css_rule, |buf| {
        let _ = write_container_and_selector_body(pred, &selector, decls, naming, buf);
    });
    let has_hit_outset = decls.contains("--nv-ho");
    out.push(CompiledStyleRule { layer_rank, class_name, css_rule, has_hit_outset });
}

/// Compiles a zero-copy [`StyleRulesView`] into content-addressed [`CompiledStyleRule`]s with
/// full node context (`PatchNodeCtx`) for composed padding and plugin patch decls.
pub(crate) fn compile_node_style_rules_view_opts(
    rules: StyleRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    guard_hover_media: bool,
    naming: CssClassNaming,
    node: PatchNodeCtx<'_>,
    out: &mut Vec<CompiledStyleRule>,
) {
    if rules.is_empty() {
        return;
    }
    let mut ordered: Vec<_> = rules.iter().filter(|rv| !rv.patch.is_empty()).collect();
    ordered.sort_by_key(|rv| (rv.predicate.layer_rank(), rv.predicate.cascade_sub_order()));

    for rv in ordered {
        let pred = &rv.predicate;
        let omit_display = node_is_contents && pred.has_containers();
        let (mut decls, mut restored) = (String::new(), String::new());
        let focused = pred.self_mask.intersects(InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE);
        let is_child_divide = pred.structural.contains(StructuralFlags::CHILDREN_NOT_FIRST);
        let ctx = if is_child_divide {
            PatchNodeCtx { systems: node.systems, naming: node.naming, ..PatchNodeCtx::default() }
        } else {
            PatchNodeCtx { focused, ..node }
        };
        write_patch_decls_opts(rv.patch, store, omit_display, ctx, &mut decls, &mut restored);
        if !restored.is_empty() {
            push_compiled_style_rule(pred, OWN_LAYER, &restored, guard_hover_media, naming, out);
        }
        if decls.is_empty() {
            continue;
        }
        push_compiled_style_rule(pred, pred.layer_rank(), &decls, guard_hover_media, naming, out);
        // Preserve automatic `prefers-reduced-motion:reduce` parity for conditional motion
        // patches unless the rule already specifies `motion-reduce:` or `motion-safe:`.
        if pred.media.and_then(|m| m.reduced_motion_opt()).is_none()
            && let (Some(store), Some(systems)) = (store, node.systems)
        {
            let mut rm_decls = String::new();
            systems.write_patch_reduced_anim_css(store, node.node_id, naming, rv.patch, &mut rm_decls);
            if !rm_decls.is_empty() {
                let mut rm_pred = *pred;
                rm_pred.media = Some(pred.media.unwrap_or(nativeview_tables::MediaQuery::EMPTY).and_reduced_motion(true));
                push_compiled_style_rule(&rm_pred, rm_pred.layer_rank(), &rm_decls, guard_hover_media, naming, out);
            }
        }
    }
}

/// Compiles a zero-copy [`StyleRulesView`] into content-addressed [`CompiledStyleRule`]s using
/// [`CssClassNaming::default`].
pub fn compile_node_style_rules_view(
    rules: StyleRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    guard_hover_media: bool,
    out: &mut Vec<CompiledStyleRule>,
) {
    compile_node_style_rules_view_with(
        rules,
        store,
        node_is_contents,
        guard_hover_media,
        CssClassNaming::default(),
        out,
    );
}
