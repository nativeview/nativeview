//! What the browser's cascade says about the nodes of a committed page.

use nativeview_engine::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::{conditional_patches, has_conditional_display_none};
use nativeview_tables::tables::{Layout, Visibility, Visual};

/// Post-commit [`SemanticStyleOracle`]: the static rows plus the browser's own cascade (`@media`,
/// `@container`, state rules emitted as CSS) read from the committed DOM, which the native style
/// cascade does not run on Web. Only valid after the DOM commit (pre-commit DOM is stale).
pub struct CommittedDomOracle<'a> {
    window: Option<web_sys::Window>,
    live_elements: &'a nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    registry: &'a crate::table::WebTableRegistry,
}

/// Returns `true` only when CSS rules not reflected in `StaticSemanticOracle` (`show_on`,
/// `@media` / `@container` / state-rule `display: none` patches, or plugin `class_tokens`)
/// could make `id` `display: none` in the browser cascade.
///
/// Skipping `window.getComputedStyle(el)` for all other nodes avoids forcing a synchronous
/// full-document style recalculation inside `post_commit_focus_recovery` after every DOM commit.
#[inline]
fn node_may_cascade_display_none(
    store: &NodeStore,
    registry: &crate::table::WebTableRegistry,
    id: NodeId,
) -> bool {
    registry.has_class_tokens(store, id) || has_conditional_display_none(store, id)
}

/// Returns `true` only when CSS rules not reflected in `StaticSemanticOracle` (a conditional patch
/// that `sets` the property, or plugin `class_tokens`) could change a computed property of `id`.
#[inline]
fn may_cascade(
    store: &NodeStore,
    registry: &crate::table::WebTableRegistry,
    id: NodeId,
    sets: impl Fn(nativeview_store::RowPatchView<'_>) -> bool,
) -> bool {
    registry.has_class_tokens(store, id) || conditional_patches(store, id).any(sets)
}

impl<'a> CommittedDomOracle<'a> {
    /// Reads the elements of a committed page.
    pub(crate) fn new(
        live_elements: &'a nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
        registry: &'a crate::table::WebTableRegistry,
    ) -> Self {
        Self { window: web_sys::window(), live_elements, registry }
    }

    /// The browser's own value of `property` for the element of `id`.
    fn computed(&self, id: NodeId, property: &str) -> Option<String> {
        let element = self.live_elements.get(&id)?;
        self.window.as_ref()?.get_computed_style(element).ok().flatten()?.get_property_value(property).ok()
    }
}

impl SemanticStyleOracle for CommittedDomOracle<'_> {
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        if StaticSemanticOracle.is_display_none(store, id) {
            return true;
        }
        let Some(el) = self.live_elements.get(&id) else {
            return false;
        };
        if el.has_attribute("hidden") || el.has_attribute("inert") {
            return true;
        }
        if !node_may_cascade_display_none(store, self.registry, id) {
            return false;
        }
        self.computed(id, "display").is_some_and(|d| d == "none")
    }

    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        StaticSemanticOracle.is_display_contents(store, id)
    }

    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        if may_cascade(store, self.registry, id, |pv| pv.get_prop(Visual::VISIBILITY).is_some())
            && let Some(vis) = self.computed(id, "visibility")
        {
            return match vis.as_str() {
                "hidden" | "collapse" => Visibility::Hidden,
                "visible" => Visibility::Visible,
                _ => StaticSemanticOracle.visibility(store, id),
            };
        }
        StaticSemanticOracle.visibility(store, id)
    }

    fn is_display_inline(&self, store: &NodeStore, id: NodeId) -> bool {
        if may_cascade(store, self.registry, id, |pv| pv.get_prop(Layout::DISPLAY).is_some())
            && let Some(display) = self.computed(id, "display")
        {
            return display == "inline";
        }
        StaticSemanticOracle.is_display_inline(store, id)
    }

    fn opacity(&self, store: &NodeStore, id: NodeId) -> f32 {
        if may_cascade(store, self.registry, id, |pv| pv.get_prop(Visual::OPACITY).is_some())
            && let Some(opacity) = self.computed(id, "opacity").and_then(|o| o.parse().ok())
        {
            return opacity;
        }
        StaticSemanticOracle.opacity(store, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::ColorRgba;
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Display, Responsive};
    use nativeview_tables::StylePatchExt;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn committed_dom_oracle_skips_computed_style_unless_node_has_conditional_display_or_visibility() {
        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let mut tx = store.tx();
        let plain = tx.create();
        let hover_bg = tx.create();
        let show_on_node = tx.create();
        let media_none = tx.create();
        let hover_vis = tx.create();

        let bg_patch = RowPatch::new().background(ColorRgba::rgba(1, 2, 3, 255));
        tx.edit::<Responsive>(hover_bg).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::state(InteractionState::HOVER), bg_patch),
        ])));

        tx.edit::<Responsive>(show_on_node).show_on_widths(900);

        let none_patch = RowPatch::new().display(Display::None);
        tx.edit::<Responsive>(media_none).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::max_width(600)), none_patch),
        ])));

        let vis_patch = RowPatch::new().visibility(Visibility::Hidden);
        tx.edit::<Responsive>(hover_vis).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::state(InteractionState::HOVER), vis_patch),
        ])));

        tx.set_children(
            NodeId::ROOT,
            &[plain, hover_bg, show_on_node, media_none, hover_vis],
        );
        tx.commit_into(&mut changes);

        let reg = crate::table::WebTableRegistry::new();
        let node_may_cascade_visibility = |store: &NodeStore, reg: &crate::table::WebTableRegistry, id| {
            may_cascade(store, reg, id, |patch| patch.get_prop(Visual::VISIBILITY).is_some())
        };
        assert!(!node_may_cascade_display_none(&store, &reg, plain));
        assert!(!node_may_cascade_visibility(&store, &reg, plain));
        assert!(!node_may_cascade_display_none(&store, &reg, hover_bg));
        assert!(!node_may_cascade_visibility(&store, &reg, hover_bg));
        assert!(node_may_cascade_display_none(&store, &reg, show_on_node));
        assert!(node_may_cascade_display_none(&store, &reg, media_none));
        assert!(!node_may_cascade_display_none(&store, &reg, hover_vis));
        assert!(node_may_cascade_visibility(&store, &reg, hover_vis));
    }
}
