//! Row highlight of the `Custom` menu under a pointer: one highlight at a time, none where the
//! pointer is on nothing, and the keyboard picks up from there.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NodeId, PointerEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::Interaction;
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

use super::{Accessory, Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use crate::focus::FocusScope;
use crate::presentation::PresentationPolicy;

struct Menu {
    surface: ReactiveSurface,
    headless: HeadlessBackend,
    focus: Rc<RefCell<Option<LocalSignal<FocusScope>>>>,
    frame: u64,
}

impl Menu {
    fn open() -> Self {
        let focus: Rc<RefCell<Option<LocalSignal<FocusScope>>>> = Rc::default();
        let provided = Rc::clone(&focus);
        let row = |id: &'static str| Item::builder().test_id(id).children(AnyView::new(Text(id))).build();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let scope = LocalSignal::new(FocusScope::new());
            nativeview_reactive::provide_context(scope);
            *provided.borrow_mut() = Some(scope);
            Root::builder()
                .presentation(PresentationPolicy::CUSTOM)
                .children(AnyView::new((
                    Trigger::builder().test_id("trigger").children(AnyView::new(Text("Hold"))).build(),
                    Accessory::builder()
                        .children(ChildrenFn::new(|| AnyView::new(Text("👍"))))
                        .build(),
                    Content::builder()
                        .id("content")
                        .test_id("content")
                        .children(ChildrenFn::new(move || {
                            let sub = Sub::builder()
                                .children(AnyView::new((
                                    SubTrigger::builder().test_id("more").children(AnyView::new(Text("More"))).build(),
                                    SubContent::builder()
                                        .children(ChildrenFn::new(move || AnyView::new(row("sub-one"))))
                                        .build(),
                                )))
                                .build();
                            AnyView::new((row("one"), row("two"), sub))
                        }))
                        .build(),
                )))
                .build()
        });
        let mut m = Self { surface, headless: HeadlessBackend::new(), focus, frame: 0 };
        m.commit();
        let trigger = m.node("trigger");
        m.dispatch(|b| b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 5.0, 5.0));
        m
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface.commit_to(FrameId(self.frame), &mut self.headless).unwrap();
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.surface.store().find_by_test_id(test_id).expect("mounted")
    }

    fn dispatch(&mut self, push: impl FnOnce(&mut EventBatchBuf)) {
        let mut batch = EventBatchBuf::new();
        push(&mut batch);
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn pointer(&mut self, kind: InteractionEvent, node: NodeId) {
        self.dispatch(|b| b.push_pointer(PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(2), kind, 0.0, 0.0)));
    }

    /// The one node that asks the host for its real focus.
    fn focused(&self) -> Vec<String> {
        let store = self.surface.store();
        ["content", "one", "two", "more", "sub-one"]
            .into_iter()
            .filter(|id| {
                let node = store.find_by_test_id(id);
                node.is_some_and(|n| store.try_row::<Interaction>(n).is_some_and(|i| i.autofocus()))
            })
            .map(str::to_owned)
            .collect()
    }

    fn key(&mut self, node: NodeId, key: &str) {
        self.dispatch(|b| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(3),
                key,
                code: key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            });
        });
    }

    fn highlighted(&mut self) -> Option<String> {
        let scope = self.focus.borrow().expect("provided");
        self.surface.run_in_runtime(|| scope.with_untracked(|s| s.active().map(str::to_owned)))
    }
}

#[test]
fn leaving_a_row_highlights_nothing_until_the_next_row_or_key() {
    let mut m = Menu::open();
    let (one, two) = (m.node("one"), m.node("two"));
    m.pointer(InteractionEvent::PointerEnter, two);
    assert_eq!(m.highlighted().as_deref(), Some("two"));
    // A late leave of the row before does not take the highlight from the current one.
    m.pointer(InteractionEvent::PointerLeave, one);
    assert_eq!(m.highlighted().as_deref(), Some("two"));
    m.pointer(InteractionEvent::PointerLeave, two);
    assert_eq!(m.highlighted().as_deref(), Some("content"), "the menu itself keeps the keyboard");

    let content = m.node("content");
    m.key(content, "ArrowDown");
    assert_eq!(m.highlighted().as_deref(), Some("one"));
}

#[test]
fn an_accessory_under_the_pointer_takes_the_highlight_from_the_rows() {
    let mut m = Menu::open();
    assert_eq!(m.highlighted().as_deref(), Some("content"), "the menu opens without a highlight");
    let one = m.node("one");
    m.pointer(InteractionEvent::PointerEnter, one);
    let stack = m.surface.store().parent(m.node("content")).expect("stack");
    let accessory = m.surface.store().children(stack)[1]; // after the backdrop
    m.pointer(InteractionEvent::PointerEnter, accessory);
    assert_eq!(m.highlighted().as_deref(), Some("content"));

    // From a submenu's row: its submenu closes too.
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.surface.store().find_by_test_id("sub-one").is_some());
    m.pointer(InteractionEvent::PointerEnter, accessory);
    assert_eq!(m.highlighted().as_deref(), Some("content"));
    assert!(m.surface.store().find_by_test_id("sub-one").is_none());
}

#[test]
fn the_real_focus_is_on_the_deepest_highlighted_row() {
    let mut m = Menu::open();
    assert_eq!(m.focused(), ["content"]);
    let (one, more) = (m.node("one"), m.node("more"));
    m.pointer(InteractionEvent::PointerEnter, one);
    assert_eq!(m.focused(), ["one"]);
    m.pointer(InteractionEvent::PointerLeave, one);
    assert_eq!(m.focused(), ["content"]);

    // Hovering opens the submenu but leaves the highlight on its row.
    m.pointer(InteractionEvent::PointerEnter, more);
    assert_eq!(m.focused(), ["more"]);
    let inner = m.node("sub-one");
    m.pointer(InteractionEvent::PointerEnter, inner);
    assert_eq!(m.focused(), ["sub-one"]);
    m.pointer(InteractionEvent::PointerLeave, inner);
    assert_eq!(m.focused(), ["more"]);

    // Releasing on the row keeps the submenu open.
    m.dispatch(|b| b.push_press(SurfaceId::ROOT, more, TimestampUs(4), 0.0, 0.0));
    assert!(m.surface.store().find_by_test_id("sub-one").is_some());
}

#[test]
fn escape_on_a_submenu_trigger_leaves_just_its_open_level() {
    let mut m = Menu::open();
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.surface.store().find_by_test_id("sub-one").is_some());
    m.key(more, "Escape");
    assert!(m.surface.store().find_by_test_id("sub-one").is_none());
    assert_eq!(m.focused(), ["more"]);
}

#[test]
fn the_keyboard_enters_and_leaves_a_submenu_with_the_focus() {
    let mut m = Menu::open();
    let content = m.node("content");
    m.key(content, "End");
    assert_eq!(m.focused(), ["more"]);
    let more = m.node("more");
    m.key(more, "ArrowRight");
    assert_eq!(m.focused(), ["sub-one"]);
    let inner = m.node("sub-one");
    m.key(inner, "ArrowLeft");
    assert_eq!(m.focused(), ["more"]);
    assert!(m.surface.store().find_by_test_id("sub-one").is_none());
}
