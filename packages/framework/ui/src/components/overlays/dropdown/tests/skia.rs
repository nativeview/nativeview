//! Exercise actual cascading menu panels, including the clip and scroll stack of the list.

use nativeview_abi::{
    ColorRgba, EventBatchBuf, FrameId, InteractionEvent, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::{Locale, ReducedMotion, TraitOverrides};
use nativeview_layout::PressOutcome;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Overflow, OverlayLayer, Visual};

use nativeview_primitives::PresentationPolicy;
use nativeview_view::{AnyView, ReactiveSurface, TraitScope, view};

use crate::prelude::{ContextMenu, DropdownMenu, MenuItem, Theme, ThemeProvider, TypedStyle};

#[test]
fn dropdown_submenus_paint_and_hit_outside_the_root_list() {
    exercise_menu(false, false, false, Activation::Hover);
}

#[test]
fn dropdown_submenus_track_scroll_and_dismiss_only_levels_above_the_press() {
    exercise_menu(false, true, false, Activation::Hover);
}

#[test]
fn dropdown_submenus_open_on_the_left_in_rtl() {
    exercise_menu(false, false, true, Activation::Hover);
}

#[test]
fn context_menu_cascades_through_a_rounded_scroll_panel() {
    for rtl in [false, true] {
        exercise_menu(true, false, rtl, Activation::Hover);
        exercise_menu(true, true, rtl, Activation::Hover);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Activation {
    Hover,
    HoverPress,
    Touch,
    Scrub,
    Click,
    Pen,
}

#[test]
fn dropdown_touch_enter_waits_for_the_press() {
    exercise_menu(false, false, false, Activation::Touch);
}

#[test]
fn context_menu_touch_enter_waits_for_the_press() {
    exercise_menu(true, false, false, Activation::Touch);
}

#[test]
fn dropdown_press_keeps_a_hovered_trigger_open() {
    exercise_menu(false, false, false, Activation::HoverPress);
}

#[test]
fn context_menu_and_dropdown_open_on_mouse_press_or_pen_hover() {
    for context in [false, true] {
        for activation in [Activation::Click, Activation::Pen, Activation::HoverPress] {
            exercise_menu(context, false, false, activation);
        }
    }
}

fn mounted_menu(
    context: bool,
    scroll: bool,
    rtl: bool,
    picked: &std::rc::Rc<std::cell::RefCell<Vec<String>>>,
) -> (ReactiveSurface, SkiaBackend) {
    let log = picked.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut items = vec![
            MenuItem::new("open", "Open"),
            MenuItem::new("share", "Share").children(vec![
                MenuItem::new("mail", "Mail"),
                MenuItem::new("export", "Export").children(vec![
                    MenuItem::new("png", "PNG"),
                    MenuItem::new("jpeg", "JPEG"),
                ]),
                MenuItem::new("pdf", "PDF"),
            ]),
            MenuItem::new("view", "View").children(vec![MenuItem::new("zoom", "Zoom")]),
            MenuItem::new("print", "Print"),
        ];
        if scroll {
            items.extend((0..16).map(|id| MenuItem::new(format!("row{id}"), format!("Item {id}"))));
        }
        let locale = Locale::new(if rtl { "ar" } else { "en-US" });
        let left = if rtl { 560.0 } else { 24.0 };
        let log = log.clone();
        let widget = if context {
            AnyView::new(view! {
                ContextMenu(
                    test_id: "file", items: items, presentation: PresentationPolicy::CUSTOM,
                    viewport: crate::positioning::Viewport::new(800.0,480.0),
                    on_select: move |item: String| log.borrow_mut().push(item),
                ) { "File" }
            })
        } else {
            AnyView::new(view! {
                DropdownMenu(
                    open: true, test_id: "file", trigger_label: "File", items: items,
                    on_select: move |item: String| log.borrow_mut().push(item),
                )
            })
        };
        let menu = view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Node(style: TypedStyle::col().padding(24.0).padding_left(left)) {
                    {widget}
                }
            }
        };
        TraitScope::new(
            TraitOverrides::new()
                .with::<Locale>(locale)
                .with::<ReducedMotion>(true),
            menu,
        )
    });
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 480.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut skia)
        .expect("menu layout");
    if context {
        let trigger = surface
            .store()
            .find_by_test_id("file-trigger")
            .expect("context trigger");
        let mut events = EventBatchBuf::new();
        events.push_context_menu(
            SurfaceId::ROOT,
            trigger,
            TimestampUs(100),
            if rtl { 550.0 } else { 30.0 },
            35.0,
        );
        surface.dispatch_events(events.as_validated());
        surface
            .commit_to(FrameId(2), &mut skia)
            .expect("context menu");
    }
    (surface, skia)
}

