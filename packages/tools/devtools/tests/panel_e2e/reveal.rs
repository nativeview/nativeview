//! Explicit reveal requests and passive layout changes in a long, branching tree.
use super::*;
use nativeview_engine::devtools::{SourceChange, SourcePlacement};
use std::cell::Cell;

const ROOT_ROWS: usize = 2;
const LEAVES: usize = 10;
const GROUP_SIZE: usize = LEAVES + 1;
const GROUPS: usize = 8;

fn place(line: u32) -> SourcePlace {
    SourcePlace {
        file: FILE.into(),
        line,
        col: 1,
        ..Default::default()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum Snapshot {
    #[default]
    Full,
    TrimLast,
    RemoveAbove(usize),
    Reorder,
}

pub(super) fn branching() -> (ReactiveRuntimeApp, DevToolsState, Rc<Cell<Snapshot>>) {
    let mut fixture = InspectedFixture::with_view(|| {
        (0..GROUPS).fold(Node::new(), |root, g| {
            let group = Node::new().test_id(format!("group-{g}"));
            root.child((0..LEAVES).fold(group, |parent, i| {
                parent.child(Node::new().test_id(format!("leaf-{g}-{i}")))
            }))
        })
    });
    let snapshot = Rc::new(Cell::new(Snapshot::Full));
    let change = Rc::clone(&snapshot);
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        if let DevToolsRequest::Source(request) = req {
            let mut answer = SourceAnswer::default();
            if let SourceRequest::Edit(edit) = request {
                match edit.change {
                    SourceChange::Insert { .. } => change.set(Snapshot::Full),
                    SourceChange::Move { .. } => {
                        change.set(Snapshot::Reorder);
                        answer.focus_place = Some(edit.place.clone());
                    }
                    _ => {}
                }
            }
            return DevToolsResponse::Source(answer);
        }
        let mut response = fixture.handle(req);
        if let DevToolsResponse::Tree(tree) = &mut response {
            for node in &mut tree.nodes {
                node.place = Some(place(node.node_id.raw()));
            }
            match change.get() {
                Snapshot::Full => {}
                Snapshot::TrimLast => {
                    tree.nodes.pop();
                    tree.nodes[ROOT_ROWS + (GROUPS - 1) * GROUP_SIZE].child_count -= 1;
                }
                Snapshot::RemoveAbove(count) => {
                    // Remove preceding leaves, keeping all eight groups and the target.
                    for index in (0..count).rev() {
                        let group = ROOT_ROWS + (index / LEAVES) * GROUP_SIZE;
                        tree.nodes[group].child_count -= 1;
                        tree.nodes.remove(group + 1 + index % LEAVES);
                    }
                }
                Snapshot::Reorder => tree.nodes[ROOT_ROWS..].rotate_left(GROUP_SIZE),
            }
            tree.total_live_nodes = tree.nodes.len() as u32;
        }
        response
    })));
    let (app, state) = build_devtools_app(
        PANEL,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    (app, state, snapshot)
}

pub(super) fn id(state: &DevToolsState, name: &str) -> u32 {
    state.tree.with(|tree| {
        tree.as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|r| r.test_id.as_deref() == Some(name))
            .unwrap()
            .node_id
            .raw()
    })
}

struct Tree {
    app: ReactiveRuntimeApp,
    state: DevToolsState,
    backend: HeadlessBackend,
    list: NodeId,
    snapshot: Rc<Cell<Snapshot>>,
    frame: u64,
}

impl Tree {
    fn new() -> Self {
        let (mut app, state, snapshot) = branching();
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(PANEL, viewport(420., 760.));
        draw(&mut app, &mut backend, 1);
        draw(&mut app, &mut backend, 3);
        app.surface()
            .run_in_runtime(|| assert_eq!(state.visible_tree_rows().len(), 90));
        let list = app
            .surface()
            .store()
            .get_by_test_id("nv-devtools-tree-list")
            .unwrap();
        Self {
            app,
            state,
            backend,
            list,
            snapshot,
            frame: 5,
        }
    }

