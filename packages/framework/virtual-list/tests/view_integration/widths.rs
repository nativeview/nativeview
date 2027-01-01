//! Sizes of rows belong to the width they were measured in.

use super::*;

/// Another width makes every measured size void, and a row that is as large as before reports nothing by itself. A border
/// is such another width too: hosts can tell what is inside it after they told of the rows.
#[test]
fn rows_are_measured_for_the_width_they_have() {
    for border in [0.0, 4.0] {
        let slots = Rc::new(Cell::new(None));
        let out = Rc::clone(&slots);
        let mut h = Harness::new(400.0, 240.0, move || {
            let width = LocalSignal::new(400.0f32);
            let ctrl = VirtualListController::new(VirtualListControllerConfig {
                item_count: 10,
                item_size_estimate: 48.0,
                ..VirtualListControllerConfig::default()
            });
            out.set(Some((ctrl, width)));
            let list = VirtualList::builder()
                .controller(ctrl)
                .nv_style(move || Some(TypedStyle::new().border(border, nativeview_abi::ColorRgba::BLACK)))
                .render_item(|_| {
                    Node::new().style(|| TypedStyle::new().width_px(100.0).height_px(90.0)).into_any_view()
                })
                .build();
            Node::new().style(move || TypedStyle::new().width_px(width.get()).height_px(240.0)).child(list)
        });
        let (ctrl, width) = slots.get().expect("made");
        for px in [400.0, 300.0, 350.0] {
            h.surface.in_root_scope(|| width.set(px));
            h.render();
            h.pump_layout(6);
            let sizes = h.surface.in_root_scope(|| [0, 1].map(|i| (ctrl.is_item_measured(i), ctrl.item_size(i))));
            assert_eq!(sizes, [(true, 90.0); 2], "border {border}, width {px}");
        }
    }
}
