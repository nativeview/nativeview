use nativeview_glass::{Glass, sanitize_merge_spacing};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};

/// The owning ancestor scopes local groups to one DOM surface. Explicit
/// groups override inherited ids and spacing, with siblings as the fallback
/// when no container is present.
pub(super) fn group(store: &NodeStore, node: NodeId) -> (u32, u32, f32) {
    let Some(row) = store.try_row::<Glass>(node) else {
        return (0, 0, 0.);
    };
    let id = row.merge_group();
    let spacing = sanitize_merge_spacing(row.merge_spacing());
    let mut parent = store.parent(node);
    for depth in 1..=MAX_TREE_DEPTH {
        let Some(p) = parent else { break };
        if let Some(owner) = store.try_row::<Glass>(p)
            && owner.variant().is_container()
        {
            return if id == 0 {
                (
                    depth as u32,
                    owner.merge_group(),
                    sanitize_merge_spacing(owner.merge_spacing()),
                )
            } else {
                (depth as u32, id, spacing)
            };
        }
        parent = store.parent(p);
    }
    if id == 0 {
        (0, 0, 0.)
    } else {
        (1, id, spacing)
    }
}

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(module = "/js/merge.js")]
extern "C" {
    pub(super) fn lens(el: &web_sys::Element, id: &str, markup: &str);
    pub(super) fn decoration() -> web_sys::Element;
    #[wasm_bindgen(js_name = updateContainer)]
    pub(super) fn update_container(root: &web_sys::Element, key: u32, spacing: f32);
    pub(super) fn configure(
        el: &web_sys::Element,
        depth: u32,
        key: u32,
        spacing: f32,
        interactive: bool,
        inherited: bool,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_glass::GlassSpec;
    use nativeview_store::ChangeSet;
    nativeview_test_support::install_counting_allocator!();

    #[test]
    fn nearest_container_explicit_override_and_ungrouped_sibling() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let outer = tx.create();
        let inner = tx.create();
        let wrapper = tx.create();
        let inherited = tx.create();
        let named = tx.create();
        let plain = tx.create();
        tx.set_children(NodeId::ROOT, &[outer, plain]);
        tx.set_children(outer, &[inner]);
        tx.set_children(inner, &[wrapper]);
        tx.set_children(wrapper, &[inherited, named]);
        GlassSpec::container(8.).apply_to(&mut tx, outer);
        GlassSpec::container(32.)
            .merge_group(4)
            .apply_to(&mut tx, inner);
        GlassSpec::regular().apply_to(&mut tx, inherited);
        GlassSpec::regular()
            .merge_group(9)
            .merge_spacing(0.)
            .apply_to(&mut tx, named);
        GlassSpec::regular().apply_to(&mut tx, plain);
        tx.commit_into(&mut ChangeSet::default());
        assert_eq!(group(&store, inherited), (2, 4, 32.));
        assert_eq!(group(&store, named), (2, 9, 0.));
        assert_eq!(group(&store, plain), (0, 0, 0.));
        let mut css = String::with_capacity(1024);
        let ((), allocs) = nativeview_test_support::count_allocs(|| {
            for _ in 0..100 {
                css.clear();
                assert_eq!(group(&store, inherited), (2, 4, 32.));
                crate::GlassWebSystem::format_css_with_filter(&store, inherited, None, &mut css);
            }
        });
        assert_eq!(allocs, 0);
        assert!(css.contains("--nv-glass-wash:"));
        assert!(!css.contains("url(#"));
    }

    #[test]
    fn explicit_group_without_container_and_spacing_sanitization() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let solo_explicit = tx.create();
        let dirty_spacing = tx.create();
        let container_neg = tx.create();
        let child_in_neg = tx.create();
        let container_zero = tx.create();
        let child_in_zero = tx.create();
        tx.set_children(NodeId::ROOT, &[solo_explicit, dirty_spacing, container_neg, container_zero]);
        tx.set_children(container_neg, &[child_in_neg]);
        tx.set_children(container_zero, &[child_in_zero]);
        GlassSpec::regular()
            .merge_group(7)
            .merge_spacing(18.0)
            .apply_to(&mut tx, solo_explicit);
        GlassSpec::regular()
            .merge_group(11)
            .merge_spacing(f32::NAN)
            .apply_to(&mut tx, dirty_spacing);
        GlassSpec::container(-12.0).apply_to(&mut tx, container_neg);
        GlassSpec::regular().apply_to(&mut tx, child_in_neg);
        GlassSpec::container(0.0).apply_to(&mut tx, container_zero);
        GlassSpec::regular().apply_to(&mut tx, child_in_zero);
        tx.commit_into(&mut ChangeSet::default());

        assert_eq!(group(&store, solo_explicit), (1, 7, 18.0));
        assert_eq!(
            group(&store, dirty_spacing),
            (1, 11, nativeview_glass::GLASS_DEFAULT_MERGE_SPACING)
        );
        assert_eq!(
            group(&store, child_in_neg),
            (1, 0, nativeview_glass::GLASS_DEFAULT_MERGE_SPACING)
        );
        assert_eq!(group(&store, child_in_zero), (1, 0, 0.0));
    }
}
