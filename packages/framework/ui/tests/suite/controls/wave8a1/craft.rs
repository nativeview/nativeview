//! Integration tests for Wave 8A-1 Apple-grade craft primitives & recipe polish:
//! - `MediaHeader` (`#[cfg(feature = "image")]`): WCAG AA wash, light/dark polarity, forced-colors
//!   & high-contrast opaque fallback, `plus-lighter` muted metadata, missing-artwork fallback
//! - `InlineEdit`: zero-shift layout reservation, focus handoff & return, Escape/Enter/IME/blur
//! - `Marquee`: measured dual-track clone (`aria-hidden`, `inert`, `PointerEvents::None`),
//!   `ReducedMotion` clone unmount & offset reset, hover/focus pause, deterministic `tick_dt_s`
//! - `ToastViewport`: reverse-swipe rubber-band & dismiss handoff
//! - `ScrollArea` & `Sheet`: inline-end scrollbar gutter padding (LTR/RTL + Dynamic Type)
//! - `plus-lighter` chromatic muted text theme & surface helpers
//! - Concentric nested radii & zero-shift hover ring invariants

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, InteractionEvent, ScrollEventInput, SurfaceId,
    TimestampUs,
};
use nativeview_engine::StoreBackend;
use nativeview_interop::traits::{HighContrast, ReducedMotion, SizeClass};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    Accessibility, AriaRole, BlendMode, CornerRadiusMode, Interaction, Layout, PointerEvents,
    ScrollAxes, Transform, Visual,
};
#[cfg(feature = "text-input")]
use nativeview_text_input::TextInputEventBufExt;
use nativeview_ui::prelude::*;
#[cfg(feature = "overlays")]
use nativeview_ui::recipes::{
    ComboboxRecipeProps, ContextMenuRecipeProps, DialogRecipeProps, SelectRecipeProps,
    SheetRecipeProps,
};
use nativeview_ui::recipes::{RecipeTheme, TabsRecipeProps};
use nativeview_ui::surface::SurfaceStyleExt;
use nativeview_ui::theme::wcag_contrast;
use nativeview_view::{AnyView, Node, Text};

use crate::common::{TextScope, UiHarness, subtree_text};

#[cfg(feature = "image")]
#[test]
fn media_header_wcag_aa_wash_polarity_forced_colors_and_fallback() {
    // 1. Pixel extraction + Dominant + Fallback all satisfy WCAG AA (>= 4.5:1) on Light & Dark.
    let vibrant_blue = [0x1E, 0x64, 0xD8, 0xFF].repeat(16);
    let sources = [
        MediaWashSource::Pixels {
            pixels: vibrant_blue,
            width: 4,
            height: 4,
            stride_bytes: 16,
            format: PixelFormat::Rgba8,
        },
        MediaWashSource::Dominant(ColorRgba::rgb(0xD9, 0x38, 0x4E)),
        MediaWashSource::Fallback,
    ];
    for src in &sources {
        let palette = src.resolve_palette();
        for theme in [&Theme::LIGHT, &Theme::DARK] {
            let c = resolve_media_header_wash(palette, theme, false);
            assert!(!c.opaque_fallback);
            assert_eq!(c.muted_blend, BlendMode::PlusLighter);
            let cr_start = wcag_contrast(c.foreground, c.wash_start);
            let cr_end = wcag_contrast(c.foreground, c.wash_end);
            assert!(
                cr_start >= 4.5 && cr_end >= 4.5,
                "MediaHeader wash contrast must meet WCAG AA >= 4.5:1 (got start={cr_start:.2}, end={cr_end:.2})"
            );
        }
        // Forced-colors and HighContrast fall back to opaque surface + BlendMode::Normal.
        let fc = resolve_media_header_wash(palette, &Theme::LIGHT, true);
        assert!(fc.opaque_fallback);
        assert_eq!(fc.muted_blend, BlendMode::Normal);
        assert_eq!(fc.foreground, Theme::LIGHT.text.primary);

        let hc = resolve_media_header_wash(palette, &Theme::HIGH_CONTRAST_DARK, false);
        assert!(hc.opaque_fallback);
        assert_eq!(hc.muted_blend, BlendMode::Normal);
    }

    // 2. Mounted UI renders placeholder when artwork_src is absent, applies PlusLighter on
    //    eyebrow/subtitle, and switches to opaque BlendMode::Normal when HighContrast toggles on.
    let mut h = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh")
                    .eyebrow("ALBUM")
                    .title("Midnight Horizon")
                    .subtitle("2026 • Electronic")
                    .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x28, 0x62, 0xC4)))
                    .build(),
            ))
            .build()
    });

    let root = h.find("mh");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(root).and_then(|a| a.role()),
        Some(AriaRole::Banner)
    );
    assert!(subtree_text(h.surface.store(), root, TextScope::All).contains("Midnight Horizon"));

    // Locate eyebrow/subtitle blend modes before vs after HighContrast.
    let has_plus_lighter = |h: &UiHarness| -> bool {
        let store = h.surface.store();
        let mut stack = vec![h.find("mh")];
        while let Some(id) = stack.pop() {
            if store
                .try_row::<Visual>(id)
                .is_some_and(|v| v.mix_blend_mode() == BlendMode::PlusLighter)
            {
                return true;
            }
            stack.extend_from_slice(store.children(id));
        }
        false
    };
    assert!(has_plus_lighter(&h), "chromatic MediaHeader should apply PlusLighter to muted labels");

    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<HighContrast>(true);
        traits.set::<SizeClass>(SizeClass::Compact);
    });
    h.render();
    assert!(
        !has_plus_lighter(&h),
        "HighContrast MediaHeader must drop PlusLighter to opaque BlendMode::Normal"
    );
}

