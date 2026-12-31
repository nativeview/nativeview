//! Row highlight of the `Custom` menu under a pointer: one highlight at a time, none where the
//! pointer is on nothing, and the keyboard picks up from there.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NodeId, PointerEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::Interaction;
use nativeview_tables::TestIdExt;
#[cfg(feature = "overlays")]
use nativeview_view::LazyChildren;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitScope};

#[cfg(feature = "overlays")]
use super::state::MenuLevelContext;
use super::{Accessory, Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use crate::focus::FocusScope;
use crate::presentation::PresentationPolicy;

struct Menu {
    surface: ReactiveSurface,
    headless: HeadlessBackend,
    focus: Rc<RefCell<Option<LocalSignal<FocusScope>>>>,
    #[cfg(feature = "overlays")]
    root_level: Rc<RefCell<Option<MenuLevelContext>>>,
    frame: u64,
}

impl Menu {
    fn open() -> Self {
        Self::open_with_locale(None)
    }

    fn open_with_locale(lang: Option<&'static str>) -> Self {
        let focus: Rc<RefCell<Option<LocalSignal<FocusScope>>>> = Rc::default();
        let provided = Rc::clone(&focus);
        #[cfg(feature = "overlays")]
        let root_level: Rc<RefCell<Option<MenuLevelContext>>> = Rc::default();
        #[cfg(feature = "overlays")]
        let level_cap = Rc::clone(&root_level);
        let row = |id: &'static str| Item::builder().test_id(id).children(AnyView::new(Text(id))).build();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let scope = LocalSignal::new(FocusScope::new());
            nativeview_reactive::provide_context(scope);
            *provided.borrow_mut() = Some(scope);
            #[cfg(feature = "overlays")]
            let level_cap = Rc::clone(&level_cap);
            let root = Root::builder()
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
                            #[cfg(feature = "overlays")]
                            let probe = {
                                let cap = Rc::clone(&level_cap);
                                Node::new().child(LazyChildren(move || {
                                    *cap.borrow_mut() =
                                        nativeview_reactive::try_use_context::<MenuLevelContext>();
                                }))
                            };
                            #[cfg(not(feature = "overlays"))]
                            let probe = Node::new();
                            let sub1 = Sub::builder()
                                .id("sub1")
                                .children(AnyView::new((
                                    SubTrigger::builder().test_id("more").children(AnyView::new(Text("More"))).build(),
                                    SubContent::builder()
                                        .test_id("sub1-content")
                                        .children(ChildrenFn::new(move || {
                                            let sub2 = Sub::builder()
                                                .id("sub2")
                                                .children(AnyView::new((
                                                    SubTrigger::builder().test_id("deeper").children(AnyView::new(Text("Deeper"))).build(),
                                                    SubContent::builder()
                                                        .test_id("sub2-content")
                                                        .children(ChildrenFn::new(move || AnyView::new(row("sub-two"))))
                                                        .build(),
                                                )))
                                                .build();
                                            AnyView::new((row("sub-one"), row("sub-one-b"), sub2))
                                        }))
                                        .build(),
                                )))
                                .build();
                            AnyView::new((probe, row("one"), row("two"), sub1))
                        }))
                        .build(),
                )))
                .build();
            if let Some(code) = lang {
                AnyView::new(TraitScope::new(
                    TraitOverrides::new().with::<Locale>(Locale::new(code)),
                    root,
                ))
            } else {
                AnyView::new(root)
            }
        });
        let mut m = Self {
            surface,
            headless: HeadlessBackend::new(),
            focus,
            #[cfg(feature = "overlays")]
            root_level,
            frame: 0,
        };
        m.commit();
        let trigger = m.node("trigger");
        m.dispatch(|b| b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 5.0, 5.0));
        m
    }

    fn commit(&mut self) {
        self.frame += 1;
        let _ = self.surface.poll_work(std::task::Waker::noop());
        self.surface.commit_to(FrameId(self.frame), &mut self.headless).unwrap();
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.surface.store().find_by_test_id(test_id).expect("mounted")
    }

    fn has(&self, test_id: &str) -> bool {
        self.surface.store().find_by_test_id(test_id).is_some()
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
        ["content", "one", "two", "more", "sub-one", "sub-one-b", "deeper", "sub-two"]
            .into_iter()
            .filter(|id| {
                let node = store.find_by_test_id(id);
                node.is_some_and(|n| store.try_row::<Interaction>(n).is_some_and(|i| i.autofocus()))
            })
            .map(str::to_owned)
            .collect()
    }

    fn key(&mut self, node: NodeId, key: &str) {
        self.key_with_flags(node, key, EventFlags::EMPTY);
    }

    fn key_repeat(&mut self, node: NodeId, key: &str) {
        self.key_with_flags(node, key, EventFlags::MOD_REPEAT);
    }

    fn key_with_flags(&mut self, node: NodeId, key: &str, flags: EventFlags) {
        self.dispatch(|b| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(3),
                key,
                code: key,
                flags,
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

#[test]
fn arrow_left_closes_hover_opened_submenu_and_keeps_focus_on_root_trigger() {
    let mut m = Menu::open();
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content") && m.has("sub-one"));
    assert_eq!(m.focused(), ["more"]);

    // ArrowLeft closes the hover-opened submenu while keeping root open and focus on `more`.
    m.key(more, "ArrowLeft");
    assert!(!m.has("sub1-content") && !m.has("sub-one"));
    assert!(m.has("content"));
    assert_eq!(m.focused(), ["more"]);

    // Root with no open submenu: ArrowLeft is a no-op (root stays open).
    m.key(more, "ArrowLeft");
    assert!(m.has("content"));
    assert_eq!(m.focused(), ["more"]);
}

#[test]
fn arrow_left_closes_nested_hover_submenus_one_level_at_a_time_and_ignores_repeat() {
    let mut m = Menu::open();
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"));
    let deeper = m.node("deeper");
    m.pointer(InteractionEvent::PointerEnter, deeper);
    assert!(m.has("sub2-content") && m.has("sub-two"));
    assert_eq!(m.focused(), ["deeper"]);

    // First ArrowLeft closes ONLY sub2; sub1 remains open and focus stays on `deeper`.
    m.key(deeper, "ArrowLeft");
    assert!(!m.has("sub2-content") && !m.has("sub-two"));
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["deeper"]);

    // Held repeat ArrowLeft must NOT close sub1 as well.
    m.key_repeat(deeper, "ArrowLeft");
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["deeper"]);

    // Second fresh ArrowLeft closes sub1 and restores focus to `more`; root stays open.
    m.key(deeper, "ArrowLeft");
    assert!(!m.has("sub1-content"));
    assert!(m.has("content"));
    assert_eq!(m.focused(), ["more"]);
}

