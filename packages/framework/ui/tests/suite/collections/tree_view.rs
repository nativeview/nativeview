//! Comprehensive WAI-ARIA APG keyboard navigation, 100,000-node O(viewport) rendering,
//! `SetSemantics` (`aria-posinset`/`aria-setsize`) Web SSR parity, and `CountingAlloc == 0`
//! tests for `TreeView` and `TreeViewState`.

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge, SetSemantics};
use nativeview_accessibility_web::install_accessibility_web;
use nativeview_backend_web::WebBackend;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, Signal};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, AriaRelations, AriaRole, AriaTriState, DebugId, Interaction, Scroll,
};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, AnyView, ReactiveSurface, Text, View};

use crate::common::UiHarness;

struct EmptyGeo;
impl A11yGeometryProvider for EmptyGeo {
    fn layout_rect(&self, _id: NodeId) -> Option<nativeview_engine::LayoutRect> {
        None
    }
}

fn count_test_id_prefix(store: &NodeStore, prefix: &str) -> usize {
    store
        .live_nodes()
        .filter(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id().starts_with(prefix))
        })
        .count()
}

fn sample_tree() -> Vec<TreeNode<u32>> {
    vec![
        TreeNode::branch(
            1,
            vec![
                TreeNode::leaf(11),
                TreeNode::branch(12, vec![TreeNode::leaf(121), TreeNode::leaf(122)]),
                TreeNode::leaf(13),
            ],
        ),
        TreeNode::branch(2, vec![TreeNode::leaf(21), TreeNode::leaf(22)]),
        TreeNode::leaf(3),
    ]
}

#[test]
fn tree_view_state_flattening_apg_keyboard_and_zero_alloc_navigation() {
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let roots = sample_tree();
    let mut state = TreeViewState::new(true);
    state.rebuild(&roots);

    // Initially all collapsed -> 3 root rows with pos_in_set 1..=3, set_size 3.
    assert_eq!(state.visible_len(), 3);
    assert_eq!(state.visible_rows()[0].key, 1);
    assert_eq!(state.visible_rows()[0].depth, 0);
    assert_eq!(state.visible_rows()[0].aria_level(), 1);
    assert_eq!(state.visible_rows()[0].pos_in_set, 1);
    assert_eq!(state.visible_rows()[0].set_size, 3);
    assert!(state.visible_rows()[0].has_children);
    assert!(!state.visible_rows()[0].is_expanded);
    assert_eq!(state.focused_index(), Some(0));

    // ArrowRight on closed parent 1 expands it.
    assert_eq!(
        state.handle_key("ArrowRight", false, false, &roots),
        TreeKeyAction::Expanded(1)
    );
    assert_eq!(state.visible_len(), 6);
    assert_eq!(state.visible_rows()[1].key, 11);
    assert_eq!(state.visible_rows()[1].depth, 1);
    assert_eq!(state.visible_rows()[1].aria_level(), 2);
    assert_eq!(state.visible_rows()[1].parent_index, Some(0));
    assert_eq!(state.visible_rows()[1].pos_in_set, 1);
    assert_eq!(state.visible_rows()[1].set_size, 3);

    // ArrowRight on already-open parent moves to first child (11); ArrowLeft moves back to parent (1).
    let (_, nav_allocs) = nativeview_test_support::count_allocs(|| {
        assert_eq!(
            state.handle_key("ArrowRight", false, false, &roots),
            TreeKeyAction::FocusChanged(1)
        );
        assert_eq!(state.focused_key(), Some(&11));
        assert_eq!(
            state.handle_key("ArrowDown", false, false, &roots),
            TreeKeyAction::FocusChanged(2)
        );
        assert_eq!(state.focused_key(), Some(&12));
        assert_eq!(
            state.handle_key("ArrowLeft", false, false, &roots),
            TreeKeyAction::FocusChanged(0)
        );
        assert_eq!(state.focused_key(), Some(&1));
        assert_eq!(
            state.handle_key("End", false, false, &roots),
            TreeKeyAction::FocusChanged(5)
        );
        assert_eq!(state.focused_key(), Some(&3));
        assert_eq!(
            state.handle_key("Home", false, false, &roots),
            TreeKeyAction::FocusChanged(0)
        );
        assert_eq!(state.focused_key(), Some(&1));
    });
    assert_eq!(
        nav_allocs, 0,
        "TreeViewState steady-state keyboard navigation must allocate 0 bytes"
    );

    // `*` expands all collapsed siblings at root level (branch 2).
    assert_eq!(
        state.handle_key("*", false, false, &roots),
        TreeKeyAction::ExpandedSiblings(vec![2])
    );
    assert!(state.is_expanded(&2));
    assert_eq!(state.visible_len(), 8);

    // ArrowLeft on open parent 1 collapses it.
    assert_eq!(
        state.handle_key("ArrowLeft", false, false, &roots),
        TreeKeyAction::Collapsed(1)
    );
    assert!(!state.is_expanded(&1));
    assert_eq!(state.visible_len(), 5);

    // Space selects focused row; Shift+Space selects range in multi-select mode.
    assert_eq!(
        state.handle_key(" ", false, false, &roots),
        TreeKeyAction::SelectionChanged
    );
    assert!(state.is_selected(&1));
    assert_eq!(
        state.handle_key("ArrowDown", false, false, &roots),
        TreeKeyAction::FocusChanged(1)
    );
    assert_eq!(
        state.handle_key("ArrowDown", false, false, &roots),
        TreeKeyAction::FocusChanged(2)
    );
    assert_eq!(
        state.handle_key(" ", true, false, &roots),
        TreeKeyAction::SelectionChanged
    );
    assert_eq!(state.selected_keys().len(), 3);

    // Enter activates focused item (returns `(key, selection_changed)`).
    // Row 21 is already selected from the range above, while replacing selection to [21] changes
    // the 3-item set -> `selection_changed = true`; pressing Enter a second time keeps [21] -> `false`.
    assert_eq!(
        state.handle_key("Enter", false, false, &roots),
        TreeKeyAction::Activated(21, true)
    );
    assert_eq!(
        state.handle_key("Enter", false, false, &roots),
        TreeKeyAction::Activated(21, false)
    );
}

