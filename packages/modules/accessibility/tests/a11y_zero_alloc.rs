//! Zero-allocation regression guards proving that `AccessKitTreeBridge::sync_changes` performs
//! **0** heap allocations when inactive AND **0** heap allocations on `Visual::opacity`-only
//! 120 Hz `COMPOSITE` animation frames (with positive `CountingAlloc` probe).

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Layout, TextContent, Visual};

use nativeview_test_support::{AllocStats, measure_process_allocs};
nativeview_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

struct DummyGeo;
impl A11yGeometryProvider for DummyGeo {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        Some(LayoutRect {
            x: 0.0,
            y: (id.index() as f32) * 20.0,
            width: 240.0,
            height: 20.0,
        })
    }
}

#[test]
fn counting_alloc_positive_probe() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let ((), AllocStats { allocs, .. }) = measure_process_allocs(|| {
        let v: Vec<u8> = black_box(vec![7u8; 64]);
        black_box(v);
    });
    assert!(allocs >= 1, "CountingAlloc must observe real heap allocations, got {allocs}");
}

#[test]
fn non_accessible_hidden_and_decorative_nodes_skip_label_concat_with_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (wrapper, hidden_box, hidden_txt, none_box, none_txt, decorative_para, span_a, explicit_btn, btn_span_a) = {
        let mut tx = store.tx();
        // 1. Plain non-semantic wrapper container holding text children.
        let wrapper = tx.create();
        let wrapper_txt = tx.create();
        tx.edit::<TextContent>(wrapper_txt).text("Child inside wrapper");
        tx.set_children(wrapper, &[wrapper_txt]);

        // 2. Accessibility::hidden subtree holding text.
        let hidden_box = tx.create();
        let hidden_txt = tx.create();
        tx.edit::<Accessibility>(hidden_box).hidden(true);
        tx.edit::<TextContent>(hidden_txt).text("Secret hidden text");
        tx.set_children(hidden_box, &[hidden_txt]);

        // 3. display: none subtree holding text.
        let none_box = tx.create();
        let none_txt = tx.create();
        tx.edit::<Layout>(none_box).display(Display::None);
        tx.edit::<TextContent>(none_txt).text("Display none text");
        tx.set_children(none_box, &[none_txt]);

        // 4. Decorative AriaRole::Presentation inline paragraph root holding inline spans.
        let decorative_para = tx.create();
        let span_a = tx.create();
        let span_b = tx.create();
        tx.edit::<TextContent>(decorative_para).text("");
        tx.edit::<Accessibility>(decorative_para).role(Some(AriaRole::Presentation));
        tx.edit::<TextContent>(span_a).text("Decorative ");
        tx.edit::<TextContent>(span_b).text("Banner");
        tx.set_children(decorative_para, &[span_a, span_b]);

        // 5. Button with explicit label wrapping inline spans (must not concatenate descendants).
        let explicit_btn = tx.create();
        let btn_span_a = tx.create();
        let btn_span_b = tx.create();
        tx.edit::<TextContent>(explicit_btn).text("");
        tx.edit::<Accessibility>(explicit_btn)
            .role(Some(AriaRole::Button))
            .label("Submit");
        tx.edit::<TextContent>(btn_span_a).text("Visual ");
        tx.edit::<TextContent>(btn_span_b).text("Icon");
        tx.set_children(explicit_btn, &[btn_span_a, btn_span_b]);

        tx.set_children(
            NodeId::ROOT,
            &[wrapper, hidden_box, none_box, decorative_para, explicit_btn],
        );
        tx.commit_into(&mut changes);
        (wrapper, hidden_box, hidden_txt, none_box, none_txt, decorative_para, span_a, explicit_btn, btn_span_a)
    };

    let geo = DummyGeo;
    let mut bridge = AccessKitTreeBridge::new();
    let full = bridge.build_full_tree_update(&store, &geo, "Demo");
    let find_node = |id: NodeId| {
        let ak = bridge.encode_store_node_id(id);
        full.nodes.iter().find(|(nid, _)| *nid == ak).map(|(_, n)| n)
    };

    // Hidden & display:none subtrees are omitted entirely.
    assert!(find_node(hidden_box).is_none(), "aria-hidden subtree must not be emitted");
    assert!(find_node(none_box).is_none(), "display:none subtree must not be emitted");
    // Non-semantic wrapper & decorative presentation nodes must carry NO concatenated label/value.
    let w_node = find_node(wrapper).expect("wrapper node emitted");
    assert_eq!(w_node.label(), None, "non-semantic wrapper must not concatenate child text");
    assert_eq!(w_node.value(), None);
    let d_node = find_node(decorative_para).expect("presentation container emitted");
    assert_eq!(d_node.label(), None, "presentation node must not concatenate inline text");
    assert_eq!(d_node.value(), None);
    // Explicit-label button keeps its explicit label without concatenating inline spans.
    let b_node = find_node(explicit_btn).expect("explicit button emitted");
    assert_eq!(b_node.label(), Some("Submit"));

    // Mutating descendant text inside hidden / display:none / presentation / explicit-label
    // subtrees must neither rebuild nodes nor heap-allocate on steady-state `sync_changes`.
    for i in 0..2 {
        let mut tx = store.tx();
        tx.edit::<TextContent>(hidden_txt).text(if i == 0 { "H0" } else { "H1" });
        tx.edit::<TextContent>(none_txt).text(if i == 0 { "N0" } else { "N1" });
        tx.edit::<TextContent>(span_a).text(if i == 0 { "D0" } else { "D1" });
        tx.edit::<TextContent>(btn_span_a).text(if i == 0 { "B0" } else { "B1" });
        tx.commit_into(&mut changes);
        assert!(bridge.sync_changes(&store, &changes, &geo, "Demo", false).is_none());
    }
    let ((), AllocStats { allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..32 {
            assert!(bridge.sync_changes(&store, &changes, &geo, "Demo", false).is_none());
            assert_eq!(bridge.last_sync_nodes_built(), 0);
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state sync on hidden / display:none / presentation / explicit-label subtrees must allocate 0 times"
    );
}

#[test]
fn inactive_and_composite_only_frames_allocate_zero_times() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let target = {
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(200);
        for i in 0..200usize {
            let n = tx.create();
            tx.edit::<Accessibility>(n)
                .role(Some(AriaRole::Button))
                .label(&format!("Btn {i}"));
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
        children[10]
    };

    let geo = DummyGeo;
    let mut inactive = AccessKitTreeBridge::new();
    let ((), AllocStats { allocs: inactive_allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..32 {
            assert!(inactive.sync_changes(&store, &changes, &geo, "Demo", false).is_none());
        }
    });
    assert_eq!(inactive_allocs, 0, "inactive bridge must perform 0 heap allocations");

    // Warm up active bridge + Visual row + ChangeSet buffers.
    let mut active = AccessKitTreeBridge::new();
    active.activate();
    let _ = active.build_full_tree_update(&store, &geo, "Demo");
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target).opacity(0.9);
        tx.commit_into(&mut changes);
    }
    assert!(active.sync_changes(&store, &changes, &geo, "Demo", false).is_none());

    let ((), AllocStats { allocs: composite_allocs, .. }) = measure_process_allocs(|| {
        for step in 1..=32u32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(target).opacity(0.5 + (step as f32) * 0.01);
            tx.commit_into(&mut changes);
            assert!(active.sync_changes(&store, &changes, &geo, "Demo", false).is_none());
        }
    });
    assert_eq!(
        composite_allocs, 0,
        "32x Visual::opacity-only frames must perform 0 heap allocations on active AccessKitTreeBridge"
    );
}
