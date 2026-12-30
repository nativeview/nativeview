//! Exercise actual snapped layout and visual coordinates, including changes
//! to the scale, the row order and the height of retained rows.
use super::*;
use nativeview_devtools::structure::DropValidity;
use std::cell::Cell;

const SCALES: [f32; 7] = [1., 1.1, 1.25, 1.5, 1.75, 2., 2.25];
const LIST: &str = "nv-devtools-tree-list";

#[derive(Clone, Copy, Default)]
enum Change {
    #[default]
    Original,
    Reorder,
    Remove,
    Badges,
}

struct Tree {
    host: Session,
    state: DevToolsState,
    list: NodeId,
    change: Rc<Cell<Change>>,
    scale: f32,
}

impl Tree {
    fn new(count: usize, scale: f32) -> Self {
        let mut fixture = InspectedFixture::with_view(move || {
            (2..count).fold(Node::new(), |parent, _| parent.child(Node::new()))
        });
        let change = Rc::new(Cell::new(Change::Original));
        let current = change.clone();
        let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
            if let DevToolsRequest::Source(_) = req {
                return DevToolsResponse::Source(SourceAnswer::default());
            }
            let mut response = fixture.handle(req);
            if let DevToolsResponse::Tree(tree) = &mut response {
                for node in &mut tree.nodes {
                    let id = node.node_id.raw();
                    node.place = Some(SourcePlace {
                        file: FILE.into(),
                        line: id,
                        col: 1,
                        ..Default::default()
                    });
                    node.component =
                        matches!(current.get(), Change::Badges).then(|| format!("Card{id}"));
                }
                match current.get() {
                    Change::Reorder => tree.nodes[2..].rotate_left(1),
                    Change::Remove => {
                        tree.nodes[1].child_count -= 1;
                        tree.nodes.remove(2);
                        tree.total_live_nodes -= 1;
                    }
                    _ => {}
                }
            }
            response
        })));
        let (app, state) = build_devtools_app(
            PANEL,
            transport,
            DevToolsDockMode::Right,
            DevToolsCallbacks::default(),
        );
        let mut host = DesktopSession::new(
            RuntimeAppDesktopBridge::new(app),
            PANEL,
            Viewport {
                scale_factor: scale,
                ..viewport(420., if count < 10 { 300. } else { 760. })
            },
            ColorRgba::WHITE,
            false,
        );
        settle(&mut host);
        let list = host.store().get_by_test_id(LIST).unwrap();
        host.focus_node(Some(list)).unwrap();
        let tree = Self {
            host,
            state,
            list,
            change,
            scale,
        };
        assert_eq!(tree.ids().len(), count);
        tree
    }

    fn run<T>(&self, action: impl FnOnce(&DevToolsState) -> T) -> T {
        self.host
            .app()
            .app()
            .surface()
            .run_in_runtime(|| action(&self.state))
    }

    fn ids(&self) -> Vec<u32> {
        self.run(|s| {
            s.visible_tree_rows()
                .iter()
                .map(|n| n.node_id.raw())
                .collect()
        })
    }

    fn row(&self, id: u32) -> LayoutRect {
        bounds(&self.host, &format!("nv-dt-row-{id}"))
    }

    fn key(&mut self, key: &str) {
        self.host
            .handle_keydown(key, false, false, false, false)
            .unwrap();
        settle(&mut self.host);
    }

    fn pick(&mut self, id: u32) {
        self.run(|s| s.on_external_pick(id));
        settle(&mut self.host);
        self.check(id);
    }

    fn check(&self, id: u32) {
        assert_eq!(self.run(|s| s.selected_id.get()), Some(id));
        let view = bounds(&self.host, LIST);
        let row = self.row(id);
        assert!(
            row.y >= view.y && row.y + row.height <= view.y + view.height,
            "{}×: #{id} at {row:?} outside {view:?}, offset {:?}",
            self.scale,
            self.host.backend().scroll_offset(self.list)
        );
    }

    fn check_hits(&self) {
        let ids = self.ids();
        let view = bounds(&self.host, LIST);
        let mut hits = 0;
        self.run(|s| {
            s.begin_tree_drag_candidate(ids[2], 0., 0.);
            for id in ids {
                let row = self.row(id);
                let center = row.y + row.height / 2.;
                if !(view.y..view.y + view.height).contains(&center) {
                    continue;
                }
                s.update_tree_drag_pointer(50., center, None, 1);
                let hit = s.active_tree_drag().and_then(|d| d.drop).map(|d| match d {
                    DropValidity::Valid(target) => target.node_id,
                    DropValidity::Invalid { node_id, .. } => node_id,
                });
                assert_eq!(hit, Some(id), "{}×: row {row:?} at {center}", self.scale);
                hits += 1;
            }
            s.cancel_tree_drag();
        });
        assert!(hits >= 2);
    }
}