#[test]
fn rtl_arrow_right_closes_hover_submenu_and_arrow_left_enters_it() {
    let mut m = Menu::open_with_locale(Some("ar"));
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["more"]);

    // RTL open key (ArrowLeft) enters the already-open submenu and focuses its first item.
    m.key(more, "ArrowLeft");
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["sub-one"]);

    // RTL close key (ArrowRight) from inside sub1 closes it and returns focus to `more`.
    let inner = m.node("sub-one");
    m.key(inner, "ArrowRight");
    assert!(!m.has("sub1-content"));
    assert_eq!(m.focused(), ["more"]);

    // Hover-open sub1 again; RTL ArrowRight on `more` closes sub1 directly, keeping root open.
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"));
    m.key(more, "ArrowRight");
    assert!(!m.has("sub1-content"));
    assert!(m.has("content"));
    assert_eq!(m.focused(), ["more"]);

    // RTL ArrowRight on root without an open submenu is a no-op.
    m.key(more, "ArrowRight");
    assert!(m.has("content"));
    assert_eq!(m.focused(), ["more"]);
}

#[test]
fn arrow_right_enters_hover_submenu_and_vertical_arrows_close_it() {
    let mut m = Menu::open();
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["more"]);

    // ArrowRight on hover-opened SubTrigger enters and focuses its first item.
    m.key(more, "ArrowRight");
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["sub-one"]);

    // ArrowLeft leaves sub1 back to `more`.
    let inner = m.node("sub-one");
    m.key(inner, "ArrowLeft");
    assert!(!m.has("sub1-content"));
    assert_eq!(m.focused(), ["more"]);

    // Hover-open sub1 again, then ArrowUp moves highlight to `two` and closes the stale submenu.
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"));
    m.key(more, "ArrowUp");
    assert!(!m.has("sub1-content"));
    assert_eq!(m.focused(), ["two"]);
}