    fn update(&mut self, action: impl FnOnce(&DevToolsState)) {
        self.app.surface().run_in_runtime(|| action(&self.state));
        for _ in 0..2 {
            draw(&mut self.app, &mut self.backend, self.frame);
            self.frame += 2;
        }
    }

    fn select_then_scroll_away(&mut self, name: &str) {
        self.update(|s| s.on_external_pick(id(s, name)));
        self.assert_visible(name);
        navigation::scroll(&mut self.app, &mut self.backend, self.list, 0., 300.);
        self.update(|_| {});
        assert_eq!(self.backend.scroll_offset(self.list).1, 300.);
    }

    fn assert_visible(&self, name: &str) {
        let index = self.app.surface().run_in_runtime(|| {
            self.state
                .visible_tree_rows()
                .iter()
                .position(|r| r.test_id.as_deref() == Some(name))
                .unwrap()
        });
        navigation::assert_selected(&self.app, &self.state, &self.backend, self.list, 0., index);
    }

    fn stays_put(&mut self, action: impl FnOnce(&DevToolsState)) {
        let before = self.backend.scroll_offset(self.list);
        self.update(action);
        assert_eq!(self.backend.scroll_offset(self.list), before);
    }
}

#[test]
fn collapsing_an_unrelated_group_keeps_the_manual_scroll() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-3-9");
    t.stays_put(|s| s.toggle_collapse(id(s, "group-6")));
}

#[test]
fn collapsing_the_selected_parent_cannot_reveal_a_stale_row() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-3-9");
    t.stays_put(|s| s.toggle_collapse(id(s, "group-3")));
    t.stays_put(|s| s.toggle_collapse(id(s, "group-3")));
}

#[test]
fn refreshing_without_the_last_row_keeps_the_manual_scroll() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-3-9");
    t.snapshot.set(Snapshot::TrimLast);
    t.stays_put(DevToolsState::refresh);
    t.app
        .surface()
        .run_in_runtime(|| assert_eq!(t.state.visible_tree_rows().len(), 89));
}

#[test]
fn widening_the_dock_keeps_the_manual_scroll() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-3-9");
    t.backend.set_viewport(PANEL, viewport(424., 760.));
    t.stays_put(|_| {});
}

#[test]
fn picking_the_same_row_again_reveals_it_again() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-3-9");
    t.update(|s| s.on_external_pick(id(s, "leaf-3-9")));
    t.assert_visible("leaf-3-9");
}

#[test]
fn down_at_end_reveals_the_last_row_again() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-7-9");
    key(&mut t.app, &mut t.backend, t.list, "ArrowDown", t.frame);
    t.assert_visible("leaf-7-9");
}

#[test]
fn picking_outside_a_filter_restores_and_expands_the_target() {
    let mut t = Tree::new();
    t.update(|s| {
        s.toggle_collapse(id(s, "group-6"));
        s.search_query.set("leaf-1".into());
    });
    t.update(|s| s.on_external_pick(id(s, "leaf-6-3")));
    t.app
        .surface()
        .run_in_runtime(|| assert!(t.state.search_query.get().is_empty()));
    t.assert_visible("leaf-6-3");
}

#[test]
fn jumping_clears_only_a_filter_that_hides_the_target() {
    let mut t = Tree::new();
    t.update(|s| s.search_query.set("leaf-1".into()));
    t.update(|s| s.jump_to_node(id(s, "group-1")));
    t.app
        .surface()
        .run_in_runtime(|| assert_eq!(t.state.search_query.get(), "leaf-1"));
    t.update(|s| s.jump_to_node(id(s, "leaf-6-3")));
    t.app
        .surface()
        .run_in_runtime(|| assert!(t.state.search_query.get().is_empty()));
    t.assert_visible("leaf-6-3");
}

#[test]
fn clearing_filter_reveals_selection_at_its_restored_position() {
    let mut t = Tree::new();
    t.update(|s| s.select_node(id(s, "leaf-5-9")));
    t.update(|s| s.search_query.set("leaf-0".into()));
    t.update(|s| s.search_query.set(String::new()));
    t.assert_visible("leaf-5-9");
}