#[test]
fn tree_view_state_skips_disabled_parent_keeps_anchor_across_expand_and_prunes_stale_keys() {
    // 1. Disabled parent skipping in ArrowLeft + Shift+Arrow range selection + anchor_key stability.
    let roots = vec![
        TreeNode::branch(
            1,
            vec![
                TreeNode::branch(
                    10,
                    vec![TreeNode::leaf(101), TreeNode::leaf(102)],
                )
                .with_disabled(true),
                TreeNode::leaf(11),
            ],
        ),
        TreeNode::branch(2, vec![TreeNode::leaf(21), TreeNode::leaf(22)]),
        TreeNode::leaf(3),
    ];
    let mut state = TreeViewState::new(true).with_expanded([1, 10]);
    state.rebuild(&roots);
    // Visible rows: [0: 1, 1: 10 (disabled), 2: 101, 3: 102, 4: 11, 5: 2, 6: 3]
    assert_eq!(state.visible_len(), 7);
    assert!(state.set_focused_index(2)); // focused on leaf 101 whose direct parent (10) is disabled
    // ArrowLeft must skip disabled parent 10 and jump to enabled grandparent 1 (index 0)!
    assert_eq!(
        state.handle_key("ArrowLeft", false, false, &roots),
        TreeKeyAction::FocusChanged(0)
    );
    assert_eq!(state.focused_key(), Some(&1));

    // Shift+ArrowDown in multi_select extends range selection across non-disabled rows (skipping 10).
    assert_eq!(
        state.handle_key("ArrowDown", true, false, &roots),
        TreeKeyAction::SelectionChanged
    );
    assert_eq!(state.focused_key(), Some(&101));
    assert!(state.is_selected(&1));
    assert!(state.is_selected(&101));
    assert!(!state.is_selected(&10), "disabled row must never be selected in range");

    // Expand branch 2 while anchor_key = 1; Shift+ArrowDown still anchors at key 1 (no index drift).
    state.expand(2, &roots);
    assert_eq!(
        state.handle_key("ArrowDown", true, false, &roots),
        TreeKeyAction::SelectionChanged
    );
    assert!(state.is_selected(&1));
    assert!(state.is_selected(&101));
    assert!(state.is_selected(&102));

    // 2. Replacing `roots` prunes stale `selected` and `anchor_key` entries absent from new roots.
    let reduced = vec![TreeNode::leaf(1), TreeNode::leaf(99)];
    state.rebuild(&reduced);
    assert!(state.is_selected(&1));
    assert!(!state.is_selected(&101), "deleted key 101 must be pruned from selected");
    assert!(!state.is_selected(&102), "deleted key 102 must be pruned from selected");
    assert_eq!(state.selected_keys().len(), 1);
}

