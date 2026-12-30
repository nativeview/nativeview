//! Hosts with their own scroll views say that a list scrolled when the system resets it while its page is hidden. The app
//! never hears of that, and the list keeps its place.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventSet, FrameId, NodeId, ScrollEvent, ScrollEventInput, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{Display, FlexDirection, Layout, Scroll, ScrollAxes};
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SurfaceRuntime};

/// Which list an event is about, and which event it is.
type Heard = Rc<RefCell<Vec<(NodeId, ScrollEvent)>>>;

struct App {
    store: NodeStore,
    changes: ChangeSet,
    is_rendered: bool,
    page: NodeId,
    /// What the page is next, once.
    display: Rc<RefCell<Option<Display>>>,
    heard: Heard,
}

impl RuntimeApp for App {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if let Some(display) = self.display.borrow_mut().take() {
            self.changes = ChangeSet::default();
            let mut tx = self.store.tx();
            tx.edit::<Layout>(self.page).display(display);
            tx.commit_into(&mut self.changes);
        } else if self.is_rendered {
            return AppFrame::Clean;
        }
        self.is_rendered = true;
        AppFrame::Direct { changes: &self.changes }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.heard.borrow_mut().extend(events.iter().filter_map(|ev| Some((ev.node(), ev.scroll_event()?))));
        true
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

/// A page with a list, beside another list.
struct Harness {
    rt: SurfaceRuntime,
    list: NodeId,
    beside: NodeId,
    display: Rc<RefCell<Option<Display>>>,
    heard: Heard,
}

impl Harness {
    fn new() -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (page, list, beside) = (tx.create(), tx.create(), tx.create());
        for id in [page, list, beside] {
            tx.edit::<Layout>(id)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(200.0))
                .height(Length::points(100.0));
        }
        for id in [list, beside] {
            let all = [ScrollEvent::Scroll, ScrollEvent::Snap, ScrollEvent::Prepare];
            tx.edit::<Scroll>(id).axes(ScrollAxes::Vertical).listeners(all.into_iter().fold(EventSet::default(), EventSet::with));
            let content = tx.create();
            tx.edit::<Layout>(content).flex_shrink(0.0).width(Length::points(200.0)).height(Length::points(900.0));
            tx.set_children(id, &[content]);
        }
        tx.set_children(page, &[list]);
        tx.set_children(NodeId::ROOT, &[page, beside]);
        tx.commit_into(&mut changes);
        let (display, heard) = (Rc::default(), Heard::default());
        let app = App { store, changes, is_rendered: false, page, display: Rc::clone(&display), heard: Rc::clone(&heard) };
        let viewport = Viewport { width: 200.0, height: 300.0, scale_factor: 1.0 };
        let mut rt = RuntimeBuilder::new().viewport(viewport).app(Box::new(app)).build();
        rt.tick(0.0).expect("the first frame");
        heard.borrow_mut().clear();
        Self { rt, list, beside, display, heard }
    }

    fn show(&mut self, is_shown: bool) {
        *self.display.borrow_mut() = Some(if is_shown { Display::Flex } else { Display::None });
        // An event is what makes this app render again.
        self.dispatch(|batch| batch.push_blur(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(0)));
        self.rt.tick(16.0).expect("a frame");
        self.heard.borrow_mut().clear();
    }

    fn dispatch(&mut self, fill: impl FnOnce(&mut EventBatchBuf)) {
        let mut batch = EventBatchBuf::new();
        fill(&mut batch);
        self.rt.dispatch_events_with_outcome(batch.as_validated()).expect("dispatch");
    }

    /// What a host does when its scroll views say that they are at the start.
    fn reset(&mut self, ids: &[NodeId]) -> Vec<(NodeId, ScrollEvent)> {
        for id in ids {
            self.rt.scroll_by(*id, 0.0, -10_000.0).expect("scroll");
        }
        self.dispatch(|batch| {
            for id in ids {
                let input = ScrollEventInput {
                    surface: SurfaceId::ROOT,
                    node: *id,
                    timestamp: TimestampUs(16_000),
                    x: 0.0,
                    y: 0.0,
                    content_width: 200.0,
                    content_height: 900.0,
                };
                batch.push_scroll(input);
                batch.push_scroll_snap(input);
            }
        });
        std::mem::take(&mut *self.heard.borrow_mut())
    }
}

#[test]
fn the_app_never_hears_that_a_hidden_list_scrolled() {
    let mut app = Harness::new();
    let (list, beside) = (app.list, app.beside);
    let both = |id| [(id, ScrollEvent::Scroll), (id, ScrollEvent::Snap)];
    assert_eq!(app.rt.scroll_by(list, 0.0, 340.0).expect("scroll"), (0.0, 340.0));
    app.show(false);
    assert_eq!(app.reset(&[list]), []);
    assert_eq!(app.reset(&[list, beside]), both(beside), "what others do in the same batch arrives");
    app.show(true);
    assert_eq!(app.rt.scroll_by(list, 0.0, 0.0).expect("scroll"), (0.0, 340.0), "it is where it was");
    assert_eq!(app.reset(&[list, beside]), [both(list), both(beside)].concat(), "and people can scroll it again");
    assert_eq!(app.rt.scroll_by(list, 0.0, 0.0).expect("scroll"), (0.0, 0.0));
}
