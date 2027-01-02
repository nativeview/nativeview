//! What the browser's cascade says about the nodes of a committed page.

use nativeview_engine::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::{conditional_patches, has_conditional_display_none};
use nativeview_tables::tables::{
    Display, Layout, Responsive, Visibility, Visual, is_closed_overlay,
};

/// Post-commit [`SemanticStyleOracle`]: the static rows plus the browser's own cascade (`@media`,
/// `@container`, state rules emitted as CSS) read from the committed DOM, which the native style
/// cascade does not run on Web. Only valid after the DOM commit (pre-commit DOM is stale).
pub struct CommittedDomOracle<'a> {
    window: Option<web_sys::Window>,
    live_elements: &'a nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    registry: &'a crate::table::WebTableRegistry,
}

#[inline]
fn has_show_on(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Responsive>(id)
        .is_some_and(|r| r.show_on_widths() != 0 || r.show_on_env() != 0)
}

/// Returns `true` only when CSS rules not reflected in `StaticSemanticOracle` (`show_on`,
/// `@media` / `@container` / state-rule `display` patches, or plugin `class_tokens`)
/// could flip `id` between `display: none` and a box-generating display in the browser cascade.
///
/// Skipping `window.getComputedStyle(el)` for all other nodes avoids forcing a synchronous
/// full-document style recalculation inside `post_commit_focus_recovery` after every DOM commit.
#[inline]
fn node_may_cascade_display_none(
    store: &NodeStore,
    registry: &crate::table::WebTableRegistry,
    id: NodeId,
    base_none: bool,
) -> bool {
    if registry.has_class_tokens(store, id) {
        return true;
    }
    if base_none {
        conditional_patches(store, id)
            .any(|pv| pv.get_prop(Layout::DISPLAY).is_some_and(|d| d != Display::None))
    } else {
        has_conditional_display_none(store, id)
    }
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

#[inline]
fn may_cascade_display(
    store: &NodeStore,
    registry: &crate::table::WebTableRegistry,
    id: NodeId,
) -> bool {
    has_show_on(store, id)
        || may_cascade(store, registry, id, |pv| pv.get_prop(Layout::DISPLAY).is_some())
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
        if is_closed_overlay(store, id) {
            return true;
        }
        let base_none = store
            .try_row::<Layout>(id)
            .is_some_and(|l| l.display() == Display::None);
        let Some(el) = self.live_elements.get(&id) else {
            return base_none;
        };
        if el.has_attribute("inert")
            || el.get_attribute("hidden").as_deref() == Some("until-found")
        {
            return true;
        }
        let base_hidden = base_none || el.has_attribute("hidden");
        if !node_may_cascade_display_none(store, self.registry, id, base_hidden) {
            return base_hidden;
        }
        self.computed(id, "display").map_or(base_hidden, |d| d == "none")
    }

    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        if id == NodeId::ROOT || is_closed_overlay(store, id) {
            return false;
        }
        if may_cascade_display(store, self.registry, id)
            && let Some(display) = self.computed(id, "display")
        {
            return display == "contents";
        }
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
        if is_closed_overlay(store, id) {
            return false;
        }
        if may_cascade_display(store, self.registry, id)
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
        let static_none = tx.create();
        let media_reveal = tx.create();
        let media_flex_only = tx.create();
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

        tx.edit::<Layout>(static_none).display(Display::None);

        let flex_patch = RowPatch::new().display(Display::Flex);
        tx.edit::<Layout>(media_reveal).display(Display::None);
        tx.edit::<Responsive>(media_reveal).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::min_width(600)), flex_patch),
        ])));

        let block_patch = RowPatch::new().display(Display::Block);
        tx.edit::<Layout>(media_flex_only).display(Display::Flex);
        tx.edit::<Responsive>(media_flex_only).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::min_width(600)), block_patch),
        ])));

        let vis_patch = RowPatch::new().visibility(Visibility::Hidden);
        tx.edit::<Responsive>(hover_vis).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::state(InteractionState::HOVER), vis_patch),
        ])));

        tx.set_children(
            NodeId::ROOT,
            &[
                plain,
                hover_bg,
                show_on_node,
                media_none,
                static_none,
                media_reveal,
                media_flex_only,
                hover_vis,
            ],
        );
        tx.commit_into(&mut changes);

        let reg = crate::table::WebTableRegistry::new();
        let node_may_cascade_visibility = |store: &NodeStore, reg: &crate::table::WebTableRegistry, id| {
            may_cascade(store, reg, id, |patch| patch.get_prop(Visual::VISIBILITY).is_some())
        };
        assert!(!node_may_cascade_display_none(&store, &reg, plain, false));
        assert!(!node_may_cascade_visibility(&store, &reg, plain));
        assert!(!node_may_cascade_display_none(&store, &reg, hover_bg, false));
        assert!(!node_may_cascade_visibility(&store, &reg, hover_bg));
        assert!(node_may_cascade_display_none(&store, &reg, show_on_node, false));
        assert!(node_may_cascade_display_none(&store, &reg, media_none, false));
        assert!(!node_may_cascade_display_none(&store, &reg, static_none, true));
        assert!(node_may_cascade_display_none(&store, &reg, media_reveal, true));
        assert!(!node_may_cascade_display_none(&store, &reg, media_flex_only, false));
        assert!(!node_may_cascade_display_none(&store, &reg, hover_vis, false));
        assert!(node_may_cascade_visibility(&store, &reg, hover_vis));
    }

    #[wasm_bindgen_test]
    fn committed_dom_oracle_respects_rules_that_reveal_base_display_none_while_excluding_closed_overlays() {
        use nativeview_engine::StoreBackend;
        use nativeview_tables::tables::{
            Accessibility, AriaRole, Overlay, OverlayFlags, OverlayLayer, register_core_tables,
        };

        register_core_tables();
        let doc = web_sys::window().expect("window").document().expect("document");
        let container_id = "nv-wasm-committed-styles-reveal";
        if let Some(existing) = doc.get_element_by_id(container_id) {
            existing.remove();
        }
        let container = doc.create_element("div").expect("create div");
        container.set_id(container_id);
        doc.body().expect("body").append_child(&container).expect("append");

        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let mut backend = crate::WebBackend::mount_into(container.clone());

        let (revealed_box, revealed_btn, still_hidden_box, closed_overlay, revealed_contents, overridden_contents) = {
            let mut tx = store.tx();
            let revealed_box = tx.create();
            let revealed_btn = tx.create();
            let still_hidden_box = tx.create();
            let closed_overlay = tx.create();
            let revealed_contents = tx.create();
            let overridden_contents = tx.create();

            let flex_rule = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(1)),
                RowPatch::new().display(Display::Flex),
            )]);
            let huge_flex_rule = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(60_000)),
                RowPatch::new().display(Display::Flex),
            )]);
            let contents_rule = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(1)),
                RowPatch::new().display(Display::Contents),
            )]);

            // Base display: none revealed by active @media rule to display: flex.
            tx.edit::<Layout>(revealed_box).display(Display::None);
            tx.edit::<Responsive>(revealed_box).style_rules(Some(&flex_rule));
            tx.edit::<Accessibility>(revealed_btn).role(Some(AriaRole::Button));
            tx.set_children(revealed_box, &[revealed_btn]);

            // Base display: none with an inactive @media rule stays display: none.
            tx.edit::<Layout>(still_hidden_box).display(Display::None);
            tx.edit::<Responsive>(still_hidden_box).style_rules(Some(&huge_flex_rule));

            // Closed overlay must remain excluded even with an active display: flex rule.
            tx.edit::<Overlay>(closed_overlay)
                .layer(OverlayLayer::Popover)
                .options(OverlayFlags::EMPTY);
            tx.edit::<Responsive>(closed_overlay).style_rules(Some(&flex_rule));

            // Base display: flex turned into display: contents by an active @media rule.
            tx.edit::<Layout>(revealed_contents).display(Display::Flex);
            tx.edit::<Responsive>(revealed_contents).style_rules(Some(&contents_rule));

            // Base display: contents turned into display: flex by an active @media rule.
            tx.edit::<Layout>(overridden_contents).display(Display::Contents);
            tx.edit::<Responsive>(overridden_contents).style_rules(Some(&flex_rule));

            tx.set_children(
                NodeId::ROOT,
                &[
                    revealed_box,
                    still_hidden_box,
                    closed_overlay,
                    revealed_contents,
                    overridden_contents,
                ],
            );
            tx.commit_into(&mut changes);
            (
                revealed_box,
                revealed_btn,
                still_hidden_box,
                closed_overlay,
                revealed_contents,
                overridden_contents,
            )
        };

        backend.commit(&store, &changes).expect("commit");
        let oracle = backend.committed_styles();

        assert!(
            !oracle.is_display_none(&store, revealed_box),
            "active display:flex rule must reveal a base display:none container",
        );
        assert!(
            !oracle.is_subtree_display_none(&store, revealed_btn),
            "unnamed button inside rule-revealed container must not be skipped",
        );
        assert!(
            oracle.is_display_none(&store, still_hidden_box),
            "inactive media rule must leave base display:none hidden",
        );
        assert!(
            oracle.is_display_none(&store, closed_overlay),
            "closed overlay must stay excluded even with an active display rule",
        );
        assert!(
            oracle.is_display_contents(&store, revealed_contents),
            "active display:contents rule must be reflected by is_display_contents",
        );
        assert!(
            !oracle.is_display_contents(&store, overridden_contents),
            "active display:flex rule must override base display:contents",
        );

        drop(backend);
        container.remove();
    }
}
