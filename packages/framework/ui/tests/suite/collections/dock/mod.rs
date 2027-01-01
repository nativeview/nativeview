//! `DockLayout`: the tree and its binary form, the geometry, dividers, taking panels to another place, and what panels
//! keep meanwhile.

mod arrange;
mod chrome;
mod divider;
mod geometry;
mod held;
mod panels;
mod places;
mod tree;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, LayoutEventInput, NV_POINTER_TYPE_MOUSE, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_interop::traits::Locale;
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_tables::tables::{Display, FocusRequestToken, Interaction, Layout, Scroll, Visibility, Visual};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, ScrollProps, Text};

use crate::common::{TextScope, UiHarness, subtree_text};

pub const LEFT: Orientation = Orientation::Horizontal;
pub const DOWN: Orientation = Orientation::Vertical;
pub const SPINE: f32 = 44.0;
/// Both sides of a split along the width together have 1000 px, beside a divider of 6.
pub const WIDTH: f32 = 1006.0;
pub const HEIGHT: f32 = 606.0;

pub fn panel(id: &str) -> DockPanel<String> {
    DockPanel::new(id.to_owned(), id.to_uppercase())
}

pub fn group(ids: &[&str]) -> DockTreeState<String> {
    DockTreeState::single(ids.iter().map(|id| panel(id)).collect())
}

pub fn split(
    axis: Orientation,
    ratio: f32,
    first: DockTreeState<String>,
    second: DockTreeState<String>,
) -> DockTreeState<String> {
    DockTreeState::split(axis, ratio, first, second)
}

/// `a | b, c`: group 1 with one tab, group 2 with two.
pub fn two() -> DockTreeState<String> {
    split(LEFT, 0.5, group(&["a"]), group(&["b", "c"]))
}

pub fn id(panel: &str) -> String {
    panel.to_owned()
}

#[derive(Clone, Default)]
pub struct Options {
    pub rtl: bool,
    pub header_mode: DockHeaderMode,
    pub labels: DockLabels,
    pub detents: Option<Vec<f32>>,
    pub steps: ResizeSteps,
    pub center_drop: DockCenterDrop,
}

/// A dock of `WIDTH` × `HEIGHT` on the screen.
pub struct Dock {
    pub h: UiHarness,
    pub dock: DockHandle<String>,
    pub actions: Rc<RefCell<Vec<DockAction<String>>>>,
    /// How often each panel was mounted.
    pub mounts: Rc<RefCell<HashMap<String, u32>>>,
    /// Something that each panel remembers.
    pub drafts: Rc<RefCell<HashMap<String, LocalSignal<u32>>>>,
    /// The keys that the dock left to what is around it.
    left: Rc<RefCell<Vec<String>>>,
}

impl Dock {
    pub fn new(tree: DockTreeState<String>) -> Self {
        Self::with(tree, Options::default())
    }

