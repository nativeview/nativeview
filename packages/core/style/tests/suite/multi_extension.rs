//! Multi-extension `TypedStyle::extension` coexistence, merge/cascade, diff-clear, and
//! `CountingAlloc == 0` tests (Slice P6b).

use std::any::Any;
use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Transaction};
use nativeview_style::{
    StyleExtension, StyleOverrideMask, TypedStyle, STYLE_COLOR_BG, STYLE_COLOR_TEXT,
};
use nativeview_tables::tables::register_core_tables;
use nativeview_test_support::measure_allocs;

#[derive(Debug, Default)]
struct Log {
    applied: Vec<(&'static str, u8)>,
    cleared: Vec<&'static str>,
}

#[derive(Debug, Clone, Default)]
struct ExtAlpha {
    value: u8,
    has_bg: bool,
    log: Arc<Mutex<Log>>,
}

impl PartialEq for ExtAlpha {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value && self.has_bg == other.has_bg
    }
}

impl StyleExtension for ExtAlpha {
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

    #[expect(clippy::disallowed_methods, reason = "test StyleExtension merge")]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, overridden: u8) -> bool {
        if overridden & STYLE_COLOR_BG != 0 {
            self.has_bg = false;
        }
        if let Some(o) = other.and_then(|o| o.as_any().downcast_ref::<Self>()) {
            self.value = o.value;
            self.has_bg = o.has_bg;
            self.log = Arc::clone(&o.log);
        }
        self.value != 0 || self.has_bg
    }

    fn clear_color_channels(&mut self, channels: u8) -> bool {
        if channels & STYLE_COLOR_BG != 0 {
            self.has_bg = false;
        }
        self.value != 0 || self.has_bg
    }

    fn apply_to_tx(
        &self,
        _prev: Option<&dyn StyleExtension>,
        _tx: &mut Transaction<'_>,
        _node: NodeId,
        override_color_channels: u8,
    ) {
        self.log
            .lock()
            .expect("log")
            .applied
            .push(("alpha", self.value | override_color_channels));
    }

    fn clear_from(&self, _tx: &mut Transaction<'_>, _node: NodeId, _override_color_channels: u8) {
        self.log.lock().expect("log").cleared.push("alpha");
    }
}

#[derive(Debug, Clone, Default)]
struct ExtBeta {
    tag: u16,
    has_text: bool,
    log: Arc<Mutex<Log>>,
}

impl PartialEq for ExtBeta {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag && self.has_text == other.has_text
    }
}

impl StyleExtension for ExtBeta {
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