#[component]
fn LargeTreeApp(render_count: Rc<Cell<u32>>) -> impl View {
    let activated = LocalSignal::new(0u32);
    let select_calls = Signal::new(0u32);
    // 100,000 total nodes: 1,000 top-level folders each with 99 children = 100,000 nodes.
    // Folder 0 starts expanded (1,099 visible rows initially); folders 1..1000 start collapsed.
    let roots: Vec<TreeNode<u32>> = (0..1_000u32)
        .map(|folder| {
            let base = (folder + 1) * 100;
            let children: Vec<TreeNode<u32>> = (1..100u32)
                .map(|child| {
                    let node = TreeNode::leaf(base + child);
                    if base + child == 102 {
                        node.with_disabled(true)
                    } else {
                        node
                    }
                })
                .collect();
            TreeNode::branch(base, children)
        })
        .collect();

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Node {
                Text(test_id: "tree-activated", move || format!("{}", activated.get()))
                Text(test_id: "tree-select-calls", move || format!("{}", select_calls.get()))
                TreeView(
                    test_id: "fs-tree",
                    roots: roots,
                    viewport_height: 160.0f32,
                    row_height: 32u32,
                    overscan: 2usize,
                    initial_expanded: vec![100u32],
                    accessibility_label: "Workspace Files",
                    on_select: move |_keys: Vec<u32>| select_calls.set(select_calls.peek() + 1),
                    on_activate: move |key: u32| activated.set(key),
                    render_row: Callback::new(
                        move |(row, _sel, _foc): (VisibleTreeRow<u32>, ReadSignal<bool>, ReadSignal<bool>)| {
                            render_count.set(render_count.get() + 1);
                            AnyView::new(Text(format!("Node {}", row.key)).test_id(format!("node-label-{}", row.key)))
                        },
                    ),
                )
            }
        }
    }
}