fn exercise_menu(context: bool, scroll: bool, rtl: bool, activation: Activation) {
    let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (mut surface, mut skia) = mounted_menu(context, scroll, rtl, &picked);
    let root = surface
        .store()
        .find_by_test_id("file-menu")
        .expect("root menu");
    let first = surface
        .store()
        .find_by_test_id("file-item-open")
        .expect("Open row");
    let list = surface.store().parent(first).expect("scrollable list");
    let visual = surface
        .store()
        .try_row::<Visual>(root)
        .expect("rounded panel");
    assert!(visual.border_radius() > 0.0);
    assert_eq!(
        visual.overflow_y(),
        if context {
            Overflow::Auto
        } else {
            Overflow::Hidden
        }
    );
    if scroll {
        assert_eq!(
            skia.set_scroll_offset(surface.store(), list, 0.0, 10.0).1,
            10.0
        );
    }
    for (frame, trigger, panel, item) in [
        (2, "share", "file-menu", "export"),
        (3, "export", "file-sub-content-share", "png"),
    ] {
        let anchor = surface
            .store()
            .find_by_test_id(&format!("file-item-{trigger}"))
            .expect(trigger);
        let a = skia
            .visual_rect_of(surface.store(), anchor)
            .expect("menu layout");
        let (x, y) = (a.x + a.width * 0.5, a.y + a.height * 0.5);
        let mut events = EventBatchBuf::new();
        let pointer_type = match activation {
            Activation::Touch | Activation::Scrub => NV_POINTER_TYPE_TOUCH,
            Activation::Pen => NV_POINTER_TYPE_PEN,
            _ => NV_POINTER_TYPE_MOUSE,
        };
        let time = frame * 1000;
        if activation != Activation::Click {
            events.push_pointer(PointerEventInput {
                pointer_type,
                buttons: u16::from(activation == Activation::Scrub),
                ..PointerEventInput::at(
                    SurfaceId::ROOT,
                    anchor,
                    TimestampUs(time),
                    InteractionEvent::PointerEnter,
                    x,
                    y,
                )
            });
            surface.dispatch_events(events.as_validated());
            surface
                .commit_to(FrameId(frame * 2), &mut skia)
                .expect("enter");
            let mounted = surface
                .store()
                .find_by_test_id(&format!("file-item-{item}"))
                .is_some();
            assert_eq!(
                mounted,
                activation != Activation::Touch,
                "touch must wait for activation"
            );
        }
        if matches!(
            activation,
            Activation::Click | Activation::Touch | Activation::HoverPress
        ) {
            let mut press = EventBatchBuf::new();
            for event in [InteractionEvent::PointerDown, InteractionEvent::PointerUp] {
                press.push_pointer(PointerEventInput {
                    pointer_type,
                    ..PointerEventInput::at(
                        SurfaceId::ROOT,
                        anchor,
                        TimestampUs(time + 1),
                        event,
                        x,
                        y,
                    )
                });
            }
            press.push_press(SurfaceId::ROOT, anchor, TimestampUs(time + 2), x, y);
            surface.dispatch_events(press.as_validated());
            surface
                .commit_to(FrameId(frame * 2 + 1), &mut skia)
                .expect("press");
        }
        let store = surface.store();
        let parent = skia
            .visual_rect_of(store, store.find_by_test_id(panel).expect("menu node"))
            .expect("menu layout");
        let target = store
            .find_by_test_id(&format!("file-item-{item}"))
            .expect(item);
        let rect = skia.visual_rect_of(store, target).expect("menu layout");
        let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        let mut pixels = PixelBuffer::new(800, 480);
        skia.rasterize_with_store(store, &mut pixels, ColorRgba::BLACK);
        if rtl {
            assert!(x < parent.x, "{parent:?} {rect:?}");
        } else {
            assert!(x > parent.x + parent.width, "{parent:?} {rect:?}");
        }
        assert_ne!(
            pixels.get_rgb(x as u32, y as u32),
            Some((0, 0, 0)),
            "{item} at {rect:?}"
        );
        assert_eq!(skia.hit_test(store, x, y), Some(target));
        let scene = skia.layout_tree().scene();
        assert_eq!(scene.hit_test(store, x, y), Some(target));
        let layers = scene.open_overlays();
        assert_eq!(layers.len(), frame as usize);
        let submenu = *layers.last().expect("topmost submenu");
        assert_eq!(submenu.layer, OverlayLayer::Menu);
        assert_eq!(submenu.anchor, anchor);
        #[cfg(feature = "web-html")]
        {
            use nativeview_web_html::{HtmlInvoker, HtmlSemantics, PopoverAction, SemanticElement};
            let semantics = store
                .try_row::<HtmlSemantics>(anchor)
                .expect("submenu button");
            assert_eq!(semantics.element(), Some(SemanticElement::Button));
            assert_eq!(semantics.popover_action(), Some(PopoverAction::Show));
            let invoker = store
                .try_row::<HtmlInvoker>(anchor)
                .expect("popover invoker");
            let id = store
                .try_row::<nativeview_tables::tables::DebugId>(submenu.node)
                .expect("panel id");
            assert_eq!(invoker.popover_target(), id.id());
        }
        assert!(submenu.light_dismiss && submenu.close_on_escape);
        assert!(submenu.backdrop().is_none());
        assert!((submenu.origin_y - a.y).abs() <= 1.0, "{a:?} {submenu:?}");
        assert_eq!(scene.close_request_target(), Some(submenu.node));
        let press = |x, y| {
            scene.top_layer_press_at(store, skia.hit_test_any(store, x, y), |ro| {
                skia.overlay_contains_point(store, ro, x, y)
            })
        };
        assert_eq!(press(x, y).outcome, PressOutcome::Inside);
        assert_eq!(
            press(790.0, 470.0).light_dismissed(layers).count(),
            layers.len()
        );
        let ordinary = skia.visual_rect_of(store, first).expect("menu layout");
        assert_eq!(
            press(ordinary.x + 10.0, ordinary.y + ordinary.height - 8.0)
                .light_dismissed(layers)
                .collect::<Vec<_>>(),
            layers[1..]
                .iter()
                .rev()
                .map(|ro| ro.node)
                .collect::<Vec<_>>(),
        );
        // Sample the far edge and both ends of the protruding panel, away from rounded corners.
        for u in [0.1, 0.9] {
            for v in [0.15, 0.85] {
                let px = (submenu.origin_x + submenu.width * u) as u32;
                let py = (submenu.origin_y + submenu.height * v) as u32;
                assert_ne!(pixels.get_rgb(px, py), Some((0, 0, 0)), "{px} {py}");
            }
        }
        if scroll {
            let below = store
                .find_by_test_id("file-item-row10")
                .expect("menu layout");
            let offscreen = skia.visual_rect_of(store, below).expect("menu layout");
            assert_ne!(
                skia.hit_test(store, offscreen.x + 5.0, offscreen.y + 5.0),
                Some(below)
            );
            assert_eq!(
                skia.set_scroll_offset(store, list, 0.0, 10.0 * frame as f32)
                    .1,
                10.0 * frame as f32
            );
            let moved = skia.visual_rect_of(store, target).expect("menu layout");
            assert!((moved.y - rect.y + 10.0).abs() < 0.1, "{moved:?} {rect:?}");
            assert_eq!(skia.hit_test(store, x, y - 10.0), Some(target));
        }
    }
    let mut events = EventBatchBuf::new();
    let top = skia
        .layout_tree()
        .scene()
        .open_overlays()
        .last()
        .unwrap()
        .node;
    events.push_custom_with_flags(
        SurfaceId::ROOT,
        top,
        TimestampUs(4000),
        "close",
        &[],
        nativeview_abi::EventFlags::NO_BUBBLE,
    );
    surface.dispatch_events(events.as_validated());
    surface
        .commit_to(FrameId(8), &mut skia)
        .expect("menu layout");
    assert_eq!(skia.layout_tree().scene().open_overlays().len(), 2);
    assert!(surface.store().find_by_test_id("file-item-png").is_none());
    let store = surface.store();
    let pdf = store
        .find_by_test_id("file-item-pdf")
        .expect("second level still open");
    let rect = skia.visual_rect_of(store, pdf).expect("PDF row");
    let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    let target = skia.hit_test(store, x, y).expect("PDF pointer target");
    let mut press = EventBatchBuf::new();
    press.push_press(SurfaceId::ROOT, target, TimestampUs(5000), x, y);
    surface.dispatch_events(press.as_validated());
    assert_eq!(picked.borrow().as_slice(), ["pdf"]);
}

