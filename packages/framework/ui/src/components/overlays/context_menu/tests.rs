use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_context_menu::{ContextMenuItem, MenuItemState};
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_primitives::PresentationPolicy;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Interaction;
use nativeview_view::{AnyView, ReactiveSurface, Text, TraitScope};

use super::ContextMenu;
use super::spec::StableActionIds;
use crate::parts::MenuItem;
use crate::theme::{Theme, ThemeProvider};

#[test]
fn stable_action_ids_and_rich_menu_items_map_to_native_spec() {
    let mut ids = StableActionIds::default();
    let initial = vec![
        MenuItem::heading("Edit"),
        MenuItem::new("copy", "Copy")
            .icon("doc.on.doc")
            .shortcut("⌘C"),
        MenuItem::checkbox("wrap", "Word Wrap", true),
        MenuItem::separator(),
        MenuItem::radio("sort_name", "Name", "sort", true),
        MenuItem::radio("sort_date", "Date", "sort", false),
        MenuItem::new("delete", "Delete").destructive(true),
    ];
    let spec = ids.sync_and_build_spec(&initial);
    assert_eq!(
        spec.items.len(),
        4,
        "heading groups section items inline; radios group inline"
    );
    let ContextMenuItem::Submenu(ref edit_sec) = spec.items[0] else {
        panic!("expected inline heading section");
    };
    assert!(
        edit_sec.options.is_display_inline()
            && edit_sec.title == "Edit"
            && edit_sec.items.len() == 2
    );
    assert!(
        matches!(edit_sec.items[0], ContextMenuItem::Action(ref a) if a.icon.as_deref() == Some("doc.on.doc") && a.subtitle.as_deref() == Some("⌘C"))
    );
    assert!(
        matches!(edit_sec.items[1], ContextMenuItem::Action(ref a) if a.state == MenuItemState::On && a.attributes.keeps_menu_presented())
    );
    assert!(matches!(spec.items[1], ContextMenuItem::Separator));
    assert!(
        matches!(spec.items[2], ContextMenuItem::Submenu(ref s) if s.options.is_single_selection() && s.items.len() == 2)
    );
    assert!(
        matches!(spec.items[3], ContextMenuItem::Action(ref a) if a.attributes.is_destructive())
    );
}