    pub fn with(tree: DockTreeState<String>, options: Options) -> Self {
        let actions = Rc::new(RefCell::new(Vec::new()));
        let mounts = Rc::new(RefCell::new(HashMap::new()));
        let drafts = Rc::new(RefCell::new(HashMap::new()));
        let left = Rc::new(RefCell::new(Vec::new()));
        let around = Rc::clone(&left);
        let slot = Rc::new(Cell::new(None));
        let (acts, counts, kept, out) =
            (Rc::clone(&actions), Rc::clone(&mounts), Rc::clone(&drafts), Rc::clone(&slot));
        let rtl = options.rtl;
        let h = UiHarness::new(move || {
            let dock = use_dock_state(tree);
            out.set(Some(dock));
            let layout = DockLayout::builder()
                .dock(dock)
                .test_id("d")
                .header_mode(options.header_mode)
                .labels(options.labels)
                .snap_detents(options.detents)
                .keyboard_steps(options.steps)
                .center_drop(options.center_drop)
                .render_panel(move |panel: String| {
                    *counts.borrow_mut().entry(panel.clone()).or_insert(0) += 1;
                    let draft = LocalSignal::new(0u32);
                    kept.borrow_mut().insert(panel.clone(), draft);
                    let text = panel.clone();
                    AnyView::new(
                        Node::new()
                            .test_id(format!("body-{panel}"))
                            .with(ScrollProps::new())
                            .child(Text(move || format!("BODY:{text}:{}", draft.get()))),
                    )
                })
                .on_action(move |action| acts.borrow_mut().push(action))
                .build();
            let layout = Node::new()
                .on_key(InteractionEvent::KeyDown, move |cx| around.borrow_mut().push(cx.event().key().to_owned()))
                .child(layout);
            ThemeProvider::builder().children(AnyView::new(layout)).build()
        });
        let mut dock = Self { h, dock: slot.get().expect("dock"), actions, mounts, drafts, left };
        if rtl {
            let traits = dock.h.traits.clone();
            dock.h.surface.in_root_scope(|| traits.set::<Locale>(Locale::new("ar")));
        }
        dock.resize(WIDTH, HEIGHT);
        dock
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        let (node, timestamp) = (self.h.find("d"), TimestampUs(self.h.next_ts()));
        let mut batch = EventBatchBuf::new();
        batch.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT, node, timestamp, x: 0.0, y: 0.0, width, height,
        });
        self.h.dispatch(&batch);
    }

    /// Calls the handle and renders.
    pub fn run<R>(&mut self, f: impl FnOnce(DockHandle<String>) -> R) -> R {
        let dock = self.dock;
        let out = self.h.surface.runtime().run(|| f(dock));
        self.h.render();
        out
    }

    /// Where a node is, or `None` while it is hidden.
    pub fn rect(&self, tid: &str) -> Option<DockRect> {
        let node = self.h.find(tid);
        let visual = self.h.surface.store().try_row::<Visual>(node);
        let is_seen = visual.is_none_or(|visual| visual.visibility() != Visibility::Hidden);
        self.laid_out_rect(tid).filter(|_| is_seen)
    }

    /// Where a node is in the layout, whether or not it is hidden.
    pub fn laid_out_rect(&self, tid: &str) -> Option<DockRect> {
        let layout = self.h.surface.store().try_row::<Layout>(self.h.find(tid)).expect("layout");
        (layout.display() != Display::None).then(|| DockRect {
            x: layout.inset_left().value(),
            y: layout.inset_top().value(),
            width: layout.width().value(),
            height: layout.height().value(),
        })
    }

    #[track_caller]
    pub fn assert_rect(&self, tid: &str, [x, y, width, height]: [f32; 4]) {
        let rect = self.rect(tid).expect(tid);
        let near = |a: f32, b: f32| (a - b).abs() < 0.6;
        assert!(
            near(rect.x, x) && near(rect.y, y) && near(rect.width, width) && near(rect.height, height),
            "{tid} is at {rect:?} and not at {:?}",
            [x, y, width, height],
        );
    }

    pub fn header(&self) -> f32 {
        self.h.surface.runtime().run(|| self.dock.geometry().viewport.header)
    }

    pub fn visible_text(&self) -> String {
        subtree_text(self.h.surface.store(), NodeId::ROOT, TextScope::Visible)
    }

    pub fn ratio(&mut self) -> f32 {
        self.run(|dock| dock.split_ratio(DockSplitId(1))).expect("split 1")
    }

    pub fn pointer(&mut self, tid: &str, kind: InteractionEvent, x: f32, y: f32, flags: EventFlags) {
        self.pointer_of(tid, kind, x, y, flags, NV_POINTER_TYPE_MOUSE);
    }

    pub fn pointer_of(&mut self, tid: &str, kind: InteractionEvent, x: f32, y: f32, flags: EventFlags, pointer_type: u8) {
        self.pointer_number(1, tid, kind, x, y, flags, pointer_type);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pointer_number(
        &mut self,
        pointer_id: u32,
        tid: &str,
        kind: InteractionEvent,
        x: f32,
        y: f32,
        flags: EventFlags,
        pointer_type: u8,
    ) {
        let (node, at) = (self.h.find(tid), TimestampUs(self.h.next_ts()));
        let mut batch = EventBatchBuf::new();
        let is_down = !matches!(kind, InteractionEvent::PointerUp | InteractionEvent::PointerCancel);
        batch.push_pointer(PointerEventInput {
            pointer_id,
            primary: pointer_id == 1,
            buttons: u16::from(is_down),
            pointer_type,
            flags,
            ..PointerEventInput::at(SurfaceId::ROOT, node, at, kind, x, y)
        });
        self.h.dispatch_events(batch.as_validated());
        self.h.render();
    }

    pub fn press(&mut self, tid: &str, count: u32) {
        let (node, at) = (self.h.find(tid), TimestampUs(self.h.next_ts()));
        let mut batch = EventBatchBuf::new();
        batch.push_press_with_detail(SurfaceId::ROOT, node, at, 4.0, 4.0, count);
        self.h.dispatch_events(batch.as_validated());
        self.h.render();
    }

    /// Presses a key, and says whether the dock took it.
    pub fn key(&mut self, tid: &str, key: &str) -> bool {
        self.key_with(tid, key, EventFlags::EMPTY)
    }

    pub fn key_with(&mut self, tid: &str, key: &str, flags: EventFlags) -> bool {
        self.left.borrow_mut().clear();
        self.h.keydown_with(tid, key, flags);
        self.left.borrow().is_empty()
    }

    pub fn wants_focus(&self, tid: &str) -> bool {
        let store = self.h.surface.store();
        store
            .try_row::<Interaction>(self.h.find(tid))
            .is_some_and(|i| i.focus_request() != FocusRequestToken::None)
    }

    pub fn scroll_of(&self, tid: &str) -> Option<f32> {
        self.h.surface.store().try_row::<Scroll>(self.h.find(tid)).and_then(|s| s.requested_scroll_y())
    }

    pub fn take_actions(&self) -> Vec<DockAction<String>> {
        std::mem::take(&mut self.actions.borrow_mut())
    }
}

pub const SHIFT: EventFlags = EventFlags::from_modifiers(false, false, true, false, false);
