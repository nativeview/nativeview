//! Comprehensive WAI-ARIA APG keyboard navigation, 100,000-node O(viewport) rendering,
//! `SetSemantics` (`aria-posinset`/`aria-setsize`) Web SSR parity, and `CountingAlloc == 0`
//! tests for `TreeView` and `TreeViewState`.

use std::hint::black_box;

use nativeview_accessibility::SetSemantics;
use nativeview_accessibility_web::install_accessibility_web;
use nativeview_backend_web::WebBackend;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState, DebugId};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, AnyView, Text, View};

use crate::common::UiHarness;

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

    // Enter activates focused item.
    assert_eq!(
        state.handle_key("Enter", false, false, &roots),
        TreeKeyAction::Activated(21)
    );
}

#[component]
fn LargeTreeApp() -> impl View {
    let activated = LocalSignal::new(0u32);
    // 100,000 total nodes: 1,000 top-level folders each with 99 children = 100,000 nodes.
    // Folder 0 starts expanded (1,099 visible rows initially); folders 1..1000 start collapsed.
    let roots: Vec<TreeNode<u32>> = (0..1_000u32)
        .map(|folder| {
            let base = (folder + 1) * 100;
            let children: Vec<TreeNode<u32>> =
                (1..100u32).map(|child| TreeNode::leaf(base + child)).collect();
            TreeNode::branch(base, children)
        })
        .collect();

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Node {
                Text(test_id: "tree-activated", move || format!("{}", activated.get()))
                TreeView(
                    test_id: "fs-tree",
                    roots: roots,
                    viewport_height: 160.0f32,
                    row_height: 32u32,
                    overscan: 2usize,
                    initial_expanded: vec![100u32],
                    accessibility_label: "Workspace Files",
                    on_activate: move |key: u32| activated.set(key),
                    render_row: Callback::new(
                        move |(row, _sel, _foc): (VisibleTreeRow<u32>, ReadSignal<bool>, ReadSignal<bool>)| {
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
    let mut h = UiHarness::new(|| LargeTreeApp::builder().build());

    let tree_id = h.find("fs-tree");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(tree_id).map(|a| a.role()),
        Some(Some(AriaRole::Tree))
    );

    // 100,000-node tree renders O(viewport): 160px / 32px = 5 visible + 2 overscan = 7 rows!
    let mounted = count_test_id_prefix(h.surface.store(), "fs-tree-row-");
    assert!(
        mounted > 0 && mounted <= 16,
        "expected O(viewport) mounted rows for 100k tree, got {mounted}"
    );

    // Row 0 is expanded folder 100 (level 1, posinset 1, setsize 1000).
    let row0 = h.find("fs-tree-row-0");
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

    // Verify Web SSR emits role="tree", role="treeitem", aria-level, aria-expanded, aria-posinset, aria-setsize.
    let mut web = WebBackend::new();
    install_accessibility_web(&mut web);
    let ssr = web
        .renderer()
        .render_ssr(h.surface.store(), nativeview_store::NodeId::ROOT);
    assert!(ssr.contains("role=\"tree\""), "missing role=tree in SSR");
    assert!(ssr.contains("role=\"treeitem\""), "missing role=treeitem in SSR");
    assert!(ssr.contains("aria-expanded=\"true\""), "missing aria-expanded in SSR");
    assert!(ssr.contains("aria-level=\"2\""), "missing aria-level=2 in SSR");
    assert!(ssr.contains("aria-posinset=\"1\""), "missing aria-posinset in SSR");
    assert!(ssr.contains("aria-setsize=\"99\""), "missing aria-setsize in SSR");

    // Keyboard: ArrowRight from open folder 100 moves focus to child 101; Enter activates 101.
    h.keydown("fs-tree", "ArrowRight", false);
    h.keydown("fs-tree", "Enter", false);
    assert_eq!(h.text_of("tree-activated"), "101");

    // Keyboard: ArrowLeft jumps back to parent 100, second ArrowLeft collapses folder 100.
    // Row 1 must reactively switch from child 101 to next sibling folder 200.
    assert!(h.maybe_find("node-label-101").is_some());
    h.keydown("fs-tree", "ArrowLeft", false);
    h.keydown("fs-tree", "ArrowLeft", false);
    let a0_collapsed = h.surface.store().try_row::<Accessibility>(h.find("fs-tree-row-0")).unwrap();
    assert_eq!(a0_collapsed.expanded(), Some(AriaTriState::False));
    assert!(h.maybe_find("node-label-101").is_none());
    assert!(h.maybe_find("node-label-200").is_some());
}