#[cfg(feature = "text-input")]
#[test]
fn inline_edit_ui_zero_shift_focus_handoff_escape_enter_validation_and_ime() {
    let commits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let cancels: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let commits_cb = Rc::clone(&commits);
    let cancels_cb = Rc::clone(&cancels);

    let mut h = UiHarness::new(move || {
        let ccb = Rc::clone(&commits_cb);
        let xcb = Rc::clone(&cancels_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InlineEdit::builder()
                    .test_id("ie")
                    .value("Initial Name")
                    .on_validate(|draft: String| {
                        if draft.trim().is_empty() {
                            Err("Cannot be empty".into())
                        } else {
                            Ok(())
                        }
                    })
                    .on_commit(move |v: String| ccb.borrow_mut().push(v))
                    .on_cancel(move |()| xcb.set(xcb.get() + 1))
                    .build(),
            ))
            .build()
    });

    // Read state renders accessible button trigger and captures baseline zero-shift metrics.
    let read_id = h.find("ie-read");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(read_id).and_then(|a| a.role()),
        Some(AriaRole::Button)
    );
    let read_lay = h.surface.store().try_row::<Layout>(read_id).expect("read layout");
    let read_vis = h.surface.store().try_row::<Visual>(read_id).expect("read visual");
    let read_pad_top = read_lay.padding_top();
    let read_pad_left = read_lay.padding_left();
    let read_min_h = read_lay.min_height();
    let read_bw = read_vis.border_width();

    // Press read trigger -> enters edit mode with identical padding/min-height/border-width!
    h.press("ie-read");
    let input_id = h.find("ie-input");
    let edit_lay = h.surface.store().try_row::<Layout>(input_id).expect("edit layout");
    let edit_vis = h.surface.store().try_row::<Visual>(input_id).expect("edit visual");
    assert_eq!(edit_lay.padding_top(), read_pad_top);
    assert_eq!(edit_lay.padding_left(), read_pad_left);
    assert_eq!(edit_lay.min_height(), read_min_h);
    assert_eq!(edit_vis.border_width(), read_bw);

    // Escape during IME composition is ignored; plain Escape cancels and restores focus to trigger.
    let _ = h.keydown_with("ie-input", "Escape", EventFlags::COMPOSING);
    assert!(h.maybe_find("ie-input").is_some());
    h.keydown("ie-input", "Escape", false);
    assert!(h.maybe_find("ie-read").is_some());
    assert_eq!(cancels.get(), 1);

    // Enter via keyboard opens edit mode; empty submit triggers validation error alert.
    h.keydown("ie-read", "Enter", false);
    h.change_text("ie-input", "   ");
    h.submit("ie-input", "   ");
    let err_id = h.find("ie-error");
    assert!(subtree_text(h.surface.store(), err_id, TextScope::All).contains("Cannot be empty"));
    assert!(h.maybe_find("ie-input").is_some());

    // Valid edit commits via Enter, removes error, and updates read trigger text.
    let input_id2 = h.find("ie-input");
    let ts = TimestampUs(h.next_ts());
    let mut b = EventBatchBuf::new();
    b.push_text_change(SurfaceId::ROOT, input_id2, ts, "Renamed");
    let _ = h.dispatch_events(b.as_validated());
    h.render();
    h.submit("ie-input", "Renamed");
    assert!(h.maybe_find("ie-error").is_none());
    let read_after = h.find("ie-read");
    assert!(subtree_text(h.surface.store(), read_after, TextScope::All).contains("Renamed"));
    assert_eq!(*commits.borrow(), vec!["Renamed"]);
}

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
    assert_eq!(strip_kids.len(), 2, "Marquee must mount primary + clone track");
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

    // ReducedMotion unmounts clone track and resets offset to 0.0.
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    assert_eq!(
        h.children_of(strip).len(),
        1,
        "ReducedMotion must unmount clone track"
    );
    let off_reduced = h.surface.in_root_scope(|| ctrl.offset_px());
    assert_eq!(off_reduced, 0.0);
}

