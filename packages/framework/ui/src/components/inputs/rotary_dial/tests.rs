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
        assert!(track_pic.shapes().count() >= 1, "track arc + inactive ticks");
        assert!(fill_pic.shapes().count() >= 2, "active fill arc + active ticks + needle");
    }
}