#[test]
fn context_menu_held_touch_opens_submenus_before_release() {
    exercise_menu(true, false, false, Activation::Scrub);
}

#[test]
fn context_menu_hover_reopens_after_switching_to_a_sibling() {
    revisit(true, "view");
}

#[test]
fn context_menu_hover_reopens_after_visiting_a_leaf() {
    revisit(true, "open");
}

#[test]
fn dropdown_sibling_survives_focus_return_from_the_closed_panel() {
    revisit(false, "view");
}

#[test]
fn dropdown_sibling_survives_tab_into_a_closing_submenu() {
    use nativeview_abi::EventFlags;
    use nativeview_layout::{FocusMove, FocusTraverseFlags};
    use nativeview_tables::interaction::FocusModality;

    for rtl in [false, true] {
        for deep in [false, true] {
            let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let (mut surface, mut skia) = mounted_menu(false, false, rtl, &picked);
            let _ = surface.poll_work(std::task::Waker::noop());
            let find = |s: &ReactiveSurface, name: &str| {
                s.store()
                    .find_by_test_id(&format!("file-item-{name}"))
                    .expect(name)
            };
            let mut frame = 1;
            let ts = TimestampUs(1_000);
            let mut dispatch =
                |surface: &mut ReactiveSurface, skia: &mut SkiaBackend, events: EventBatchBuf| {
                    surface.dispatch_events(events.as_validated());
                    frame += 1;
                    surface
                        .commit_to(FrameId(frame), skia)
                        .expect("commit menu events");
                };
            for name in if deep {
                &["share", "export"][..]
            } else {
                &["share"][..]
            } {
                let trigger = find(&surface, name);
                let r = skia
                    .visual_rect_of(surface.store(), trigger)
                    .expect("trigger");
                let (x, y) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
                assert_eq!(skia.hit_test(surface.store(), x, y), Some(trigger));
                skia.set_focused_node_with_modality(
                    surface.store(),
                    Some(trigger),
                    FocusModality::Pointer,
                );
                let mut events = EventBatchBuf::new();
                events.push_focus(SurfaceId::ROOT, trigger, ts);
                events.push_press(SurfaceId::ROOT, trigger, ts, x, y);
                dispatch(&mut surface, &mut skia, events);
            }
            let target = skia
                .traverse_focus(
                    surface.store(),
                    skia.focused_node(),
                    FocusMove::Next,
                    FocusTraverseFlags::SCROLL_INTO_VIEW,
                )
                .target;
            let item = find(&surface, if deep { "png" } else { "mail" });
            assert_eq!(target, Some(item), "Tab into the open panel");
            skia.set_focused_node_with_modality(surface.store(), target, FocusModality::Keyboard);
            let mut tab = EventBatchBuf::new();
            tab.push_focus_with_flags(SurfaceId::ROOT, item, ts, EventFlags::FOCUS_VISIBLE);
            dispatch(&mut surface, &mut skia, tab);
            let view = find(&surface, "view");
            let r = skia.visual_rect_of(surface.store(), view).expect("View");
            let mut hover = EventBatchBuf::new();
            hover.push_pointer(PointerEventInput {
                pointer_type: NV_POINTER_TYPE_MOUSE,
                flags: EventFlags::NO_BUBBLE,
                ..PointerEventInput::at(
                    SurfaceId::ROOT,
                    view,
                    ts,
                    InteractionEvent::PointerEnter,
                    r.x + r.width * 0.5,
                    r.y + r.height * 0.5,
                )
            });
            dispatch(&mut surface, &mut skia, hover);
            let zoom = find(&surface, "zoom");
            let (previous, next, visible) = skia.take_focus_transition().expect("panel teardown");
            assert_eq!(previous, Some(item));
            let share = find(&surface, "share");
            assert_eq!(next, Some(share));
            assert!(visible);
            let mut returned = EventBatchBuf::new();
            returned.push_focus_with_flags(SurfaceId::ROOT, share, ts, EventFlags::FOCUS_VISIBLE);
            dispatch(&mut surface, &mut skia, returned);
            assert!(
                surface.store().is_live(zoom),
                "View closed on focus return, rtl={rtl} deep={deep}"
            );
            let r = skia.visual_rect_of(surface.store(), zoom).expect("Zoom");
            assert_eq!(
                skia.hit_test(surface.store(), r.x + r.width * 0.5, r.y + r.height * 0.5),
                Some(zoom)
            );

            // Subsequent keyboard focus is real navigation, even to the same trigger.
            for trigger in [view, share] {
                let mut focus = EventBatchBuf::new();
                focus.push_focus_with_flags(
                    SurfaceId::ROOT,
                    trigger,
                    ts,
                    EventFlags::FOCUS_VISIBLE,
                );
                dispatch(&mut surface, &mut skia, focus);
            }
            assert!(!surface.store().is_live(zoom));
        }
    }
}