fn check_scale(count: usize, scale: f32) {
    let mut tree = Tree::new(count, scale);
    let ids = tree.ids();
    let view = bounds(&tree.host, LIST);
    let page = ids
        .iter()
        .take_while(|&&id| {
            let row = tree.row(id);
            row.y + row.height <= view.y + view.height - 8.
        })
        .count();
    assert!(
        (2..count).contains(&page),
        "{count} rows at {scale}×: {page}"
    );
    tree.key("PageDown");
    tree.check(ids[page]);
    tree.key("End");
    tree.check(ids[count - 1]);
    tree.check_hits();
    tree.key("Home");
    tree.pick(ids[count - 2]);
    tree.key("Home");
    tree.change.set(Change::Reorder);
    tree.pick(ids[2]);
    tree.check_hits();
    tree.change.set(Change::Original);
    tree.pick(ids[count - 1]);
    tree.change.set(Change::Remove);
    tree.pick(ids[count / 2]);
    tree.check_hits();
}

#[test]
fn six_rows_at_fractional_scales() {
    for scale in SCALES {
        check_scale(6, scale);
    }
}

#[test]
fn eight_rows_at_fractional_scales() {
    for scale in SCALES {
        check_scale(8, scale);
    }
}

#[test]
fn long_tree_at_fractional_scales() {
    for scale in SCALES {
        check_scale(221, scale);
    }
}

#[test]
fn drag_finds_visible_rows_at_fractional_scales() {
    for scale in SCALES {
        Tree::new(221, scale).check_hits();
    }
}

#[test]
fn picker_waits_for_retained_rows_to_grow() {
    let mut tree = Tree::new(221, 1.);
    let target = tree.ids()[180];
    let height = tree.row(target).height;
    tree.change.set(Change::Badges);
    tree.pick(target);
    assert!(tree.row(target).height > height);
}

#[test]
fn last_row_clears_the_overlay_scrollbar() {
    for scale in SCALES {
        let mut tree = Tree::new(221, scale);
        tree.key("End");
        let view = bounds(&tree.host, LIST);
        let row = tree.row(tree.ids()[220]);
        let clearance = view.y + view.height - row.y - row.height;
        // An edge may land on either neighboring device pixel.
        assert!(
            ((clearance - 8.) * scale).abs() <= 1.,
            "{scale}× clearance {clearance}"
        );
    }
}

#[test]
fn changing_displays_cannot_resume_a_pick_after_a_manual_scroll() {
    let mut tree = Tree::new(221, 1.5);
    let target = tree.ids()[180];
    tree.run(|s| s.on_external_pick(target));
    settle(&mut tree.host);
    let view = bounds(&tree.host, LIST);
    let delta = 300. - tree.host.backend().scroll_offset(tree.list).1;
    tree.host
        .handle_scroll_logical(view.x + 50., view.y + 10., 0., delta)
        .unwrap();
    settle(&mut tree.host);
    let before = tree.host.backend().scroll_offset(tree.list);
    assert!(before.1 > 0.);
    tree.host.resize(420, 760, 1.).unwrap();
    settle(&mut tree.host);
    assert_eq!(tree.host.backend().scroll_offset(tree.list), before);
}
