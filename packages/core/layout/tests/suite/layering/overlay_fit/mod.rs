//! The contents of a hoisted overlay are laid out at the size that the overlay gets, as in CSS: grown to its anchor
//! (`min-width: anchor-size(width)`), matched to it (`width: anchor-size(width)`), or held in the room there is (`max-width`,
//! `max-height`). What each case expects was measured in Chrome 159 with the CSS that the web backend writes.

use nativeview_engine::Viewport;
use nativeview_layout::{CommitOutcome, LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::tables::{
    DebugId, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Scroll,
    ScrollAxes, Visual, core_realization_order,
};

mod frames;
mod limits;
mod pass2;
mod pass3;
mod pass4;
mod pass5;
mod ratio_flex_items;
mod ratio_grid_and_root;
mod room;
mod width;
mod width_share;

/// The room that the menu keeps to the edges of the window, and to its anchor.
const EDGE: f32 = 8.0;
const GAP: f32 = 4.0;
/// Around the rows of the menu.
const PADDING: f32 = 4.0;
const ROW: f32 = 30.0;

fn px(length: f32) -> Length {
    Length::points(length)
}

fn flags() -> OverlayFlags {
    OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE
}

/// `root > [anchor, menu > list > rows > label]`. The labels say how wide the menu is by itself, the rows how high. The list
/// scrolls.
struct Menu {
    store: NodeStore,
    changes: ChangeSet,
    scene: LaidOutScene<TaffyStoreLayout>,
    viewport: Viewport,
    anchor: NodeId,
    menu: NodeId,
    list: NodeId,
    rows: Vec<NodeId>,
    labels: Vec<NodeId>,
}

impl Menu {
    /// Opens a menu of the size `own` below the start of an anchor with the box `[x, y, width, height]`.
    fn open(window: (f32, f32), anchor: [f32; 4], own: (f32, usize)) -> Self {
        Self::open_with(window, anchor, own, |_, _| {})
    }

    /// Like [`Self::open`], with an `edit` before the first commit.
    fn open_with(
        window: (f32, f32),
        anchor_box: [f32; 4],
        (own_width, row_count): (f32, usize),
        edit: impl FnOnce(&mut Transaction<'_>, &Self),
    ) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let viewport = Viewport { width: window.0, height: window.1, scale_factor: 1.0 };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(viewport);
        let mut ui = Self {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            scene,
            viewport,
            anchor: NodeId::NULL,
            menu: NodeId::NULL,
            list: NodeId::NULL,
            rows: Vec::new(),
            labels: Vec::new(),
        };
        let mut tx = store.tx();
        ui.anchor = tx.create();
        ui.menu = tx.create();
        ui.list = tx.create();
        let [x, y, width, height] = anchor_box;
        tx.edit::<Layout>(ui.anchor)
            .position(Position::Absolute)
            .inset_left(px(x))
            .inset_top(px(y))
            .width(px(width))
            .height(px(height));
        tx.edit::<DebugId>(ui.anchor).id("anchor");
        tx.edit::<Layout>(ui.menu)
            .flex_direction(FlexDirection::Column)
            .padding_top(px(PADDING))
            .padding_right(px(PADDING))
            .padding_bottom(px(PADDING))
            .padding_left(px(PADDING));
        tx.edit::<Overlay>(ui.menu)
            .layer(OverlayLayer::Menu)
            .anchor_id("anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(GAP)
            .viewport_padding_px(EDGE)
            .options(flags());
        tx.edit::<Layout>(ui.list).flex_direction(FlexDirection::Column).min_height(px(0.0));
        tx.edit::<Visual>(ui.list).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(ui.list).axes(ScrollAxes::Vertical);
        for _ in 0..row_count {
            let (row, label) = (tx.create(), tx.create());
            tx.edit::<Layout>(row).height(px(ROW)).flex_shrink(0.0).flex_direction(FlexDirection::Row);
            tx.edit::<Layout>(label).width(px(own_width - 2.0 * PADDING)).height(px(20.0));
            tx.set_children(row, &[label]);
            ui.rows.push(row);
            ui.labels.push(label);
        }
        tx.set_children(ui.list, &ui.rows);
        tx.set_children(ui.menu, &[ui.list]);
        tx.set_children(NodeId::ROOT, &[ui.anchor, ui.menu]);
        edit(&mut tx, &ui);
        tx.commit_into(&mut ui.changes);
        ui.store = store;
        ui.scene.commit_frame(&ui.store, &ui.changes);
        ui
    }

    fn commit(&mut self, edit: impl FnOnce(&mut Transaction<'_>)) -> CommitOutcome {
        let mut tx = self.store.tx();
        edit(&mut tx);
        tx.commit_into(&mut self.changes);
        self.scene.commit_frame(&self.store, &self.changes)
    }

    /// A frame of a host in which the app has changed nothing.
    fn idle_frame(&mut self) -> CommitOutcome {
        self.scene.commit_frame(&self.store, &ChangeSet::default())
    }

    fn set_window(&mut self, width: f32, height: f32) {
        self.viewport = Viewport { width, height, ..self.viewport };
        self.scene.set_viewport(self.viewport);
        self.idle_frame();
    }

    fn anchor_at(&mut self, x: f32, y: f32) -> CommitOutcome {
        let anchor = self.anchor;
        self.commit(|tx| {
            tx.edit::<Layout>(anchor).inset_left(px(x)).inset_top(px(y));
        })
    }

    fn anchor_width(&mut self, width: f32) -> CommitOutcome {
        let anchor = self.anchor;
        self.commit(|tx| {
            tx.edit::<Layout>(anchor).width(px(width));
        })
    }

    /// Where the overlay `id` is painted: `[x, y, width, height]`.
    fn painted(&self, id: NodeId) -> [f32; 4] {
        let overlay = self.scene.resolved_overlay(id).expect("an open overlay");
        [overlay.origin_x, overlay.origin_y, overlay.width, overlay.height]
    }

    fn size(&self) -> (f32, f32) {
        let [_, _, width, height] = self.painted(self.menu);
        (width, height)
    }

    /// The box of `id` in the menu.
    fn in_menu(&self, id: NodeId) -> [f32; 4] {
        let menu = self.scene.layout_of(self.menu).expect("the menu");
        let rect = self.scene.layout_of(id).expect("something in the menu");
        [rect.x - menu.x, rect.y - menu.y, rect.width, rect.height]
    }

    /// How far the list can be scrolled.
    fn reach(&self) -> f32 {
        let (_, content) = self.scene.scroll_content_size(&self.store, self.list).expect("a list that scrolls");
        content - self.scene.layout_of(self.list).expect("the list").height
    }

    /// The menu and everything in it is where a scene without any history has it, and each row fills the menu.
    #[track_caller]
    fn check(&self) {
        assert_no_history(&self.store, &self.scene, self.viewport);
        let (width, _) = self.size();
        for &row in &self.rows {
            if self.store.is_connected(row) {
                let [x, _, row_width, _] = self.in_menu(row);
                assert_eq!([x, row_width], [PADDING, width - 2.0 * PADDING], "a row fills the menu of {width}");
            }
        }
    }
}

/// Every box, every overlay and every scroll offset of `scene` is what a new scene makes of the same store, focus and offsets,
/// and an overlay is painted as large as it is laid out.
#[track_caller]
fn assert_no_history(store: &NodeStore, scene: &LaidOutScene<TaffyStoreLayout>, viewport: Viewport) {
    let mut engine = TaffyStoreLayout::new();
    engine.invalidate_all(store);
    let mut fresh = LaidOutScene::new(engine);
    fresh.set_viewport(viewport);
    let nothing = ChangeSet::default();
    fresh.commit_frame(store, &nothing);
    if let Some(focused) = scene.interaction_tracker().focused() {
        let _ = fresh.set_focus_in_store(store, Some(focused), FocusModality::Keyboard);
    }
    for (id, (x, y)) in scene.scroll_offsets().iter() {
        fresh.set_scroll_offset_clamped(store, id, x, y);
    }
    fresh.commit_frame(store, &nothing);
    assert_eq!(scene.open_overlays(), fresh.open_overlays(), "the overlays of a scene without history");
    for id in (0..store.capacity()).filter_map(|index| store.id_at(index)) {
        if !store.is_inline(id) {
            assert_eq!(scene.layout_of(id), fresh.layout_of(id), "the box of {id:?} in a scene without history");
        }
        assert_eq!(scene.scroll_offset(id), fresh.scroll_offset(id), "the offset of {id:?} in a scene without history");
    }
    for overlay in scene.open_overlays() {
        let laid_out = scene.layout_of(overlay.node).expect("an open overlay");
        assert_eq!((overlay.width, overlay.height), (laid_out.width, laid_out.height), "painted as large as laid out");
    }
}