#[test]
fn styled_context_menu_arrow_closes_hover_and_nested_submenus_ltr_and_rtl() {
    for (lang, open_key, close_key) in [
        ("en", "ArrowRight", "ArrowLeft"),
        ("ar", "ArrowLeft", "ArrowRight"),
    ] {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let menu = ContextMenu::builder()
                .test_id("cm")
                .presentation(PresentationPolicy::CUSTOM)
                .items(vec![
                    MenuItem::new("copy", "Copy"),
                    MenuItem::new("share", "Share").children(vec![
                        MenuItem::new("link", "Copy Link"),
                        MenuItem::new("export", "Export")
                            .children(vec![MenuItem::new("pdf", "PDF")]),
                    ]),
                ])
                .children(AnyView::new(Text("Target")))
                .build();
            TraitScope::new(
                TraitOverrides::new().with::<Locale>(Locale::new(lang)),
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(menu))
                    .build(),
            )
        });
        let mut headless = HeadlessBackend::new();
        let mut frame = 1u64;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let dispatch = |s: &mut ReactiveSurface,
                        h: &mut HeadlessBackend,
                        f: &mut u64,
                        push: &dyn Fn(&mut EventBatchBuf)| {
            let mut batch = EventBatchBuf::new();
            push(&mut batch);
            s.dispatch_events(batch.as_validated());
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
        };

        let trigger = surface.store().find_by_test_id("cm-trigger").unwrap();
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 24.0, 24.0);
        });
        assert!(surface.store().find_by_test_id("cm-menu").is_some());

        // Hover-open level-1 submenu on root -> close_key closes sub1 & keeps root + focus on trigger.
        let share = surface.store().find_by_test_id("cm-item-share").unwrap();
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_pointer(PointerEventInput::at(
                SurfaceId::ROOT,
                share,
                TimestampUs(2),
                InteractionEvent::PointerEnter,
                0.0,
                0.0,
            ));
        });
        assert!(
            surface
                .store()
                .find_by_test_id("cm-sub-content-share")
                .is_some(),
            "{lang}: hovering share should open sub1"
        );
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: share,
                timestamp: TimestampUs(3),
                key: close_key,
                code: close_key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            });
        });
        assert!(
            surface
                .store()
                .find_by_test_id("cm-sub-content-share")
                .is_none(),
            "{lang}: {close_key} must close hover-opened sub1"
        );
        assert!(
            surface.store().find_by_test_id("cm-menu").is_some(),
            "{lang}: root menu must stay open"
        );
        assert!(
            surface
                .store()
                .try_row::<Interaction>(share)
                .is_some_and(|i| i.autofocus()),
            "{lang}: focus must stay on root SubTrigger"
        );

        // 2-level nested hover (share -> export): close_key peels one level, repeat does not double-close.
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_pointer(PointerEventInput::at(
                SurfaceId::ROOT,
                share,
                TimestampUs(4),
                InteractionEvent::PointerEnter,
                0.0,
                0.0,
            ));
        });
        let export = surface.store().find_by_test_id("cm-item-export").unwrap();
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_pointer(PointerEventInput::at(
                SurfaceId::ROOT,
                export,
                TimestampUs(5),
                InteractionEvent::PointerEnter,
                0.0,
                0.0,
            ));
        });
        assert!(
            surface
                .store()
                .find_by_test_id("cm-sub-content-export")
                .is_some(),
            "{lang}: hovering export should open sub2"
        );
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: export,
                timestamp: TimestampUs(6),
                key: close_key,
                code: close_key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            });
        });
        assert!(
            surface
                .store()
                .find_by_test_id("cm-sub-content-export")
                .is_none(),
            "{lang}: first {close_key} must close sub2"
        );
        assert!(
            surface
                .store()
                .find_by_test_id("cm-sub-content-share")
                .is_some(),
            "{lang}: sub1 must remain open after closing sub2"
        );
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: export,
                timestamp: TimestampUs(7),
                key: close_key,
                code: close_key,
                flags: EventFlags::MOD_REPEAT,
                key_code: 0,
            });
        });
        assert!(
            surface
                .store()
                .find_by_test_id("cm-sub-content-share")
                .is_some(),
            "{lang}: held repeat {close_key} must not double-close sub1"
        );
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: export,
                timestamp: TimestampUs(8),
                key: close_key,
                code: close_key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            });
        });
        assert!(
            surface
                .store()
                .find_by_test_id("cm-sub-content-share")
                .is_none(),
            "{lang}: second {close_key} closes sub1"
        );
        assert!(surface.store().find_by_test_id("cm-menu").is_some());

        // Hover-open sub1 again, then open_key enters it and focuses first child ("link").
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_pointer(PointerEventInput::at(
                SurfaceId::ROOT,
                share,
                TimestampUs(9),
                InteractionEvent::PointerEnter,
                0.0,
                0.0,
            ));
        });
        dispatch(&mut surface, &mut headless, &mut frame, &|b| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: share,
                timestamp: TimestampUs(10),
                key: open_key,
                code: open_key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            });
        });
        let link = surface.store().find_by_test_id("cm-item-link").unwrap();
        assert!(
            surface
                .store()
                .try_row::<Interaction>(link)
                .is_some_and(|i| i.autofocus()),
            "{lang}: {open_key} on hover-opened SubTrigger must focus first submenu item"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn skia_context_menu_hover_submenu_arrow_close_and_nested_peel_ltr_rtl() {
    use nativeview_abi::{ColorRgba, NV_POINTER_TYPE_MOUSE};
    use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
    use nativeview_engine::{StoreBackend, Viewport as EngineViewport};
    use nativeview_interop::traits::ReducedMotion;
    use nativeview_style::TypedStyle;
    use nativeview_view::Node;

    for (lang, rtl, open_key, close_key) in [
        ("en-US", false, "ArrowRight", "ArrowLeft"),
        ("ar", true, "ArrowLeft", "ArrowRight"),
    ] {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let menu = ContextMenu::builder()
                .test_id("sk-cm")
                .presentation(PresentationPolicy::CUSTOM)
                .viewport(crate::positioning::Viewport::new(800.0, 480.0))
                .items(vec![
                    MenuItem::new("open", "Open"),
                    MenuItem::new("share", "Share").children(vec![
                        MenuItem::new("mail", "Mail"),
                        MenuItem::new("export", "Export").children(vec![
                            MenuItem::new("png", "PNG"),
                            MenuItem::new("jpeg", "JPEG"),
                        ]),
                    ]),
                ])
                .children(AnyView::new(Text("File")))
                .build();
            let left = if rtl { 540.0 } else { 24.0 };
            TraitScope::new(
                TraitOverrides::new()
                    .with::<Locale>(Locale::new(lang))
                    .with::<ReducedMotion>(true),
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(
                        Node::new()
                            .style(TypedStyle::col().padding(24.0).padding_left(left))
                            .child(menu),
                    ))
                    .build(),
            )
        });
        let mut skia = SkiaBackend::new();
        skia.set_viewport(
            SurfaceId::ROOT,
            EngineViewport {
                width: 800.0,
                height: 480.0,
                scale_factor: 1.0,
            },
        );
        let mut frame = 1u64;
        surface.commit_to(FrameId(frame), &mut skia).expect("init");

        let commit = |s: &mut ReactiveSurface, b: &mut SkiaBackend, f: &mut u64| {
            let _ = s.poll_work(std::task::Waker::noop());
            *f += 1;
            s.commit_to(FrameId(*f), b).expect("commit");
        };
        let trigger = surface.store().find_by_test_id("sk-cm-trigger").unwrap();
        let mut ev = EventBatchBuf::new();
        ev.push_context_menu(
            SurfaceId::ROOT,
            trigger,
            TimestampUs(10),
            if rtl { 540.0 } else { 32.0 },
            36.0,
        );
        surface.dispatch_events(ev.as_validated());
        commit(&mut surface, &mut skia, &mut frame);
        assert_eq!(skia.layout_tree().scene().open_overlays().len(), 1);

        // Hover Share -> opens level-1 submenu, hit-tests & rasterizes Export.
        let share = surface.store().find_by_test_id("sk-cm-item-share").unwrap();
        let share_rect = skia.visual_rect_of(surface.store(), share).unwrap();
        ev.clear();
        ev.push_pointer(PointerEventInput {
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(
                SurfaceId::ROOT,
                share,
                TimestampUs(20),
                InteractionEvent::PointerEnter,
                share_rect.x + share_rect.width * 0.5,
                share_rect.y + share_rect.height * 0.5,
            )
        });
        surface.dispatch_events(ev.as_validated());
        commit(&mut surface, &mut skia, &mut frame);
        assert_eq!(skia.layout_tree().scene().open_overlays().len(), 2);

        // Hover Export -> opens level-2 submenu, hit-tests & rasterizes PNG.
        let export = surface.store().find_by_test_id("sk-cm-item-export").unwrap();
        let exp_rect = skia.visual_rect_of(surface.store(), export).unwrap();
        ev.clear();
        ev.push_pointer(PointerEventInput {
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(
                SurfaceId::ROOT,
                export,
                TimestampUs(30),
                InteractionEvent::PointerEnter,
                exp_rect.x + exp_rect.width * 0.5,
                exp_rect.y + exp_rect.height * 0.5,
            )
        });
        surface.dispatch_events(ev.as_validated());
        commit(&mut surface, &mut skia, &mut frame);
        assert_eq!(skia.layout_tree().scene().open_overlays().len(), 3);
        let png = surface.store().find_by_test_id("sk-cm-item-png").unwrap();
        let png_rect = skia.visual_rect_of(surface.store(), png).unwrap();
        let (px, py) = (
            png_rect.x + png_rect.width * 0.5,
            png_rect.y + png_rect.height * 0.5,
        );
        assert_eq!(skia.hit_test(surface.store(), px, py), Some(png));
        let mut pixels = PixelBuffer::new(800, 480);
        skia.rasterize_with_store(surface.store(), &mut pixels, ColorRgba::BLACK);
        assert_ne!(pixels.get_rgb(px as u32, py as u32), Some((0, 0, 0)));

        // Close key peels sub2 only; repeat close key keeps sub1 open; fresh close key peels sub1.
        for (ts, flags, expected_overlays, sub2_alive, sub1_alive) in [
            (40u64, EventFlags::EMPTY, 2usize, false, true),
            (41, EventFlags::MOD_REPEAT, 2, false, true),
            (42, EventFlags::EMPTY, 1, false, false),
        ] {
            ev.clear();
            ev.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: export,
                timestamp: TimestampUs(ts),
                key: close_key,
                code: close_key,
                flags,
                key_code: 0,
            });
            surface.dispatch_events(ev.as_validated());
            commit(&mut surface, &mut skia, &mut frame);
            assert_eq!(
                skia.layout_tree().scene().open_overlays().len(),
                expected_overlays,
                "{lang} ts={ts}"
            );
            assert_eq!(
                surface.store().find_by_test_id("sk-cm-item-png").is_some(),
                sub2_alive
            );
            assert_eq!(
                surface
                    .store()
                    .find_by_test_id("sk-cm-item-export")
                    .is_some(),
                sub1_alive
            );
        }
        // Root stays open and Share holds focus; open_key re-enters sub1 cleanly.
        assert!(
            surface
                .store()
                .try_row::<Interaction>(share)
                .is_some_and(|i| i.autofocus()),
            "{lang}: Share trigger must hold focus"
        );
        ev.clear();
        ev.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: share,
            timestamp: TimestampUs(50),
            key: open_key,
            code: open_key,
            flags: EventFlags::EMPTY,
            key_code: 0,
        });
        surface.dispatch_events(ev.as_validated());
        commit(&mut surface, &mut skia, &mut frame);
        assert_eq!(skia.layout_tree().scene().open_overlays().len(), 2);
        let mail = surface.store().find_by_test_id("sk-cm-item-mail").unwrap();
        assert!(
            surface
                .store()
                .try_row::<Interaction>(mail)
                .is_some_and(|i| i.autofocus()),
            "{lang}: {open_key} must focus first item inside sub1"
        );
    }
}

