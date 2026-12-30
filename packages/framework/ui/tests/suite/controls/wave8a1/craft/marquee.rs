//! `Marquee`: the cloned track, pausing, running in reverse, and reduced motion.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, InteractionEvent, SurfaceId};
use nativeview_engine::StoreBackend;
use nativeview_interop::traits::ReducedMotion;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, Interaction, PointerEvents};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, Text};

use crate::common::UiHarness;

#[test]
fn marquee_ui_dual_track_clone_pause_hover_focus_and_reduced_motion() {
    let tick_sig: Rc<RefCell<Option<LocalSignal<f32>>>> = Rc::new(RefCell::new(None));
    let ctrl_ref: Rc<RefCell<Option<MarqueeController>>> = Rc::new(RefCell::new(None));
    let tick_slot = Rc::clone(&tick_sig);
    let ctrl_slot = Rc::clone(&ctrl_ref);

    let mut h = UiHarness::new(move || {
        let tick = LocalSignal::new(0.0f32);
        let ctrl = use_marquee(50.0);
        *tick_slot.borrow_mut() = Some(tick);
        *ctrl_slot.borrow_mut() = Some(ctrl);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Marquee::builder()
                    .test_id("mq")
                    .controller(Some(ctrl))
                    .tick_dt_s(Some(tick))
                    .children(nativeview_view::ChildrenFn::new(|| {
                        AnyView::new(
                            Node::new()
                                .style(TypedStyle::new().width_px(180.0).height_px(24.0))
                                .aria(
                                    nativeview_view::AriaProps::new()
                                        .role(nativeview_tables::tables::AriaRole::Link),
                                )
                                .with(
                                    nativeview_ui::parts::InteractionProps::new()
                                        .focusable(true)
                                        .tab_index(0i16),
                                )
                                .child(Text("Ticker item")),
                        )
                    }))
                    .build(),
            ))
            .build()
    });

    // Drain initial resize event so use_node_rect measures the track width.
    let mut batch = EventBatchBuf::with_capacity(16, 0);
    h.backend.drain_events(&mut batch);
    let _ = h.dispatch_events(batch.as_validated());
    h.render();

    let ctrl = ctrl_ref.borrow().expect("ctrl");
    h.surface.in_root_scope(|| ctrl.set_measured_width(180.0));
    h.render();

    // `mq` -> child 0 (`marquee-strip`) -> `[marquee-track, marquee-track-clone]`.
    let root = h.find("mq");
    let strip = h.children_of(root)[0];
    let strip_kids = h.children_of(strip);
    assert_eq!(
        strip_kids.len(),
        2,
        "Marquee must mount primary + clone track"
    );
    let clone_id = strip_kids[1];
    let clone_a11y = h
        .surface
        .store()
        .try_row::<Accessibility>(clone_id)
        .expect("clone a11y");
    assert!(clone_a11y.hidden());
    let clone_inter = h
        .surface
        .store()
        .try_row::<Interaction>(clone_id)
        .expect("clone inter");
    assert!(clone_inter.inert());
    assert_eq!(clone_inter.pointer_events(), Some(PointerEvents::None));

    // Deterministic advance via tick_dt_s.
    let tick = tick_sig.borrow().expect("tick");
    h.surface.in_root_scope(|| tick.set(0.5));
    h.render();
    let off_after_tick = h.surface.in_root_scope(|| ctrl.offset_px());
    assert!((off_after_tick - 25.0).abs() < 1e-2);

    // Hover pauses progression.
    h.pointer_event("mq", InteractionEvent::PointerEnter, 10.0, 10.0, 0, false);
    h.surface.in_root_scope(|| tick.set(0.5));
    h.render();
    let off_paused = h.surface.in_root_scope(|| ctrl.offset_px());
    assert!((off_paused - 25.0).abs() < 1e-2, "hover must pause marquee");
    h.pointer_event("mq", InteractionEvent::PointerLeave, 10.0, 10.0, 0, false);

    let link = h.children_of(strip_kids[0])[0];
    for target in [link, root] {
        super::super::send(&mut h, |batch, [at]| {
            batch.push_focus(SurfaceId::ROOT, target, at)
        });
        assert!(h.surface.in_root_scope(|| ctrl.is_paused()));
        super::super::send(&mut h, |batch, [at]| {
            batch.push_blur(SurfaceId::ROOT, target, at)
        });
        assert!(!h.surface.in_root_scope(|| ctrl.is_paused()));
    }

    // ReducedMotion unmounts clone track and resets offset to 0.0.
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    assert_eq!(
        h.children_of(strip).len(),
        1,
        "ReducedMotion must unmount clone track"
    );
    let off_reduced = h.surface.in_root_scope(|| ctrl.offset_px());
    assert_eq!(off_reduced, 0.0);
}