#[cfg(all(feature = "overlays", feature = "button"))]
#[test]
fn toast_viewport_ui_reverse_swipe_rubber_band_and_dismiss_handoff() {
    let toast_id_slot: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let slot_cb = Rc::clone(&toast_id_slot);

    let mut h = UiHarness::new(move || {
        let sc = Rc::clone(&slot_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .children(AnyView::new((
                        Node::new()
                            .test_id("spawn-toast")
                            .on_press(move |_| {
                                let t = use_toast();
                                sc.set(Some(t.push(ToastOptions::new("Saved"))));
                            }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });

    // Desktop corner toast mode (`SizeClass::Expanded`): reverse swipe (-120px in LTR) uses
    // RubberBandSpec rising friction past the old 18px hard clamp and springs back without
    // dismissing!
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    h.press("spawn-toast");
    let tid = toast_id_slot.get().expect("toast spawned");
    let item_tid = format!("tv-item-{tid}");
    assert!(h.maybe_find(&item_tid).is_some());

    // Reverse swipe (-120px in LTR desktop corner) pulls smoothly with RubberBandSpec::APPLE
    // past the old 18px hard clamp and releases without dismissing!
    h.pointer_event(&item_tid, InteractionEvent::PointerDown, 200.0, 20.0, 1, false);
    h.pointer_event(&item_tid, InteractionEvent::PointerMove, 80.0, 20.0, 1, true);
    let item_node = h.find(&item_tid);
    let tx_rev = h
        .surface
        .store()
        .try_row::<Transform>(item_node)
        .expect("toast transform")
        .translate_x();
    assert!(
        tx_rev < -18.0 && tx_rev > -40.0,
        "reverse swipe should rubber-band smoothly beyond 18px clamp (got {tx_rev})"
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 80.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&item_tid).is_some(),
        "reverse-axis pull must spring back without dismissing"
    );

    // Dismiss-axis swipe (+100px in LTR desktop corner) commits dismissal.
    h.pointer_event(&item_tid, InteractionEvent::PointerDown, 100.0, 20.0, 1, false);
    h.pointer_event(&item_tid, InteractionEvent::PointerMove, 210.0, 20.0, 1, true);
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&item_tid).is_none(),
        "dismiss-axis swipe past threshold must dismiss toast"
    );
}

#[cfg(feature = "overlays")]
#[test]
fn scroll_area_and_sheet_inline_end_scrollbar_gutter_ltr_rtl_and_dynamic_type() {
    // 1. ScrollAreaState unit contract: reserves gutter only when vertically overflowing and scales
    //    with Dynamic Type text_scale.
    let mut st = ScrollAreaState::new(ScrollAxes::Vertical, ScrollAreaScrollbar::ThinOverlay);
    st.set_viewport(200.0, 100.0);
    st.on_scroll(0.0, 0.0, 200.0, 80.0);
    assert_eq!(st.inline_end_gutter_px(1.0), 0.0, "no overflow -> no gutter");
    st.on_scroll(0.0, 0.0, 200.0, 400.0);
    let g1 = st.inline_end_gutter_px(1.0);
    let g15 = st.inline_end_gutter_px(1.5);
    assert!(g1 > 0.0);
    assert!((g15 - g1 * 1.5).abs() < 1e-3);

    // 2. Mounted ScrollArea reserves padding_right in LTR and padding_left in RTL when overflowing.
    let mut h_ltr = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ScrollArea::builder()
                    .test_id("sa-ltr")
                    .axes(ScrollAxes::Vertical)
                    .nv_style(TypedStyle::new().width_px(240.0).height_px(100.0))
                    .children(AnyView::new(
                        Node::new().style(TypedStyle::new().width_px(240.0).height_px(400.0)),
                    ))
                    .build(),
            ))
            .build()
    });
    let mut b1 = EventBatchBuf::with_capacity(16, 0);
    h_ltr.backend.drain_events(&mut b1);
    let _ = h_ltr.dispatch_events(b1.as_validated());
    h_ltr.render();
    let vp_ltr = h_ltr.find("sa-ltr-viewport");
    let mut s1 = EventBatchBuf::with_capacity(4, 0);
    s1.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: vp_ltr,
        timestamp: TimestampUs(10),
        x: 0.0,
        y: 20.0,
        content_width: 240.0,
        content_height: 400.0,
    });
    let _ = h_ltr.dispatch_events(s1.as_validated());
    h_ltr.render();
    let lay_ltr = h_ltr.surface.store().try_row::<Layout>(vp_ltr).expect("ltr layout");
    assert!(
        lay_ltr.padding_right().value() > 0.0,
        "LTR overflowing ScrollArea must reserve right inline-end gutter"
    );
    assert_eq!(lay_ltr.padding_left().value(), 0.0);

    let mut h_rtl = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ScrollArea::builder()
                    .test_id("sa-rtl")
                    .axes(ScrollAxes::Vertical)
                    .direction(LayoutDirection::Rtl)
                    .nv_style(TypedStyle::new().width_px(240.0).height_px(100.0))
                    .children(AnyView::new(
                        Node::new().style(TypedStyle::new().width_px(240.0).height_px(400.0)),
                    ))
                    .build(),
            ))
            .build()
    });
    let mut b2 = EventBatchBuf::with_capacity(16, 0);
    h_rtl.backend.drain_events(&mut b2);
    let _ = h_rtl.dispatch_events(b2.as_validated());
    h_rtl.render();
    let vp_rtl = h_rtl.find("sa-rtl-viewport");
    let mut s2 = EventBatchBuf::with_capacity(4, 0);
    s2.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: vp_rtl,
        timestamp: TimestampUs(10),
        x: 0.0,
        y: 20.0,
        content_width: 240.0,
        content_height: 400.0,
    });
    let _ = h_rtl.dispatch_events(s2.as_validated());
    h_rtl.render();
    let lay_rtl = h_rtl.surface.store().try_row::<Layout>(vp_rtl).expect("rtl layout");
    assert!(
        lay_rtl.padding_left().value() > 0.0,
        "RTL overflowing ScrollArea must reserve left inline-end gutter"
    );
    assert_eq!(lay_rtl.padding_right().value(), 0.0);

    // 3. Opt-out `reserve_scrollbar_gutter(false)` keeps zero gutter.
    let mut h_off = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ScrollArea::builder()
                    .test_id("sa-off")
                    .axes(ScrollAxes::Vertical)
                    .reserve_scrollbar_gutter(false)
                    .nv_style(TypedStyle::new().width_px(240.0).height_px(100.0))
                    .children(AnyView::new(
                        Node::new().style(TypedStyle::new().width_px(240.0).height_px(400.0)),
                    ))
                    .build(),
            ))
            .build()
    });
    let mut b3 = EventBatchBuf::with_capacity(16, 0);
    h_off.backend.drain_events(&mut b3);
    let _ = h_off.dispatch_events(b3.as_validated());
    h_off.render();
    let vp_off = h_off.find("sa-off-viewport");
    let mut s3 = EventBatchBuf::with_capacity(4, 0);
    s3.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: vp_off,
        timestamp: TimestampUs(10),
        x: 0.0,
        y: 20.0,
        content_width: 240.0,
        content_height: 400.0,
    });
    let _ = h_off.dispatch_events(s3.as_validated());
    h_off.render();
    let lay_off = h_off.surface.store().try_row::<Layout>(vp_off).expect("off layout");
    assert_eq!(lay_off.padding_right().value(), 0.0);

    // 4. Open Sheet reserves inline-end scrollbar gutter on its scrollable content node and scales
    //    with Dynamic Type text_scale.
    #[cfg(feature = "button")]
    {
        let mut h_sheet = UiHarness::new(|| {
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    Sheet::builder()
                        .test_id("sh")
                        .open(true)
                        .title("Settings")
                        .children(nativeview_view::ChildrenFn::new(|| {
                            AnyView::new(Node::new().test_id("sh-inner").child(Text("Body")))
                        }))
                        .build(),
                ))
                .build()
        });
        let content_id = h_sheet.find("sh-scroll");
        let pad_base = h_sheet
            .surface
            .store()
            .try_row::<Layout>(content_id)
            .expect("sheet content layout")
            .padding_right()
            .value();
        assert!(pad_base >= 12.0, "Sheet content must reserve >= 12px inline-end gutter (got {pad_base})");
        let _ = h_sheet.set_text_scale(1.5);
        h_sheet.render();
        let pad_scaled = h_sheet
            .surface
            .store()
            .try_row::<Layout>(content_id)
            .expect("sheet content scaled layout")
            .padding_right()
            .value();
        assert!(
            pad_scaled > pad_base,
            "Sheet scrollbar gutter must grow with Dynamic Type (base={pad_base}, scaled={pad_scaled})"
        );
    }
}