#[test]
fn clearing_filter_reveals_a_retained_row_after_its_predecessors_remount() {
    let mut t = Tree::new();
    t.update(|s| s.search_query.set("leaf-5-9".into()));
    t.update(|s| s.jump_to_node(id(s, "leaf-5-9")));
    t.assert_visible("leaf-5-9");
    t.update(|s| s.search_query.set(String::new()));
    t.assert_visible("leaf-5-9");
}

#[test]
fn navigation_obeys_filtered_edges_and_empty_results() {
    let mut t = Tree::new();
    t.update(|s| s.search_query.set("leaf-1".into()));
    key(&mut t.app, &mut t.backend, t.list, "End", t.frame);
    t.assert_visible("leaf-1-9");
    t.frame += 2;
    t.update(|s| s.search_query.set("absent".into()));
    for name in ["Home", "End", "PageUp", "PageDown", "ArrowDown", "ArrowUp"] {
        key(&mut t.app, &mut t.backend, t.list, name, t.frame);
        t.frame += 2;
    }
    t.app.surface().run_in_runtime(|| {
        assert_eq!(t.state.selected_id.get(), Some(id(&t.state, "leaf-1-9")));
        assert!(t.state.visible_tree_rows().is_empty());
    });
}

#[test]
fn pick_and_jump_reveal_a_leaf_in_a_collapsed_group() {
    for select in [DevToolsState::on_external_pick, DevToolsState::jump_to_node] {
        let mut t = Tree::new();
        t.update(|s| s.toggle_collapse(id(s, "group-6")));
        t.update(|s| select(s, id(s, "leaf-6-3")));
        t.assert_visible("leaf-6-3");
    }
}

#[test]
fn pick_reveals_a_newly_created_node() {
    let mut t = Tree::new();
    let target = t.app.surface().run_in_runtime(|| id(&t.state, "leaf-7-9"));
    t.snapshot.set(Snapshot::TrimLast);
    t.update(DevToolsState::refresh);
    t.snapshot.set(Snapshot::Full);
    t.update(|s| s.on_external_pick(target));
    t.assert_visible("leaf-7-9");
}

#[test]
fn pick_from_below_after_removing_preceding_rows() {
    for count in (1..=12).rev() {
        let mut t = Tree::new();
        t.update(|s| s.jump_to_node(id(s, "leaf-7-9")));
        t.snapshot.set(Snapshot::RemoveAbove(count));
        t.update(|s| s.on_external_pick(id(s, "leaf-3-9")));
        t.assert_visible("leaf-3-9");
    }
}

#[test]
fn pick_reveals_a_retained_row_after_adding_preceding_rows() {
    let mut t = Tree::new();
    t.snapshot.set(Snapshot::RemoveAbove(12));
    t.update(DevToolsState::refresh);
    t.snapshot.set(Snapshot::Full);
    t.update(|s| s.on_external_pick(id(s, "leaf-3-9")));
    t.assert_visible("leaf-3-9");
}

#[test]
fn pick_reveals_a_reordered_row_without_a_column_resize() {
    let mut t = Tree::new();
    t.snapshot.set(Snapshot::Reorder);
    t.update(|s| s.on_external_pick(id(s, "leaf-0-3")));
    t.assert_visible("leaf-0-3");
}

#[test]
fn hidden_selection_steps_from_the_nearest_collapsed_ancestor() {
    for name in ["ArrowDown", "ArrowUp", "PageDown", "PageUp"] {
        let mut t = Tree::new();
        t.update(|s| s.jump_to_node(id(s, "leaf-3-9")));
        t.update(|s| s.toggle_collapse(id(s, "group-3")));
        let view = rect(&t.backend, t.list);
        let rows = t
            .app
            .surface()
            .run_in_runtime(|| t.state.visible_tree_rows());
        let page = rows
            .iter()
            .take_while(|r| {
                let store = t.app.surface().store();
                let node = store
                    .get_by_test_id(&format!("nv-dt-row-{}", r.node_id.raw()))
                    .unwrap();
                let bounds = rect(&t.backend, node);
                bounds.y + bounds.height <= view.y + view.height - 8.
            })
            .count();
        assert!(page > 1);
        let parent = rows
            .iter()
            .position(|r| r.test_id.as_deref() == Some("group-3"))
            .unwrap();
        let step = if name.starts_with("Page") { page } else { 1 };
        let expected = if name.ends_with("Up") {
            parent - step
        } else {
            parent + step
        };
        key(&mut t.app, &mut t.backend, t.list, name, t.frame);
        t.assert_visible(rows[expected].test_id.as_deref().unwrap());
        assert!(
            t.backend.scroll_offset(t.list).1 > 0.,
            "{name} jumped to the top"
        );
    }
}

