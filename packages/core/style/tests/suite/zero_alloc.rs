//! `CountingAlloc` zero-allocation proofs for `nativeview-style`:
//! 1. Steady-state masked `apply_to_tx_with_prev` with `StyleOverrideMask` and `Arc`-cloned rules.
//! 2. `TypedStyle::clone()` on styles with `state_rules`, `responsive`, and `container_rules`.

use std::any::Any;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{register_core_tables, BoxShadow, Display, Layout, Visual};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::measure_allocs;

use nativeview_style::{StyleExtension, StyleOverrideMask, TypedStyle};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ZeroAllocExt(u8);

impl StyleExtension for ZeroAllocExt {
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(self.clone())
    }

    #[expect(clippy::disallowed_methods, reason = "test StyleExtension equality")]
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other.as_any().downcast_ref::<Self>() == Some(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn merge_from(&mut self, _other: Option<&dyn StyleExtension>, _overridden_channels: u8) -> bool {
        true
    }

    fn clear_color_channels(&mut self, _channels: u8) -> bool {
        true
    }

    fn apply_to_tx(
        &self,
        _prev: Option<&dyn StyleExtension>,
        _tx: &mut Transaction<'_>,
        _node: NodeId,
        _override_color_channels: u8,
    ) {
    }

    fn clear_from(&self, _tx: &mut Transaction<'_>, _node: NodeId, _override_color_channels: u8) {}
}

#[test]
#[cfg_attr(feature = "origins", ignore = "recording places allocates")]
fn masked_apply_with_prev_and_arc_cloned_rules_is_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(240.0))
            .display(Display::None);
        tx.edit::<Visual>(n).opacity(0.5);
        tx.commit_into(&mut changes);
        n
    };

    let mut overrides = StyleOverrideMask::new();
    overrides.mark_width().mark_display().mark_opacity();

    let mut base = TypedStyle::new()
        .width_px(80.0)
        .height_px(40.0)
        .display(Display::Flex)
        .grid_cols(vec![GridTrack::fr(1.0), GridTrack::fr(1.0)])
        .box_shadows(vec![BoxShadow::new(0.0, 2.0, 4.0, Rgba::BLACK)])
        .bg(ColorRgba::rgb(20, 30, 40))
        .opacity(1.0)
        .on_hover_with(|p| p.bg(ColorRgba::rgb(40, 50, 60)))
        .at_with(MediaQuery::compact(), |p| p.padding(8.0))
        .at_container_with(ContainerQuery::min_width(400), |p| p.gap(12.0));
    base.extension_mut::<ZeroAllocExt>().0 = 7;

    let alt = base
        .clone()
        .bg(ColorRgba::rgb(60, 70, 80))
        .height_px(48.0)
        .border_width(2.0);

    // Warm up tables and ChangeSet buffers once.
    {
        let mut tx = store.tx();
        base.apply_to_tx_with_prev(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }
    {
        let mut tx = store.tx();
        alt.apply_to_tx_with_prev(Some(&base), &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    // Measure 100 steady-state reactive toggles + masked applies + `TypedStyle::clone()`.
    let (_, stats) = measure_allocs(|| {
        for i in 0..100 {
            let (prev, next) = if i % 2 == 0 {
                (&alt, base.clone())
            } else {
                (&base, alt.clone())
            };
            let mut tx = store.tx();
            prev.clear_diff_from(Some(&next), &mut tx, node, Some(&overrides));
            next.apply_to_tx_with_prev(Some(prev), &mut tx, node, Some(&overrides));
            tx.commit_into(&mut changes);
        }
    });

    assert_eq!(
        stats.allocs, 0,
        "steady-state Arc-cloned TypedStyle masked apply must perform 0 heap allocations, got {stats:?}"
    );
    let lay = store.try_row::<Layout>(node).expect("Layout");
    assert_eq!(lay.width(), Length::points(240.0));
    assert_eq!(lay.display(), Display::None);
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert!((vis.opacity() - 0.5).abs() < 1e-6);
    assert_eq!(vis.background(), Rgba::rgb(60, 70, 80));
}

#[test]
fn pending_style_patch_clear_box_shadows_and_from_row_patch_are_zero_alloc() {
    use nativeview_store::RowPatch;
    use nativeview_style::PendingStylePatch;

    // Prime the shared process-wide empty shadow Arc once.
    let _ = PendingStylePatch::new().clear_box_shadows();

    let (_, stats) = measure_allocs(|| {
        for _ in 0..100 {
            let p = PendingStylePatch::from(RowPatch::new()).clear_box_shadows();
            assert!(p.has_pending_resources());
            assert!(p.box_shadows.as_deref().is_some_and(<[BoxShadow]>::is_empty));
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "PendingStylePatch::from(RowPatch::new()).clear_box_shadows() must perform 0 heap allocations, got {stats:?}"
    );
}
