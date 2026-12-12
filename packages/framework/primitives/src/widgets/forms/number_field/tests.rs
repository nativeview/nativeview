//! Headless integration tests for [`super`] (`number_field`).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_tables::TestIdExt;
use nativeview_text_input::{InputKind, InputMode, TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_view::{AnyView, ReactiveSurface, Text};

use crate::presentation::{PresentationMode, PresentationPolicy};

use super::*;

#[test]
fn number_field_clamps_and_snaps_to_step_grid() {
    let cfg = NumberFieldConfig {
        min: 0.0,
        max: 10.0,
        step: 0.5,
        large_step: 2.0,
        precision: 1,
    };
    assert_eq!(cfg.clamp_snap(-5.0), 0.0);
    assert_eq!(cfg.clamp_snap(15.0), 10.0);
    assert_eq!(cfg.clamp_snap(2.74), 2.5);
    assert_eq!(cfg.clamp_snap(2.76), 3.0);
    assert_eq!(cfg.format(3.0), "3.0");
}

#[test]
fn number_field_editable_input_aria_and_scrub_drag_in_headless() {
    let latest = Rc::new(Cell::new(0.0f64));
    let latest_cb = Rc::clone(&latest);
    let pres_seen = Rc::new(Cell::new(PresentationMode::Custom));
    let pres_cap = Rc::clone(&pres_seen);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let l = Rc::clone(&latest_cb);
        let p = Rc::clone(&pres_cap);
        Root::builder()
            .test_id("nf")
            .default_value(4.0)
            .min(0.0)
            .max(20.0)
            .step(0.5)
            .precision(1)
            .presentation(PresentationPolicy::NATIVE)
            .on_value_change(move |v| l.set(v))
            .children(AnyView::new(nativeview_view::LazyChildren(move || {
                p.set(use_number_field_presentation());
                (
                    ScrubArea::builder()
                        .test_id("nf-scrub")
                        .pixels_per_step(5.0)
                        .children(AnyView::new(Text("Amount")))
                        .build(),
                    Input::builder().test_id("nf-in").build(),
                    Increment::builder()
                        .test_id("nf-inc")
                        .children(AnyView::new(Text("+")))
                        .build(),
                )
            })))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    assert_eq!(pres_seen.get(), PresentationMode::Native);

    let input_node = surface.store().get_by_test_id("nf-in").unwrap();
    let ti = surface.store().try_row::<TextInputTable>(input_node).unwrap();
    assert_eq!(ti.value(), "4.0");
    assert_eq!(ti.input_kind(), InputKind::Number);
    assert_eq!(ti.input_mode(), InputMode::Decimal);

    let a11y = surface.store().try_row::<Accessibility>(input_node).unwrap();
    assert_eq!(a11y.role(), Some(AriaRole::TextBox));
    assert_eq!(a11y.value_now(), Some(4.0));
    assert_eq!(a11y.value_min(), Some(0.0));
    assert_eq!(a11y.value_max(), Some(20.0));
    assert_eq!(a11y.value_text(), "4.0");

    // Typing a valid edit updates live value; Enter formats & commits cleanly.
    let mut batch = EventBatchBuf::new();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(1), "12.4");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(latest.get(), 12.5);

    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(2), "Enter"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(
        surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
        "12.5"
    );

    // Invalid text draft reverts to formatted value on Blur.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(3), "abc");
    batch.push_blur(SurfaceId::ROOT, input_node, TimestampUs(4));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(
        surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
        "12.5"
    );

    // Pointer scrub drag: +20px at 5px/step = +4 steps = +2.0 -> 14.5.
    let scrub_node = surface.store().get_by_test_id("nf-scrub").unwrap();
    let ptr = |ev: InteractionEvent, ts: u64, x: f32, buttons: u16| PointerEventInput {
        surface: SurfaceId::ROOT,
        node: scrub_node,
        timestamp: TimestampUs(ts),
        event: ev,
        x,
        y: 10.0,
        pointer_id: 1,
        buttons,
        pointer_type: 0,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    };
    batch.clear();
    batch.push_pointer(ptr(InteractionEvent::PointerDown, 5, 100.0, 1));
    batch.push_pointer(ptr(InteractionEvent::PointerMove, 6, 120.0, 1));
    batch.push_pointer(ptr(InteractionEvent::PointerUp, 7, 120.0, 0));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(latest.get(), 14.5);
    assert_eq!(
        surface.store().try_row::<Accessibility>(input_node).unwrap().value_now(),
        Some(14.5)
    );
}