#[test]
fn inserting_offscreen_reveals_the_new_child() {
    let mut t = Tree::new();
    t.snapshot.set(Snapshot::TrimLast);
    t.update(DevToolsState::refresh);
    t.update(|s| {
        s.insert_element(
            place(id(s, "group-7")),
            SourcePlacement::InsideLast,
            "Node".into(),
            vec![],
            None,
        );
    });
    t.assert_visible("leaf-7-9");
    t.stays_put(DevToolsState::refresh);
}

#[test]
fn moving_the_selected_group_reveals_its_new_position() {
    let mut t = Tree::new();
    t.update(|s| s.select_node(id(s, "group-0")));
    t.update(|s| {
        s.move_element(
            place(id(s, "group-0")),
            place(id(s, "group-7")),
            SourcePlacement::After,
        );
    });
    t.assert_visible("group-0");
}

#[test]
fn removed_target_cannot_replay_a_pick_when_it_returns() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-3-9");
    t.snapshot.set(Snapshot::TrimLast);
    t.stays_put(|s| s.on_external_pick(id(s, "leaf-7-9")));
    t.snapshot.set(Snapshot::Full);
    t.stays_put(DevToolsState::refresh);
}

#[test]
fn latest_selection_wins_before_layout_arrives() {
    let mut t = Tree::new();
    t.update(|s| s.toggle_collapse(id(s, "group-7")));
    t.update(|s| {
        s.on_external_pick(id(s, "leaf-7-9"));
        s.jump_to_node(id(s, "leaf-2-2"));
    });
    t.assert_visible("leaf-2-2");
    t.stays_put(|s| s.toggle_collapse(id(s, "group-7")));
}

#[test]
fn right_expands_the_nearest_collapsed_ancestor_and_restores_tree_focus_there() {
    let mut t = Tree::new();
    t.update(|s| s.jump_to_node(id(s, "leaf-3-9")));
    t.update(|s| s.toggle_collapse(id(s, "group-3")));
    key(&mut t.app, &mut t.backend, t.list, "ArrowRight", t.frame);
    t.assert_visible("group-3");
    t.app.surface().run_in_runtime(|| {
        assert!(!t.state.collapsed.get().contains(&id(&t.state, "group-3")));
    });
    key(
        &mut t.app,
        &mut t.backend,
        t.list,
        "ArrowRight",
        t.frame + 2,
    );
    t.assert_visible("leaf-3-0");
}

#[test]
fn left_ascends_from_the_collapsed_parent_of_a_hidden_selection() {
    let mut t = Tree::new();
    t.update(|s| s.jump_to_node(id(s, "leaf-3-9")));
    t.update(|s| s.toggle_collapse(id(s, "group-3")));
    key(&mut t.app, &mut t.backend, t.list, "ArrowLeft", t.frame);
    navigation::assert_selected(&t.app, &t.state, &t.backend, t.list, 0., 1);
}

#[test]
fn scrolling_while_a_pick_awaits_layout_cancels_the_reveal() {
    let mut t = Tree::new();
    t.update(|s| s.toggle_collapse(id(s, "group-6")));
    t.app
        .surface()
        .run_in_runtime(|| t.state.on_external_pick(id(&t.state, "leaf-6-3")));
    t.app
        .surface_mut()
        .commit_to(FrameId(t.frame), &mut t.backend)
        .unwrap();
    t.frame += 1;
    navigation::scroll(&mut t.app, &mut t.backend, t.list, 0., 300.);
    t.stays_put(|_| {});
    t.stays_put(|s| s.toggle_collapse(id(s, "group-1")));
}