#[cfg(feature = "overlays")]
#[test]
fn arrow_left_preempts_active_hover_corridor_without_reopening_submenu() {
    use std::cell::Cell;

    use nativeview_reactive::Callback;

    use super::corridor::PendingHover;
    use crate::hover_corridor::PointerSample;
    use crate::positioning::Rect;

    let mut m = Menu::open();
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"));

    let root_level = m
        .root_level
        .borrow()
        .clone()
        .expect("root MenuLevelContext captured");
    let reopen_hits = Rc::new(Cell::new(0u32));
    let hits_cb = Rc::clone(&reopen_hits);
    m.surface.run_in_runtime(|| {
        root_level.corridor.arm(
            PointerSample::mouse(50.0, 20.0, 10),
            Some(Rect::new(0.0, 0.0, 100.0, 32.0)),
            Some(Rect::new(100.0, 0.0, 140.0, 96.0)),
            root_level.commit_pending,
        );
        *root_level.pending_hover.borrow_mut() = Some(PendingHover {
            item_id: "more".to_owned(),
            submenu_id: Some("sub1".to_owned()),
            open_sub_on_hover: Some(Callback::new(move |()| hits_cb.set(hits_cb.get() + 1))),
            is_inactive: None,
        });
        assert!(root_level.corridor.is_active());
    });

    // ArrowLeft must preempt the corridor, close sub1, and prevent any timer commit from reopening it.
    m.key(more, "ArrowLeft");
    assert!(!m.has("sub1-content"));
    assert_eq!(m.focused(), ["more"]);
    m.surface.run_in_runtime(|| {
        assert!(!root_level.corridor.is_active());
        assert!(root_level.pending_hover.borrow().is_none());
        let _ = root_level.commit_pending.try_call(());
    });
    m.commit();
    assert_eq!(reopen_hits.get(), 0);
    assert!(!m.has("sub1-content"));
}

#[test]
fn enter_enters_hover_opened_submenu_and_modified_or_composing_close_keys_are_ignored() {
    let mut m = Menu::open();
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["more"]);

    // Composing and Ctrl/Alt/Meta modified ArrowLeft must not close the submenu.
    for flags in [
        EventFlags::COMPOSING,
        EventFlags::MOD_CTRL,
        EventFlags::MOD_ALT,
        EventFlags::MOD_META,
    ] {
        m.key_with_flags(more, "ArrowLeft", flags);
        assert!(m.has("sub1-content"));
        assert_eq!(m.focused(), ["more"]);
    }

    // Enter on an already hover-opened SubTrigger enters and focuses its first child item.
    m.key(more, "Enter");
    assert!(m.has("sub1-content"));
    assert_eq!(m.focused(), ["sub-one"]);
}

/// P1-2 regression: pressing `open_key` on a non-first leaf inside a submenu must NOT bubble to
/// the parent level and yank focus back to item #1 (both LTR and RTL).
#[test]
fn open_key_on_non_first_submenu_leaf_never_bubbles_or_yanks_focus_ltr_and_rtl() {
    use nativeview_abi::KeyOutcome;

    for (lang, open_key) in [("en", "ArrowRight"), ("ar", "ArrowLeft")] {
        let mut m = Menu::open_with_locale(Some(lang));
        let more = m.node("more");
        m.pointer(InteractionEvent::PointerEnter, more);
        m.key(more, open_key);
        assert_eq!(m.focused(), ["sub-one"]);

        let sub_one = m.node("sub-one");
        m.key(sub_one, "ArrowDown");
        assert_eq!(m.focused(), ["sub-one-b"]);

        let sub_one_b = m.node("sub-one-b");
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: sub_one_b,
            timestamp: TimestampUs(9),
            key: open_key,
            code: open_key,
            flags: EventFlags::EMPTY,
            key_code: 0,
        });
        m.surface.dispatch_events(batch.as_validated());
        let outcome = m.surface.take_key_outcome();
        m.commit();
        assert_eq!(outcome, KeyOutcome::DefaultPrevented, "{lang}: leaf {open_key} consumed");
        assert_eq!(m.focused(), ["sub-one-b"], "{lang}: focus must stay on second leaf");
    }
}

