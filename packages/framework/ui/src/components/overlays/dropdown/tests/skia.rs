//! Exercise actual cascading menu panels, including the clip and scroll stack of the list.

use nativeview_abi::{
    ColorRgba, EventBatchBuf, FrameId, InteractionEvent, NV_POINTER_TYPE_MOUSE, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_layout::PressOutcome;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Overflow, OverlayLayer, Visual};

use nativeview_view::{ReactiveSurface, TraitScope, view};

use crate::prelude::{DropdownMenu, MenuItem, Theme, ThemeProvider, TypedStyle};

#[test]
fn dropdown_submenus_paint_and_hit_outside_the_root_list() {
    exercise_menu(false, false);
}

#[test]
fn dropdown_submenus_track_scroll_and_dismiss_only_levels_above_the_press() {
    exercise_menu(true, false);
}

#[test]
fn dropdown_submenus_open_on_the_left_in_rtl() {
    exercise_menu(false, true);
}

fn exercise_menu(scroll: bool, rtl: bool) {
    let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = picked.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut items = vec![
            MenuItem::new("copy", "Copy"),
            MenuItem::new("export", "Export").children(vec![
                MenuItem::new("image", "Image").children(vec![
                    MenuItem::new("png", "PNG"),
                    MenuItem::new("jpeg", "JPEG"),
                ]),
                MenuItem::new("pdf", "PDF"),
            ]),
            MenuItem::new("print", "Print"),
        ];
        if scroll {
            items.extend((0..16).map(|id| MenuItem::new(format!("row{id}"), format!("Item {id}"))));
        }
        let locale = Locale::new(if rtl { "ar" } else { "en-US" });
        let left = if rtl { 560.0 } else { 24.0 };
        let log = log.clone();
        let menu = view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Node(style: TypedStyle::col().padding(24.0).padding_left(left)) {
                    DropdownMenu(
                        open: true, test_id: "file", trigger_label: "File", items: items,
                        on_select: move |item: String| log.borrow_mut().push(item),
                    )
                }
            }
        };
        TraitScope::new(TraitOverrides::new().with::<Locale>(locale), menu)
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
    let root = surface
        .store()
        .find_by_test_id("file-menu")
        .expect("root menu");
    let copy = surface
        .store()
        .find_by_test_id("file-item-copy")
        .expect("Copy row");
    let list = surface.store().parent(copy).expect("scrollable list");
    let visual = surface
        .store()
        .try_row::<Visual>(root)
        .expect("rounded panel");
    assert!(visual.border_radius() > 0.0);
    assert_eq!(visual.overflow_y(), Overflow::Hidden);
    if scroll {
        assert_eq!(
            skia.set_scroll_offset(surface.store(), list, 0.0, 10.0).1,
            10.0
        );
    }
    for (frame, trigger, panel, item) in [
        (2, "export", "file-menu", "image"),
        (3, "image", "file-sub-content-export", "png"),
    ] {
        let anchor = surface
            .store()
            .find_by_test_id(&format!("file-item-{trigger}"))
            .expect(trigger);
        let a = skia
            .visual_rect_of(surface.store(), anchor)
            .expect("menu layout");
        let mut events = EventBatchBuf::new();
        events.push_pointer(PointerEventInput {
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(
                SurfaceId::ROOT,
                anchor,
                TimestampUs(frame * 1000),
                InteractionEvent::PointerEnter,
                a.x + a.width * 0.5,
                a.y + a.height * 0.5,
            )
        });
        surface.dispatch_events(events.as_validated());
        surface
            .commit_to(FrameId(frame), &mut skia)
            .expect("menu layout");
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
        let ordinary = skia.visual_rect_of(store, copy).expect("menu layout");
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
        .commit_to(FrameId(4), &mut skia)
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