#[test]
fn horizontal_navigation_walks_a_two_hundred_level_hidden_branch() {
    // Supply a deep protocol snapshot without recursively mounting hundreds
    // of host views on the test thread's stack.
    let mut fixture = InspectedFixture::with_view(|| {
        (0..199).fold(Node::new(), |parent, _| parent.child(Node::new()))
    });
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        let mut response = fixture.handle(req);
        if let DevToolsResponse::Tree(tree) = &mut response {
            let last = tree.nodes.len() - 1;
            let mut parent = NodeId::NULL;
            for (depth, row) in tree.nodes.iter_mut().enumerate() {
                row.depth = depth as u16;
                row.parent_id = parent;
                row.child_count = u32::from(depth < last);
                parent = row.node_id;
            }
        }
        response
    })));
    let (mut app, state) = build_devtools_app(
        PANEL,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(PANEL, viewport(420., 760.));
    draw(&mut app, &mut backend, 1);
    let list = app
        .surface()
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    let ids = app.surface().run_in_runtime(|| {
        state
            .visible_tree_rows()
            .iter()
            .map(|n| n.node_id.raw())
            .collect::<Vec<_>>()
    });
    assert!(ids.len() > 200);
    for (frame, arrow, expected) in [(3, "ArrowRight", 50), (11, "ArrowLeft", 49)] {
        app.surface().run_in_runtime(|| state.select_node(ids[200]));
        draw(&mut app, &mut backend, frame);
        app.surface()
            .run_in_runtime(|| state.toggle_collapse(ids[50]));
        draw(&mut app, &mut backend, frame + 2);
        key(&mut app, &mut backend, list, arrow, frame + 4);
        navigation::assert_selected(&app, &state, &backend, list, 0., expected);
        app.surface().run_in_runtime(|| {
            assert_eq!(
                state.collapsed.get().contains(&ids[50]),
                arrow == "ArrowLeft"
            )
        });
    }
}

fn pick_while_scrolled_to_end(shrink: bool, distance: f32) {
    let mut t = Tree::new();
    navigation::scroll(&mut t.app, &mut t.backend, t.list, 0., f32::MAX);
    t.update(|_| {});
    if shrink {
        t.snapshot.set(Snapshot::RemoveAbove(12));
    }
    t.app
        .surface()
        .run_in_runtime(|| t.state.on_external_pick(id(&t.state, "leaf-3-9")));
    t.app
        .surface_mut()
        .commit_to(FrameId(t.frame), &mut t.backend)
        .unwrap();
    t.frame += 1;
    // A browser says itself where shorter content has moved the list, and only that.
    t.backend.pending_events_mut().clear();
    let height = rect(&t.backend, t.list).height;
    let (_, extent) = t
        .backend
        .scene()
        .scroll_content_size(t.app.surface().store(), t.list)
        .unwrap();
    navigation::scroll(
        &mut t.app,
        &mut t.backend,
        t.list,
        0.,
        extent - height - distance,
    );
    if shrink {
        t.update(|_| {});
        t.assert_visible("leaf-3-9");
    } else {
        t.stays_put(|_| {});
    }
}

#[test]
fn fractional_bottom_clamps_preserve_pending_picks() {
    // The host can report an integer scrollHeight and a fractional scrollTop.
    for shortfall in [0.75, 1.125, 2.5] {
        pick_while_scrolled_to_end(true, shortfall);
    }
}

#[test]
fn even_a_small_user_scroll_from_an_unchanged_end_cancels_the_pick() {
    for delta in [0.25, 1., 2.5, 40.] {
        pick_while_scrolled_to_end(false, delta);
    }
}

#[test]
fn remounting_a_previously_scrolled_tree_does_not_cancel_a_pick() {
    let mut t = Tree::new();
    t.select_then_scroll_away("leaf-3-9");
    t.update(|s| s.active_tab.set(DevToolsTab::Warnings));
    t.update(|s| s.on_external_pick(id(s, "leaf-6-3")));
    t.list = t
        .app
        .surface()
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    t.assert_visible("leaf-6-3");
}