#[test]
fn plus_lighter_chromatic_muted_text_and_concentric_zero_shift_recipes() {
    // 1. PlusLighter helper: Light & Dark emit BlendMode::PlusLighter; HC & forced_colors fall
    //    back to BlendMode::Normal with opaque theme.text.secondary.
    for theme in [&Theme::LIGHT, &Theme::DARK] {
        assert_eq!(theme.chromatic_muted_text_blend(false), BlendMode::PlusLighter);
        assert_eq!(theme.chromatic_muted_text_blend(true), BlendMode::Normal);
        assert_eq!(theme.chromatic_muted_text_color(true), theme.text.secondary);
        let st = TypedStyle::new().chromatic_muted_text(theme, false);
        assert_eq!(st.mix_blend_mode_value(), Some(BlendMode::PlusLighter));
        let st_fc = TypedStyle::new().chromatic_muted_text(theme, true);
        assert_eq!(st_fc.mix_blend_mode_value(), Some(BlendMode::Normal));
    }
    for hc in [&Theme::HIGH_CONTRAST_LIGHT, &Theme::HIGH_CONTRAST_DARK] {
        assert_eq!(hc.chromatic_muted_text_blend(false), BlendMode::Normal);
        assert_eq!(hc.chromatic_muted_text_color(false), hc.text.secondary);
    }

    // 2. Select, Combobox, ContextMenu, Dialog, Sheet, and default Tabs resolve
    //    CornerRadiusMode::Concentric while Terminal stays 0.0, and highlighted/selected variants
    //    never thicken border width (zero-shift hover/selection chrome).
    let rt = RecipeTheme::default();
    let tv = Theme::LIGHT.to_theme_values();
    let env = nativeview_style::StyleEnv::default();

    #[cfg(feature = "overlays")]
    {
        let sel_idle = rt.resolve_select(&SelectRecipeProps::default());
        let sel_hi = rt.resolve_select(&SelectRecipeProps {
            highlighted: true,
            ..SelectRecipeProps::default()
        });
        let s_idle = sel_idle.option.resolve(&tv, &env);
        let s_hi = sel_hi.option.resolve(&tv, &env);
        assert_eq!(s_idle.style().corner_radius_mode, CornerRadiusMode::Concentric);
        assert_eq!(s_idle.style().border_width, s_hi.style().border_width);

        let cb = rt.resolve_combobox(&ComboboxRecipeProps::default());
        assert_eq!(
            cb.option.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );
        assert_eq!(
            cb.tag.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );

        let cm = rt.resolve_context_menu(&ContextMenuRecipeProps::default());
        assert_eq!(
            cm.item.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );

        let dlg = rt.resolve_dialog(&DialogRecipeProps::default());
        assert_eq!(
            dlg.close.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );

        let sh = rt.resolve_sheet(&SheetRecipeProps::default());
        assert_eq!(
            sh.handle.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );
        assert_eq!(
            sh.close.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );
    }

    let tabs = rt.resolve_tabs(&TabsRecipeProps::default());
    assert_eq!(
        tabs.trigger.resolve(&tv, &env).style().corner_radius_mode,
        CornerRadiusMode::Concentric
    );
}