/// Styled `ContextMenu` end-to-end regression for P0-1 & P2-3: dynamically disabling an open
/// submenu item closes its submenu, and removing a previously hovered submenu item after moving
/// to a leaf never panics on subsequent keyboard navigation.
#[test]
fn styled_context_menu_dynamic_items_disable_and_remove_submenu_safely() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_reactive::LocalSignal;
    use nativeview_view::Prop;

    let items_slot: Rc<Cell<Option<LocalSignal<Vec<MenuItem>>>>> = Rc::new(Cell::new(None));
    let items_cap = Rc::clone(&items_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(vec![
            MenuItem::new("copy", "Copy"),
            MenuItem::new("paste", "Paste"),
            MenuItem::new("share", "Share").children(vec![MenuItem::new("link", "Copy Link")]),
        ]);
        items_cap.set(Some(items));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ContextMenu::builder()
                    .test_id("dyn-cm")
                    .presentation(PresentationPolicy::CUSTOM)
                    .items(Prop::Derived(Box::new(move || items.get())))
                    .children(AnyView::new(Text("Target")))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let trigger = surface.store().find_by_test_id("dyn-cm-trigger").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 12.0, 12.0);
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    // Hover Share -> opens sub-content-share.
    let share = surface.store().find_by_test_id("dyn-cm-item-share").unwrap();
    b.clear();
    b.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        share,
        TimestampUs(2),
        InteractionEvent::PointerEnter,
        0.0,
        0.0,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("dyn-cm-sub-content-share").is_some());

    // P2-3: reactively disable Share -> closes sub-content-share!
    let items_sig = items_slot.get().unwrap();
    surface.run_in_runtime(|| {
        items_sig.set(vec![
            MenuItem::new("copy", "Copy"),
            MenuItem::new("paste", "Paste"),
            MenuItem::new("share", "Share")
                .disabled(true)
                .children(vec![MenuItem::new("link", "Copy Link")]),
        ]);
    });
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("dyn-cm-sub-content-share").is_none(),
        "disabling Share must close its open submenu"
    );

    // Re-enable, hover Share -> hover leaf Copy -> remove Share -> KeyDown must not panic!
    surface.run_in_runtime(|| {
        items_sig.set(vec![
            MenuItem::new("copy", "Copy"),
            MenuItem::new("paste", "Paste"),
            MenuItem::new("share", "Share").children(vec![MenuItem::new("link", "Copy Link")]),
        ]);
    });
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    let share = surface.store().find_by_test_id("dyn-cm-item-share").unwrap();
    let copy = surface.store().find_by_test_id("dyn-cm-item-copy").unwrap();
    b.clear();
    b.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        share,
        TimestampUs(3),
        InteractionEvent::PointerEnter,
        0.0,
        0.0,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("dyn-cm-sub-content-share").is_some());

    b.clear();
    b.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        copy,
        TimestampUs(4),
        InteractionEvent::PointerEnter,
        0.0,
        0.0,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(7), &mut headless).unwrap();

    surface.run_in_runtime(|| {
        items_sig.set(vec![
            MenuItem::new("copy", "Copy"),
            MenuItem::new("paste", "Paste"),
        ]);
    });
    surface.commit_to(FrameId(8), &mut headless).unwrap();

    b.clear();
    b.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: copy,
        timestamp: TimestampUs(5),
        key: "ArrowDown",
        code: "ArrowDown",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(9), &mut headless).unwrap();
    let paste = surface.store().find_by_test_id("dyn-cm-item-paste").unwrap();
    assert!(surface.store().try_row::<Interaction>(paste).is_some_and(|i| i.autofocus()));
}