/// P2-1 regression: pressing `open_key`, `Enter`, or `Space` on a parent `SubTrigger` while a
/// grandchild submenu (`sub2`) is open must close `sub2` instead of leaving it orphaned open.
#[test]
fn entering_parent_trigger_while_grandchild_submenu_open_closes_grandchild() {
    for key in ["ArrowRight", "Enter", " "] {
        let mut m = Menu::open();
        let more = m.node("more");
        m.pointer(InteractionEvent::PointerEnter, more);
        let deeper = m.node("deeper");
        m.pointer(InteractionEvent::PointerEnter, deeper);
        assert!(m.has("sub1-content") && m.has("sub2-content"));

        m.key(more, key);
        assert!(m.has("sub1-content"), "key={key:?}: sub1 must stay open");
        assert!(!m.has("sub2-content"), "key={key:?}: grandchild sub2 must close");
        assert_eq!(m.focused(), ["sub-one"], "key={key:?}: focus moves to first sub1 item");
    }
}

/// P2-2 regression: hovering back from grandchild `sub2` onto root `SubTrigger` (`more`) must
/// close `sub2`, keep `sub1` open, and restore focus to `more`.
#[test]
fn hovering_back_from_grandchild_to_root_trigger_closes_grandchild_and_restores_focus() {
    let mut m = Menu::open();
    let more = m.node("more");
    m.pointer(InteractionEvent::PointerEnter, more);
    let deeper = m.node("deeper");
    m.pointer(InteractionEvent::PointerEnter, deeper);
    assert!(m.has("sub1-content") && m.has("sub2-content"));
    assert_eq!(m.focused(), ["deeper"]);

    m.pointer(InteractionEvent::PointerEnter, more);
    assert!(m.has("sub1-content"), "sub1 must stay open");
    assert!(!m.has("sub2-content"), "grandchild sub2 must close");
    assert_eq!(m.focused(), ["more"], "focus must return to root trigger");
}

/// P2-3 regression: reactively disabling an open `SubTrigger` closes its open submenu (and any
/// open grandchild submenu).
#[test]
fn reactively_disabling_open_submenu_trigger_closes_submenu() {
    use std::cell::Cell;
    use nativeview_reactive::Signal;
    use nativeview_view::Prop;

    let dis_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let dis_cap = Rc::clone(&dis_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let more_disabled = Signal::new(false);
        dis_cap.set(Some(more_disabled));
        Root::builder()
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new((
                Trigger::builder().test_id("trigger").children(AnyView::new(Text("T"))).build(),
                Content::builder()
                    .test_id("content")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Item::builder().test_id("one").children(AnyView::new(Text("One"))).build(),
                            Sub::builder()
                                .id("sub1")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("more")
                                        .disabled(Prop::Derived(Box::new(move || more_disabled.get())))
                                        .children(AnyView::new(Text("More")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("sub1-content")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("sub-one")
                                                    .children(AnyView::new(Text("Sub One")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let trigger = surface.store().find_by_test_id("trigger").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 5.0, 5.0);
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let more = surface.store().find_by_test_id("more").unwrap();
    b.clear();
    b.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        more,
        TimestampUs(2),
        InteractionEvent::PointerEnter,
        0.0,
        0.0,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("sub1-content").is_some());

    let more_disabled = dis_slot.get().unwrap();
    surface.run_in_runtime(|| more_disabled.set(true));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("sub1-content").is_none(),
        "reactively disabling an open SubTrigger must close its SubContent"
    );
}
