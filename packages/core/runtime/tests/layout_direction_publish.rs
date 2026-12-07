//! The published `layout_direction` scene fact (`NV_LAYOUT_DIR_LTR = 0`, `NV_LAYOUT_DIR_RTL = 1`)
//! exposes each node's resolved inherited `Layout::direction` through the full style cascade so
//! every native host mirrors `nv.svg` (`mirror_directional`) under RTL identically to Web and Skia.

nativeview_test_support::install_counting_allocator!();

use nativeview_abi::{SceneFact, NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_RTL};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{Direction, Layout, Responsive, ResponsiveRules};
use nativeview_test_support::count_allocs;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

fn read_dirs(rt: &SurfaceRuntime) -> Vec<u8> {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    let dirs = guard
        .facts()
        .expect("valid fact table")
        .bytes(SceneFact::LayoutDirection)
        .to_vec();
    assert_eq!(dirs.len(), v.node_capacity as usize);
    dirs
}

struct Session {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Session {
    fn new(width: f32) -> Self {
        Self {
            rt: RuntimeBuilder::new().viewport(viewport(width)).build(),
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit");
        r
    }
}

#[test]
fn layout_direction_fact_inherits_overrides_and_cascades_responsive_rules() {
    let mut s = Session::new(1200.0);
    let (rtl_box, inherited_child, ltr_override, grandchild, responsive_node) = s.commit(|tx| {
        let rtl_box = tx.create();
        tx.edit::<Layout>(rtl_box).direction(Direction::Rtl);

        let inherited_child = tx.create();
        let ltr_override = tx.create();
        tx.edit::<Layout>(ltr_override).direction(Direction::Ltr);

        let grandchild = tx.create();
        tx.set_children(ltr_override, &[grandchild]);
        tx.set_children(rtl_box, &[inherited_child, ltr_override]);

        let responsive_node = tx.create();
        let mut patch = RowPatch::new();
        patch.set(Layout::DIRECTION, Direction::Rtl);
        tx.edit::<Responsive>(responsive_node)
            .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule::new(
                MediaQuery::max_width(800),
                patch,
            )])));

        tx.set_children(NodeId::ROOT, &[rtl_box, responsive_node]);
        (rtl_box, inherited_child, ltr_override, grandchild, responsive_node)
    });

    // `submit_nv02` already published the scene; verify inherited/overridden directions.
    let dirs = read_dirs(&s.rt);
    assert_eq!(dirs[NodeId::ROOT.index()], NV_LAYOUT_DIR_LTR);
    assert_eq!(dirs[rtl_box.index()], NV_LAYOUT_DIR_RTL);
    assert_eq!(dirs[inherited_child.index()], NV_LAYOUT_DIR_RTL, "inherits ancestor RTL");
    assert_eq!(dirs[ltr_override.index()], NV_LAYOUT_DIR_LTR, "explicit LTR overrides ancestor RTL");
    assert_eq!(dirs[grandchild.index()], NV_LAYOUT_DIR_LTR, "inherits explicit LTR override");
    assert_eq!(dirs[responsive_node.index()], NV_LAYOUT_DIR_LTR, "wide viewport does not match max-width: 800");

    // Flip root to RTL and shrink viewport to activate the @media direction rule.
    s.rt.set_viewport(viewport(600.0)).expect("set_viewport");
    s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).direction(Direction::Rtl);
    });
    let dirs = read_dirs(&s.rt);
    assert_eq!(dirs[NodeId::ROOT.index()], NV_LAYOUT_DIR_RTL);
    assert_eq!(dirs[rtl_box.index()], NV_LAYOUT_DIR_RTL);
    assert_eq!(dirs[ltr_override.index()], NV_LAYOUT_DIR_LTR);
    assert_eq!(dirs[responsive_node.index()], NV_LAYOUT_DIR_RTL);

    // Incremental ancestor + descendant direction edits (no structural or epoch change) match exact cascade.
    s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).direction(Direction::Ltr);
        tx.edit::<Layout>(ltr_override).direction(Direction::Inherit);
    });
    let dirs = read_dirs(&s.rt);
    assert_eq!(dirs[NodeId::ROOT.index()], NV_LAYOUT_DIR_LTR);
    assert_eq!(dirs[rtl_box.index()], NV_LAYOUT_DIR_RTL);
    assert_eq!(dirs[ltr_override.index()], NV_LAYOUT_DIR_RTL, "inherited back from rtl_box");
    assert_eq!(dirs[grandchild.index()], NV_LAYOUT_DIR_RTL, "grandchild follows updated ltr_override");

    // Unrelated Layout::width edit skips direction re-derivation with 0 allocs and keeps exact values.
    s.commit(|tx| {
        tx.edit::<Layout>(rtl_box).width(nativeview_store::Length::points(120.0));
    });
    assert_eq!(read_dirs(&s.rt), dirs);

    // Steady-state republish (no store commit, same viewport): 0 heap allocations.
    let _ = s.rt.tick(0.0).expect("tick");
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            assert!(!s.rt.tick(0.0).expect("tick"));
        }
    });
    assert_eq!(allocs, 0, "clean frames must not allocate while republishing layout_direction fact");
}