fn revisit(context: bool, sibling: &str) {
    use nativeview_abi::LayoutEventInput;
    use nativeview_tables::tables::Interaction;
    let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (mut surface, mut skia) = mounted_menu(context, false, false, &picked);
    let mut frame = 2;
    let mut previous = None;
    let _ = surface.poll_work(std::task::Waker::noop());
    for name in ["share", "export", sibling, "share", "mail"] {
        let find = |name| {
            surface
                .store()
                .find_by_test_id(&format!("file-item-{name}"))
                .expect(name)
        };
        let id = find(name);
        let rect = skia.visual_rect_of(surface.store(), id).expect("row");
        let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        assert_eq!(skia.hit_test(surface.store(), x, y), Some(id));
        let ts = TimestampUs(frame * 1_000);
        let mut batch = EventBatchBuf::new();
        // Send mounted trigger and panel geometry, including the grandchild that
        // will unmount while its pointer corridor is still armed.
        for key in ["share", "export", "view"] {
            for part in ["item", "sub-content"] {
                let Some(node) = surface
                    .store()
                    .find_by_test_id(&format!("file-{part}-{key}"))
                else {
                    continue;
                };
                let r = skia
                    .visual_rect_of(surface.store(), node)
                    .expect("item or panel");
                batch.push_layout(LayoutEventInput {
                    surface: SurfaceId::ROOT,
                    node,
                    timestamp: ts,
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                });
            }
        }
        let pointer = |node, kind, x, y| PointerEventInput {
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: nativeview_abi::EventFlags::NO_BUBBLE,
            ..PointerEventInput::at(SurfaceId::ROOT, node, ts, kind, x, y)
        };
        if let Some((old, a, b)) = previous.take() {
            batch.push_pointer(pointer(old, InteractionEvent::PointerLeave, a, b));
        }
        batch.push_pointer(pointer(id, InteractionEvent::PointerEnter, x, y));
        surface.dispatch_events(batch.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut skia).expect("hover");
        if !context && name == "view" {
            let mut focus = EventBatchBuf::new();
            let trigger = surface
                .store()
                .find_by_test_id("file-item-share")
                .expect("previous trigger");
            focus.push_focus(SurfaceId::ROOT, trigger, ts);
            surface.dispatch_events(focus.as_validated());
            frame += 1;
            surface
                .commit_to(FrameId(frame), &mut skia)
                .expect("focus returned");
        }
        let child = match name {
            "share" => Some("mail"),
            "export" => Some("png"),
            "view" => Some("zoom"),
            _ => None,
        };
        if let Some(child) = child {
            assert!(
                surface
                    .store()
                    .find_by_test_id(&format!("file-item-{child}"))
                    .is_some(),
                "{name} did not stay open"
            );
        }
        if name == "mail" {
            if context {
                assert!(
                    surface
                        .store()
                        .try_row::<Interaction>(id)
                        .expect("row")
                        .autofocus(),
                    "the remounted row must receive the hover"
                );
            }
            let mut press = EventBatchBuf::new();
            press.push_press(SurfaceId::ROOT, id, ts, x, y);
            surface.dispatch_events(press.as_validated());
            assert_eq!(picked.borrow().as_slice(), ["mail"]);
        }
        previous = Some((id, x, y));
    }
}