    #[expect(clippy::disallowed_methods, reason = "test StyleExtension merge")]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, overridden: u8) -> bool {
        if overridden & STYLE_COLOR_TEXT != 0 {
            self.has_text = false;
        }
        if let Some(o) = other.and_then(|o| o.as_any().downcast_ref::<Self>()) {
            self.tag = o.tag;
            self.has_text = o.has_text;
            self.log = Arc::clone(&o.log);
        }
        self.tag != 0 || self.has_text
    }

    fn clear_color_channels(&mut self, channels: u8) -> bool {
        if channels & STYLE_COLOR_TEXT != 0 {
            self.has_text = false;
        }
        self.tag != 0 || self.has_text
    }

    fn apply_to_tx(
        &self,
        _prev: Option<&dyn StyleExtension>,
        _tx: &mut Transaction<'_>,
        _node: NodeId,
        _override_color_channels: u8,
    ) {
        self.log
            .lock()
            .expect("log")
            .applied
            .push(("beta", self.tag as u8));
    }

    fn clear_from(&self, _tx: &mut Transaction<'_>, _node: NodeId, _override_color_channels: u8) {
        self.log.lock().expect("log").cleared.push("beta");
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ExtGamma(u32);

impl StyleExtension for ExtGamma {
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

    #[expect(clippy::disallowed_methods, reason = "test StyleExtension merge")]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, _overridden: u8) -> bool {
        if let Some(o) = other.and_then(|o| o.as_any().downcast_ref::<Self>()) {
            self.0 = o.0;
        }
        self.0 != 0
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
fn multi_extension_coexistence_order_independent_eq_merge_and_diff_clear() {
    register_core_tables();
    let log = Arc::new(Mutex::new(Log::default()));

    let mut s1 = TypedStyle::new();
    assert!(!s1.has_extension());
    assert_eq!(s1.extension_count(), 0);
    {
        let a = s1.extension_mut::<ExtAlpha>();
        a.value = 10;
        a.has_bg = true;
        a.log = Arc::clone(&log);
    }
    assert_eq!(s1.extension_count(), 1);
    {
        let b = s1.extension_mut::<ExtBeta>();
        b.tag = 42;
        b.has_text = true;
        b.log = Arc::clone(&log);
    }
    assert_eq!(s1.extension_count(), 2);
    assert_eq!(s1.extension::<ExtAlpha>().map(|a| a.value), Some(10));
    assert_eq!(s1.extension::<ExtBeta>().map(|b| b.tag), Some(42));

    // Order-independent PartialEq: inserting Beta before Alpha equals Alpha before Beta.
    let mut s2 = TypedStyle::new();
    {
        let b = s2.extension_mut::<ExtBeta>();
        b.tag = 42;
        b.has_text = true;
        b.log = Arc::clone(&log);
    }
    {
        let a = s2.extension_mut::<ExtAlpha>();
        a.value = 10;
        a.has_bg = true;
        a.log = Arc::clone(&log);
    }
    assert_eq!(s1, s2);

    // Merging a style with ExtGamma preserves Alpha & Beta and adds Gamma.
    let mut overlay = TypedStyle::new();
    overlay.extension_mut::<ExtGamma>().0 = 99;
    let merged = s1.clone().merged(&overlay);
    assert_eq!(merged.extension_count(), 3);
    assert_eq!(merged.extension::<ExtAlpha>().map(|a| a.value), Some(10));
    assert_eq!(merged.extension::<ExtBeta>().map(|b| b.tag), Some(42));
    assert_eq!(merged.extension::<ExtGamma>().map(|g| g.0), Some(99));

    // Applying `s1` applies BOTH Alpha and Beta; clearing against a style that drops only Beta
    // clears ONLY Beta and keeps Alpha intact.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    {
        let mut tx = store.tx();
        s1.apply_to_tx_with_prev(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let applied_s1 = core::mem::take(&mut log.lock().expect("log").applied);
    assert_eq!(applied_s1.len(), 2);
    assert!(applied_s1.contains(&("alpha", 10)));
    assert!(applied_s1.contains(&("beta", 42)));
    // Order-independent deterministic apply: `s2` (inserted in reverse order) applies in the exact
    // same TypeId-sorted order as `s1`.
    {
        let mut tx = store.tx();
        s2.apply_to_tx_with_prev(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(log.lock().expect("log").applied, applied_s1);

    let mut only_alpha = s1.clone();
    assert!(only_alpha.remove_extension::<ExtBeta>());
    assert_eq!(only_alpha.extension_count(), 1);
    assert!(!only_alpha.remove_extension::<ExtBeta>());
    {
        let mut tx = store.tx();
        s1.clear_diff_from(Some(&only_alpha), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(log.lock().expect("log").cleared, vec!["beta"]);

    // Fixed `.bg(...)` clears only Alpha's bg channel (and prunes Alpha if bg-only) while
    // leaving Beta intact.
    let mut bg_only = TypedStyle::new();
    bg_only.extension_mut::<ExtAlpha>().has_bg = true;
    bg_only.extension_mut::<ExtBeta>().tag = 7;
    let cleared = bg_only.bg(ColorRgba::rgb(1, 2, 3));
    assert!(cleared.extension::<ExtAlpha>().is_none());
    assert_eq!(cleared.extension::<ExtBeta>().map(|b| b.tag), Some(7));
    assert_eq!(cleared.extension_count(), 1);
}

#[test]
#[cfg_attr(feature = "origins", ignore = "recording places allocates")]
fn multi_extension_clone_lookup_and_steady_apply_are_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    // 0-extension style construction + clone + lookup: 0 allocs.
    let (_, stats_empty) = measure_allocs(|| {
        let s = TypedStyle::new();
        let c = s.clone();
        assert!(!c.has_extension());
        assert!(c.extension::<ExtGamma>().is_none());
    });
    assert_eq!(stats_empty.allocs, 0, "empty style allocated {stats_empty:?}");

    // 2-extension style clone + lookup + steady-state Arc::ptr_eq apply/clear: 0 allocs.
    let mut multi = TypedStyle::new().width_px(100.0);
    multi.extension_mut::<ExtGamma>().0 = 5;
    multi.extension_mut::<ExtAlpha>().value = 3;
    let overrides = StyleOverrideMask::new();

    // Warm up once.
    {
        let mut tx = store.tx();
        multi.apply_to_tx_with_prev(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    let (_, stats_multi) = measure_allocs(|| {
        for _ in 0..64 {
            let next = multi.clone();
            assert_eq!(next.extension::<ExtGamma>().map(|g| g.0), Some(5));
            assert_eq!(next.extension::<ExtAlpha>().map(|a| a.value), Some(3));
            let mut tx = store.tx();
            multi.clear_diff_from(Some(&next), &mut tx, node, Some(&overrides));
            next.apply_to_tx_with_prev(Some(&multi), &mut tx, node, Some(&overrides));
            tx.commit_into(&mut changes);
        }
    });
    assert_eq!(
        stats_multi.allocs, 0,
        "steady-state multi-extension clone/lookup/apply allocated {stats_multi:?}"
    );

    // P1-1: removing one extension from a 2-extension style (both shared and unique) collapses
    // straight to `One` with 0 heap allocations.
    let mut shared_copy = multi.clone();
    let (removed_shared, stats_rm_shared) = measure_allocs(|| shared_copy.remove_extension::<ExtAlpha>());
    assert!(removed_shared);
    assert_eq!(shared_copy.extension_count(), 1);
    assert_eq!(
        stats_rm_shared.allocs, 0,
        "removing from shared 2-extension Many allocated {stats_rm_shared:?}"
    );

    let (removed_unique, stats_rm_unique) = measure_allocs(|| multi.remove_extension::<ExtAlpha>());
    assert!(removed_unique);
    assert_eq!(multi.extension_count(), 1);
    assert_eq!(
        stats_rm_unique.allocs, 0,
        "removing from unique 2-extension Many allocated {stats_rm_unique:?}"
    );
}

#[test]
fn multi_extension_merge_does_not_resurrect_pruned_extensions() {
    // P0-1 regression: when `dst.merge_from(Some(src), channels)` returns `false` (pruning
    // `ExtAlpha`), the multi-extension merge path must NOT re-append `other`'s `ExtAlpha`.
    let mut base = TypedStyle::new();
    {
        let a = base.extension_mut::<ExtAlpha>();
        a.value = 0;
        a.has_bg = true;
    }
    base.extension_mut::<ExtBeta>().tag = 7;

    let mut overlay = TypedStyle::new();
    {
        // `ExtAlpha` with value=0 and has_bg=false -> `merge_from` returns `false` (prune!).
        let a = overlay.extension_mut::<ExtAlpha>();
        a.value = 0;
        a.has_bg = false;
    }
    overlay.extension_mut::<ExtGamma>().0 = 55;

    let merged = base.merged(&overlay);
    assert!(
        merged.extension::<ExtAlpha>().is_none(),
        "pruned ExtAlpha must not be resurrected from overlay"
    );
    assert_eq!(merged.extension::<ExtBeta>().map(|b| b.tag), Some(7));
    assert_eq!(merged.extension::<ExtGamma>().map(|g| g.0), Some(55));
    assert_eq!(merged.extension_count(), 2);

    // Also test One(ExtAlpha) merged with Many(ExtAlpha-pruned, ExtGamma): collapses to One(ExtGamma).
    let mut one_base = TypedStyle::new();
    one_base.extension_mut::<ExtAlpha>().has_bg = true;
    let merged_one = one_base.merged(&overlay);
    assert!(merged_one.extension::<ExtAlpha>().is_none());
    assert_eq!(merged_one.extension::<ExtGamma>().map(|g| g.0), Some(55));
    assert_eq!(merged_one.extension_count(), 1);
}