#[test]
fn web_focus_pauses_for_a_descendant_without_bubbling_to_ordinary_listeners() {
    use nativeview_backend_web::events::{WebEventState, resolve_focus_dispatch};

    let controller = Rc::new(Cell::new(None));
    let out = Rc::clone(&controller);
    let callbacks = Rc::new(RefCell::new(Vec::new()));
    let focus = Rc::clone(&callbacks);
    let blur = Rc::clone(&callbacks);
    let mut h = UiHarness::new(move || {
        let ctrl = use_marquee(50.0);
        out.set(Some(ctrl));
        let marquee = Marquee::builder()
            .test_id("ticker")
            .controller(Some(ctrl))
            .children(nativeview_view::ChildrenFn::new(|| {
                AnyView::new(
                    Node::new()
                        .aria(nativeview_view::AriaProps::new().role(nativeview_tables::tables::AriaRole::Link))
                        .with(nativeview_ui::parts::InteractionProps::new().focusable(true))
                        .child(Text("Open article")),
                )
            }))
            .build();
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Node::new()
                    .test_id("parent")
                    .on_focus(move |_| focus.borrow_mut().push(InteractionEvent::Focus))
                    .on_blur(move |_| blur.borrow_mut().push(InteractionEvent::Blur))
                    .child(marquee),
            ))
            .build()
    });

    let mut web = WebEventState::new();
    web.sync(h.surface.store(), h.surface.last_changes(), |_, _, _| {});
    let ctrl = controller.get().expect("marquee");
    let root = h.find("ticker");
    let strip = h.children_of(root)[0];
    let track = h.children_of(strip)[0];
    let link = h.children_of(track)[0];
    let parent = h.find("parent");
    for event in [InteractionEvent::Focus, InteractionEvent::Blur] {
        assert!(!web.listens::<Interaction>(link, event));
        assert!(web.listens::<Interaction>(root, event));
        let chain = std::iter::successors(Some(link), |&id| h.surface.store().parent(id));
        let target = resolve_focus_dispatch(&web, chain, event).expect("dispatch descendant");
        assert_eq!(target, link);
        super::super::send(&mut h, |batch, [at]| {
            if event == InteractionEvent::Focus {
                batch.push_focus(SurfaceId::ROOT, target, at);
            } else {
                batch.push_blur(SurfaceId::ROOT, target, at);
            }
        });
        assert_eq!(h.surface.in_root_scope(|| ctrl.is_paused()), event == InteractionEvent::Focus);
        assert!(callbacks.borrow().is_empty());
    }
    super::super::send(&mut h, |batch, [start, end]| {
        batch.push_focus(SurfaceId::ROOT, parent, start);
        batch.push_blur(SurfaceId::ROOT, parent, end);
    });
    assert_eq!(callbacks.borrow().as_slice(), [InteractionEvent::Focus, InteractionEvent::Blur]);
}

#[test]
fn marquee_reverse_primary_track_focus_pause_and_preserved_external_paused_state() {
    let ctrl_ref: Rc<Cell<Option<MarqueeController>>> = Rc::new(Cell::new(None));
    let ctrl_slot = Rc::clone(&ctrl_ref);

    let mut h = UiHarness::new(move || {
        let ctrl = use_marquee(60.0);
        // Pre-pause BEFORE mounting Marquee — mount effect must NOT overwrite it!
        ctrl.set_paused(true);
        ctrl_slot.set(Some(ctrl));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Marquee::builder()
                    .test_id("mq-rev")
                    .controller(Some(ctrl))
                    .reverse(true)
                    .pause_on_focus(true)
                    .children(nativeview_view::ChildrenFn::new(|| {
                        AnyView::new(
                            Node::new()
                                .style(TypedStyle::new().width_px(200.0).height_px(24.0))
                                .child(Text("Reverse item")),
                        )
                    }))
                    .build(),
            ))
            .build()
    });

    // External pre-paused controller remains paused on mount.
    let ctrl = ctrl_ref.get().expect("ctrl");
    assert!(
        h.surface.in_root_scope(|| ctrl.is_paused()),
        "mounting Marquee without explicit paused prop must preserve pre-paused controller"
    );

    // `pause_on_focus(true)` makes root keyboard-focusable (`tab_index = 0`).
    let root = h.find("mq-rev");
    let root_inter = h
        .surface
        .store()
        .try_row::<Interaction>(root)
        .expect("root interaction");
    assert!(root_inter.focusable());
    assert_eq!(root_inter.tab_index(), Some(0));

    // In `reverse = true`, `leading_clone` is child 0 (inert/aria-hidden) and interactive
    // `primary_track` is child 1 so primary occupies the viewport at offset = 0!
    let strip = h.children_of(root)[0];
    let kids = h.children_of(strip);
    assert_eq!(kids.len(), 2);
    let leading = kids[0];
    let primary = kids[1];
    assert!(
        h.surface
            .store()
            .try_row::<Accessibility>(leading)
            .is_some_and(|a| a.hidden())
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Interaction>(leading)
            .and_then(|i| i.pointer_events()),
        Some(PointerEvents::None)
    );
    assert!(
        !h.surface
            .store()
            .try_row::<Accessibility>(primary)
            .is_some_and(|a| a.hidden())
    );

    // ReducedMotion unmounts leading clone leaving only interactive primary track!
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    let kids_rm = h.children_of(strip);
    assert_eq!(kids_rm.len(), 1);
    assert!(
        !h.surface
            .store()
            .try_row::<Accessibility>(kids_rm[0])
            .is_some_and(|a| a.hidden())
    );
}