#[test]
fn tree_view_100k_nodes_renders_o_viewport_emits_aria_and_web_ssr_posinset() {
    let render_count = Rc::new(Cell::new(0u32));
    let rc_for_app = render_count.clone();
    let mut h = UiHarness::new(move || LargeTreeApp::builder().render_count(rc_for_app).build());

    let tree_id = h.find("fs-tree");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(tree_id).map(|a| a.role()),
        Some(Some(AriaRole::Tree))
    );

    // Single tab-stop model: container has tabindex=0, NO rows have tabindex=0, and
    // aria-activedescendant resolves in both AccessKit and Web SSR.
    assert_eq!(
        h.surface.store().try_row::<Interaction>(tree_id).and_then(|i| i.tab_index()),
        Some(0)
    );
    let row0 = h.find("fs-tree-row-0");
    assert_eq!(
        h.surface.store().try_row::<Interaction>(row0).and_then(|i| i.tab_index()),
        None,
        "tree rows must not create a second tabindex=0 stop"
    );
    let tree_rels = h
        .surface
        .store()
        .try_row::<Accessibility>(tree_id)
        .and_then(|a| h.surface.store().resource::<AriaRelations>(a.relations()))
        .expect("tree aria relations");
    assert_eq!(tree_rels.active_descendant(), "fs-tree-row-0");

    let mut ak = AccessKitTreeBridge::new();
    ak.activate();
    let ak_update = ak.build_full_tree_update(h.surface.store(), &EmptyGeo, "Tree");
    let ak_tree = ak_update
        .nodes
        .iter()
        .find(|(id, _)| *id == ak.encode_store_node_id(tree_id))
        .map(|(_, n)| n)
        .expect("AccessKit tree node");
    assert_eq!(ak_tree.active_descendant(), Some(ak.encode_store_node_id(row0)));

    // 100,000-node tree renders O(viewport): 160px / 32px = 5 visible + 2 overscan = 7 rows!
    let mounted = count_test_id_prefix(h.surface.store(), "fs-tree-row-");
    assert!(
        mounted > 0 && mounted <= 16,
        "expected O(viewport) mounted rows for 100k tree, got {mounted}"
    );

    // Row 0 is expanded folder 100 (level 1, posinset 1, setsize 1000).
    let a0 = h.surface.store().try_row::<Accessibility>(row0).expect("row0 a11y");
    assert_eq!(a0.role(), Some(AriaRole::TreeItem));
    assert_eq!(a0.level(), Some(1));
    assert_eq!(a0.expanded(), Some(AriaTriState::True));
    let ss0 = h.surface.store().try_row::<SetSemantics>(row0).expect("row0 SetSemantics");
    assert_eq!(ss0.pos_in_set(), 1);
    assert_eq!(ss0.set_size(), 1_000);

    // Row 1 is child 101 (level 2, leaf -> expanded None, posinset 1, setsize 99).
    let row1 = h.find("fs-tree-row-1");
    let a1 = h.surface.store().try_row::<Accessibility>(row1).expect("row1 a11y");
    assert_eq!(a1.role(), Some(AriaRole::TreeItem));
    assert_eq!(a1.level(), Some(2));
    assert_eq!(a1.expanded(), None);
    let ss1 = h.surface.store().try_row::<SetSemantics>(row1).expect("row1 SetSemantics");
    assert_eq!(ss1.pos_in_set(), 1);
    assert_eq!(ss1.set_size(), 99);

    // Verify Web SSR emits role="tree", role="treeitem", id="fs-tree-row-0",
    // aria-activedescendant="fs-tree-row-0", aria-level, aria-expanded, aria-posinset, aria-setsize.
    let mut web = WebBackend::new();
    install_accessibility_web(&mut web);
    let ssr = web
        .renderer()
        .render_ssr(h.surface.store(), NodeId::ROOT);
    assert!(ssr.contains("role=\"tree\""), "missing role=tree in SSR");
    assert!(ssr.contains("role=\"treeitem\""), "missing role=treeitem in SSR");
    assert!(ssr.contains("id=\"fs-tree-row-0\""), "missing id=fs-tree-row-0 in SSR");
    assert!(
        ssr.contains("aria-activedescendant=\"fs-tree-row-0\""),
        "missing aria-activedescendant in SSR"
    );
    assert!(ssr.contains("aria-expanded=\"true\""), "missing aria-expanded in SSR");
    assert!(ssr.contains("aria-level=\"2\""), "missing aria-level=2 in SSR");
    assert!(ssr.contains("aria-posinset=\"1\""), "missing aria-posinset in SSR");
    assert!(ssr.contains("aria-setsize=\"99\""), "missing aria-setsize in SSR");

    // Clicking disabled row 2 (node 102) must NOT trigger on_select or change focus!
    let renders_before_nav = render_count.get();
    h.press("fs-tree-row-2");
    assert_eq!(h.text_of("tree-select-calls"), "0");
    assert_eq!(render_count.get(), renders_before_nav);

    // Keyboard: ArrowRight from open folder 100 moves focus to child 101 WITHOUT re-rendering rows
    // (focus_index is decoupled from structure_rev!).
    h.keydown("fs-tree", "ArrowRight", false);
    assert_eq!(
        render_count.get(),
        renders_before_nav,
        "arrow-key focus movement must not re-evaluate row_meta / re-render mounted rows"
    );
    // Enter activates 101 and fires on_select once; second Enter activates 101 without firing on_select again.
    h.keydown("fs-tree", "Enter", false);
    assert_eq!(h.text_of("tree-activated"), "101");
    assert_eq!(h.text_of("tree-select-calls"), "1");
    h.keydown("fs-tree", "Enter", false);
    assert_eq!(
        h.text_of("tree-select-calls"),
        "1",
        "Enter on already-selected item must not re-fire on_select"
    );

    // Keyboard: ArrowLeft jumps back to parent 100, second ArrowLeft collapses folder 100.
    // Row 1 must reactively switch from child 101 to next sibling folder 200.
    assert!(h.maybe_find("node-label-101").is_some());
    h.keydown("fs-tree", "ArrowLeft", false);
    // Scroll far down before collapsing folder 100 to verify Collapsed scrolls focused row 0 back into view!
    let mut scroll_batch = EventBatchBuf::new();
    scroll_batch.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: tree_id, timestamp: TimestampUs(10), x: 0.0, y: 2000.0, content_width: 0.0, content_height: 0.0 });
    let _ = h.dispatch_events(scroll_batch.as_validated());
    h.render();
    let seq_before_collapse = h
        .surface
        .store()
        .try_row::<Scroll>(tree_id)
        .map_or(0, |s| s.requested_scroll_seq());
    let mut key_batch = EventBatchBuf::new();
    key_batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: tree_id, timestamp: TimestampUs(20), key: "ArrowLeft", code: "", flags: EventFlags::EMPTY, key_code: 0 });
    let _ = h.dispatch_events(key_batch.as_validated());
    h.render();
    assert_ne!(
        h.surface.store().try_row::<Scroll>(tree_id).map_or(0, |s| s.requested_scroll_seq()),
        seq_before_collapse,
        "Collapsing focused row while scrolled away must scroll focused row back into view"
    );
    let a0_collapsed = h.surface.store().try_row::<Accessibility>(h.find("fs-tree-row-0")).unwrap();
    assert_eq!(a0_collapsed.expanded(), Some(AriaTriState::False));
    assert!(h.maybe_find("node-label-101").is_none());
    assert!(h.maybe_find("node-label-200").is_some());
}

