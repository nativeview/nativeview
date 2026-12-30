//! Explicit reveal requests and passive layout changes in a long, branching tree.
use super::*;
use std::cell::Cell;

pub(super) fn branching() -> (ReactiveRuntimeApp, DevToolsState, Rc<Cell<bool>>) {
    let mut fixture = InspectedFixture::with_view(|| {
        (0..8).fold(Node::new(), |root, g| {
            let group = Node::new().test_id(format!("group-{g}"));
            root.child((0..10).fold(group, |parent, i| {
                parent.child(Node::new().test_id(format!("leaf-{g}-{i}")))
            }))
        })
    });
    let truncate = Rc::new(Cell::new(false));
    let remove = Rc::clone(&truncate);
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        let mut response = fixture.handle(req);
        if let DevToolsResponse::Tree(tree) = &mut response
            && remove.get()
        {
            tree.nodes.pop();
            tree.total_live_nodes -= 1;
        }
        response
    })));
    let (app, state) = build_devtools_app(
        PANEL,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    (app, state, truncate)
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
    truncate: Rc<Cell<bool>>,
    frame: u64,
}

impl Tree {
    fn new() -> Self {
        let (mut app, state, truncate) = branching();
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
            truncate,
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
    t.truncate.set(true);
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
