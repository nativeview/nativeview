//! Room for the scrollbar at the inline end of `ScrollArea` and `Sheet`.

use nativeview_abi::{EventBatchBuf, ScrollEventInput, SurfaceId};
use nativeview_engine::StoreBackend;
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{Layout, ScrollAxes};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node};

use super::super::send;
use crate::common::UiHarness;

/// The left and right padding of a node.
fn inline_padding(h: &UiHarness, test_id: &str) -> (f32, f32) {
    let row = h.surface.store().try_row::<Layout>(h.find(test_id));
    let row = row.expect("layout row");
    (row.padding_left().value(), row.padding_right().value())
}

/// Reports `content_height` for a scroller that is 100 high.
fn report_content(h: &mut UiHarness, test_id: &str, content_height: f32) {
    let node = h.find(test_id);
    send(h, |batch, [resized, scrolled]| {
        batch.push_resize(SurfaceId::ROOT, node, resized, 240.0, 100.0);
        batch.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: scrolled,
            x: 0.0,
            y: 0.0,
            content_width: 240.0,
            content_height,
        });
    });
}

#[test]
fn scroll_area_state_reserves_a_scaled_gutter_only_when_content_overflows() {
    let mut st = ScrollAreaState::new(ScrollAxes::Vertical, ScrollAreaScrollbar::ThinOverlay);
    st.set_viewport(200.0, 100.0);
    st.on_scroll(0.0, 0.0, 200.0, 80.0);
    assert_eq!(
        st.inline_end_gutter_px(1.0),
        0.0,
        "no overflow -> no gutter"
    );
    st.on_scroll(0.0, 0.0, 200.0, 400.0);
    let base = st.inline_end_gutter_px(1.0);
    assert!(base > 0.0);
    assert!((st.inline_end_gutter_px(1.5) - base * 1.5).abs() < 1e-3);
}

#[test]
fn scroll_area_pads_its_inline_end_unless_the_caller_opts_out() {
    let scroll_area = |direction: LayoutDirection, reserves: bool| {
        let mut h = UiHarness::new(move || {
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    ScrollArea::builder()
                        .test_id("sa")
                        .axes(ScrollAxes::Vertical)
                        .direction(direction)
                        .reserve_scrollbar_gutter(reserves)
                        .nv_style(TypedStyle::new().width_px(240.0).height_px(100.0))
                        .children(AnyView::new(
                            Node::new().style(TypedStyle::new().width_px(240.0).height_px(400.0)),
                        ))
                        .build(),
                ))
                .build()
        });
        let mut initial = EventBatchBuf::with_capacity(16, 0);
        h.backend.drain_events(&mut initial);
        let _ = h.dispatch_events(initial.as_validated());
        h.render();
        report_content(&mut h, "sa-viewport", 400.0);
        inline_padding(&h, "sa-viewport")
    };
    let (left, right) = scroll_area(LayoutDirection::Ltr, true);
    assert!(
        left == 0.0 && right > 0.0,
        "LTR reserves the right: {left} {right}"
    );
    assert_eq!(scroll_area(LayoutDirection::Rtl, true), (right, 0.0));
    assert_eq!(scroll_area(LayoutDirection::Ltr, false), (0.0, 0.0));
}

#[cfg(feature = "button")]
fn sheet(direction: LayoutDirection) -> UiHarness {
    UiHarness::new(move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Sheet::builder()
                    .test_id("sh")
                    .open(true)
                    .title("Settings")
                    .direction(direction)
                    .slots(nativeview_ui::recipes::SheetSlots {
                        content: nativeview_style::tw!("px-6"),
                        ..Default::default()
                    })
                    .children(nativeview_view::ChildrenFn::new(|| {
                        AnyView::new(Node::new().test_id("sh-body"))
                    }))
                    .build(),
            ))
            .build()
    })
}

/// The gutter comes on top of the padding the caller set, on the inline end, and only while there
/// is something to scroll.
#[cfg(feature = "button")]
#[test]
fn an_overflowing_sheet_adds_the_gutter_to_the_padding_of_the_caller() {
    for direction in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        let by_side = |start: f32, end: f32| match direction {
            LayoutDirection::Rtl => (end, start),
            _ => (start, end),
        };
        let mut h = sheet(direction);
        let (own, _) = inline_padding(&h, "sh-scroll");
        assert!(own >= 24.0, "px-6 stays: {own}");
        assert_eq!(inline_padding(&h, "sh-scroll"), (own, own));
        report_content(&mut h, "sh-scroll", 100.0);
        assert_eq!(
            inline_padding(&h, "sh-scroll"),
            (own, own),
            "nothing to scroll"
        );

        report_content(&mut h, "sh-scroll", 800.0);
        let gutter = nativeview_ui::sheet_scrollbar_gutter_px(true, 1.0);
        assert_eq!(inline_padding(&h, "sh-scroll"), by_side(own, own + gutter));

        report_content(&mut h, "sh-scroll", 80.0);
        assert_eq!(
            inline_padding(&h, "sh-scroll"),
            (own, own),
            "the content got shorter"
        );

        report_content(&mut h, "sh-scroll", 800.0);
        let _ = h.set_text_scale(1.5);
        h.render();
        let (left, right) = inline_padding(&h, "sh-scroll");
        let (start, end) = by_side(left, right);
        let scaled = nativeview_ui::sheet_scrollbar_gutter_px(true, 1.5);
        assert!(scaled > gutter);
        assert_eq!(end - start, scaled, "the gutter grows with the text");
    }
}

/// Content that fills the sheet (`flex-1 min-h-0`, a list that scrolls itself) needs the height of
/// the sheet, so no node may stand between them.
#[cfg(feature = "button")]
#[test]
fn the_body_of_a_sheet_is_a_direct_child_of_its_content() {
    let h = sheet(LayoutDirection::Ltr);
    assert_eq!(h.children_of(h.find("sh-scroll")), [h.find("sh-body")]);
}