/// The place of a tree comes back with its state, and that is a request of the view. The first key after that is another one.
#[test]
fn a_tree_that_is_built_again_follows_the_first_key() {
    let app = || LargeTreeApp::builder().render_count(Rc::new(Cell::new(0))).build();
    let tree = |surface: &ReactiveSurface| surface.store().find_by_test_id("fs-tree").expect("a tree");
    let asked = |surface: &ReactiveSurface| {
        let row = surface.store().try_row::<Scroll>(tree(surface)).expect("it scrolls");
        (row.requested_scroll_y(), row.requested_scroll_seq())
    };
    let mut first = ReactiveSurface::new(SurfaceId::ROOT, app);
    let _ = first.reconcile(FrameId(1));
    let (surface, timestamp) = (SurfaceId::ROOT, TimestampUs(10));
    let mut scroll = EventBatchBuf::new();
    scroll.push_scroll(nativeview_abi::ScrollEventInput {
        surface, node: tree(&first), timestamp, x: 0.0, y: 2_000.0, content_width: 0.0, content_height: 0.0,
    });
    first.dispatch_events(scroll.as_validated());
    let state = first.dump_persisted_state();
    let mut again = ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, &state, app).expect("the state");
    let _ = again.reconcile(FrameId(1));
    assert_eq!(asked(&again), (Some(2_000.0), 1));
    let mut key = EventBatchBuf::new();
    key.push_key_down(nativeview_abi::KeyEventInput {
        surface, node: tree(&again), timestamp, key: "ArrowDown", code: "", flags: EventFlags::EMPTY, key_code: 0,
    });
    again.dispatch_events(key.as_validated());
    let _ = again.reconcile(FrameId(2));
    assert_eq!(asked(&again), (Some(32.0), 2), "the second line is in sight");
}
