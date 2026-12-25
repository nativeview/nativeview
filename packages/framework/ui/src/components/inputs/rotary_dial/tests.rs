use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NodeId, SurfaceId,
    TimestampUs,
};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, PointerCaptureMode, TouchAction};
use nativeview_view::ReactiveSurface;

use super::*;
use crate::theme::{Theme, ThemeProvider};

fn find_by_role(store: &nativeview_store::NodeStore, role: AriaRole) -> Option<NodeId> {
    store.live_nodes().find(|&n| {
        store
            .try_row::<Accessibility>(n)
            .is_some_and(|a| a.role() == Some(role))
    })
}

#[test]
fn styled_rotary_dial_renders_aria_slider_svg_and_handles_keys() {
    let observed = std::rc::Rc::new(std::cell::Cell::new(40.0_f64));
    let obs_cb = std::rc::Rc::clone(&observed);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let val = LocalSignal::new(40.0_f64);
        let obs_cb = std::rc::Rc::clone(&obs_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                RotaryDial::builder()
                    .value(move || Some(val.get()))
                    .min(0.0)
                    .max(100.0)
                    .step(5.0)
                    .detent_count(Some(20))
                    .variant(RotaryDialVariant::Glass)
                    .label("Savings Dial")
                    .subtitle("£ target")
                    .value_text(move || Some(Cow::Owned(format!("£{:.0}", val.get()))))
                    .test_id("savings-dial")
                    .on_change(move |v| {
                        obs_cb.set(v);
                        val.set(v);
                    })
                    .build(),
            ))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let slider_node = find_by_role(surface.store(), AriaRole::Slider).expect("role=slider node");
    let a11y = surface
        .store()
        .try_row::<Accessibility>(slider_node)
        .expect("a11y");
    assert_eq!(a11y.value_min(), Some(0.0));
    assert_eq!(a11y.value_max(), Some(100.0));
    assert_eq!(a11y.value_now(), Some(40.0));
    assert_eq!(a11y.value_text(), "£40");

    let inter = surface
        .store()
        .try_row::<Interaction>(slider_node)
        .expect("interaction");
    assert_eq!(inter.touch_action(), TouchAction::NONE);
    assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);

    // ArrowUp increments by step (40 -> 45).
    let mut b = EventBatchBuf::with_capacity(2, 128);
    b.push_key(
        InteractionEvent::KeyDown,
        KeyEventInput {
            surface: SurfaceId::ROOT,
            node: slider_node,
            timestamp: TimestampUs(10_000),
            key: "ArrowUp",
            code: "ArrowUp",
            flags: EventFlags::EMPTY,
            key_code: 0,
        },
    );
    let _ = surface.dispatch_events(b.as_validated());
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(observed.get(), 45.0);

    let a11y2 = surface
        .store()
        .try_row::<Accessibility>(slider_node)
        .expect("a11y");
    assert_eq!(a11y2.value_now(), Some(45.0));
    assert_eq!(a11y2.value_text(), "£45");

    #[cfg(feature = "svg")]
    {
        use nativeview_store::NvTable;
        use nativeview_svg::{Svg, SvgPicture};
        use nativeview_tables::tables::DebugId;
        let children = surface.store().children(slider_node);
        let slot_of = |id: NodeId| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .map(|d| d.slot().to_owned())
                .unwrap_or_default()
        };
        let track = children
            .iter()
            .copied()
            .find(|&n| slot_of(n) == "rotary-dial-track")
            .expect("rotary-dial-track layer");
        let fill = children
            .iter()
            .copied()
            .find(|&n| slot_of(n) == "rotary-dial-fill")
            .expect("rotary-dial-fill layer");

        // Independent memos: changing the dial value must NOT dirty rotary-dial-track's Svg::PICTURE.
        let svg_changes = surface.last_changes().table(Svg::slot()).expect("fill svg changed");
        let track_dirty = svg_changes.iter().any(|(id, words)| id == track && (words & (1u32 << Svg::PICTURE.word())) != 0);
        let fill_dirty = svg_changes.iter().any(|(id, words)| id == fill && (words & (1u32 << Svg::PICTURE.word())) != 0);
        assert!(!track_dirty, "rotary-dial-track Svg::PICTURE must stay clean while dragging/stepping");
        assert!(fill_dirty, "rotary-dial-fill Svg::PICTURE must update when value changes");

        let track_row = surface.store().try_row::<Svg>(track).expect("track svg");
        let fill_row = surface.store().try_row::<Svg>(fill).expect("fill svg");
        let track_pic = surface
            .store()
            .resource::<SvgPicture>(track_row.picture())
            .expect("track picture");
        let fill_pic = surface
            .store()
            .resource::<SvgPicture>(fill_row.picture())
            .expect("fill picture");
        assert_eq!(track_pic.shapes().count(), 2, "static rail arc + all ticks");
        assert_eq!(fill_pic.shapes().count(), 3, "active ticks + active fill arc + needle");
    }
}

#[cfg(feature = "svg")]
#[test]
fn rotary_dial_high_contrast_uses_thin_rail_short_ticks_and_slot_free_web_svg() {
    use nativeview_backend_web::WebBackend;
    use nativeview_interop::traits::HighContrast;
    use nativeview_svg::{Paint, Svg, SvgPicture};
    use nativeview_svg_web::SvgWebSystem;
    use nativeview_tables::tables::DebugId;
    use nativeview_view::TraitValueScope;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        TraitValueScope::<HighContrast, _>::new(
            true,
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    RotaryDial::builder()
                        .default_value(50.0)
                        .min(0.0)
                        .max(100.0)
                        .detent_count(Some(12))
                        .track_width_px(12.0)
                        .show_ticks(Some(true))
                        .show_needle(true)
                        .label("Volume")
                        .build(),
                ))
                .build(),
        )
    });
    let _ = surface.reconcile(FrameId(1));

    let slider_node = find_by_role(surface.store(), AriaRole::Slider).expect("role=slider");
    let slot_of = |id: NodeId| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .map(|d| d.slot().to_owned())
            .unwrap_or_default()
    };
    let track = surface.store().children(slider_node).iter().copied().find(|&n| slot_of(n) == "rotary-dial-track").unwrap();
    let fill = surface.store().children(slider_node).iter().copied().find(|&n| slot_of(n) == "rotary-dial-fill").unwrap();

    let track_row = surface.store().try_row::<Svg>(track).unwrap();
    let fill_row = surface.store().try_row::<Svg>(fill).unwrap();
    assert!(track_row.tint().is_some() && fill_row.tint().is_some());

    let track_pic = surface.store().resource::<SvgPicture>(track_row.picture()).unwrap();
    let fill_pic = surface.store().resource::<SvgPicture>(fill_row.picture()).unwrap();
    let rail_arc = track_pic.shapes().next().unwrap();
    let fill_arc = fill_pic.shapes().nth(1).unwrap();
    assert_eq!(rail_arc.stroke_width(), 3.0, "thin rail (12 * 0.25 = 3.0)");
    assert_eq!(fill_arc.stroke_width(), 12.0, "full-weight active fill");
    assert_eq!(rail_arc.stroke(), Some(Paint::CURRENT_COLOR));
    assert_eq!(fill_arc.stroke(), Some(Paint::CURRENT_COLOR));

    let mut web = WebBackend::new();
    web.register_table_system(SvgWebSystem);
    let ssr = web.render_ssr(surface.store());
    assert!(ssr.html.contains("stroke=\"var(--nv-svg-tint,currentColor)\""), "{}", ssr.html);
    assert!(ssr.html.contains("stroke-width=\"3\""), "{}", ssr.html);
    assert!(ssr.html.contains("stroke-width=\"12\""), "{}", ssr.html);
    assert!(
        ssr.style_css.contains("@media (forced-colors:active){svg.nv{--nv-svg-tint:currentColor!important}}"),
        "{}",
        ssr.style_css
    );
    assert!(!ssr.style_css.contains("data-slot"), "{}", ssr.style_css);
}
