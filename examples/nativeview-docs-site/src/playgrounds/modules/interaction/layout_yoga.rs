//! `module-layout-yoga`: inspect `YogaLayoutEngine::is_available()`, populate a `NodeStore`
//! `Layout` table, and compute flexbox `LayoutRect` geometry (using `YogaLayoutEngine` when C++20
//! Yoga is linked, or solving the 3-box row directly from the `NodeStore` `Layout` table in stub
//! and Web/WASM builds).

use nativeview_docs::{DemoPanel, demo_choice};


// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::Viewport;
use nativeview_layout::{LayoutRect, StoreLayoutEngine};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AlignItems, AriaLive, AriaTriState, FlexDirection, FlexWrap, JustifyContent, Layout,
};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, IconTileTone, use_theme};
use nativeview_view::{AnyView, AriaProps, View, component, view};

const BOX_W: f32 = 280.0;
const BOX_H: f32 = 128.0;
const PAD: f32 = 10.0;
const GAP: f32 = 8.0;

fn compute_boxes(justify: JustifyContent, grow_middle: bool) -> [LayoutRect; 3] {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(BOX_W))
            .height(Length::points(BOX_H))
            .flex_direction(FlexDirection::Row)
            .justify_content(justify)
            .align_items(AlignItems::Center)
            .column_gap(Length::points(GAP))
            .padding_top(Length::points(PAD))
            .padding_right(Length::points(PAD))
            .padding_bottom(Length::points(PAD))
            .padding_left(Length::points(PAD));
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.edit::<Layout>(a).width(Length::points(56.0)).height(Length::points(48.0));
        tx.edit::<Layout>(b)
            .width(Length::points(56.0))
            .height(Length::points(64.0))
            .flex_grow(if grow_middle { 1.0 } else { 0.0 });
        tx.edit::<Layout>(c).width(Length::points(56.0)).height(Length::points(48.0));
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.commit_into(&mut changes);
        [a, b, c]
    };
    if let Ok(mut yoga) = YogaLayoutEngine::new() {
        yoga.sync_changes(&store, &changes);
        yoga.compute_layout(
            &store,
            NodeId::ROOT,
            Viewport { width: BOX_W, height: BOX_H, scale_factor: 1.0 },
        );
        return [
            yoga.layout_of(ids[0]).unwrap_or_default(),
            yoga.layout_of(ids[1]).unwrap_or_default(),
            yoga.layout_of(ids[2]).unwrap_or_default(),
        ];
    }
    // Web / stub fallback: compute the same Flexbox row directly.
    let inner_w = BOX_W - 2.0 * PAD;
    let inner_h = BOX_H - 2.0 * PAD;
    let base_w = 56.0_f32;
    let heights = [48.0_f32, 64.0_f32, 48.0_f32];
    let total_gaps = GAP * 2.0;
    let mid_w = if grow_middle { (inner_w - 2.0 * base_w - total_gaps).max(base_w) } else { base_w };
    let widths = [base_w, mid_w, base_w];
    let used = widths[0] + widths[1] + widths[2] + total_gaps;
    let free = (inner_w - used).max(0.0);
    let (start_x, extra_gap) = match justify {
        JustifyContent::Center => (PAD + free * 0.5, 0.0),
        JustifyContent::SpaceBetween => (PAD, free * 0.5),
        _ => (PAD, 0.0),
    };
    let mut x = start_x;
    let mut out = [LayoutRect::default(); 3];
    for i in 0..3 {
        let y = PAD + (inner_h - heights[i]) * 0.5;
        out[i] = LayoutRect { x, y, width: widths[i], height: heights[i] };
        x += widths[i] + GAP + extra_gap;
    }
    out
}

#[component]
pub fn FlexboxLayoutInspector(justify: LocalSignal<JustifyContent>) -> impl View {
    let grow_middle = LocalSignal::new(false);
    let show_native_yoga = !cfg!(feature = "web") && YogaLayoutEngine::is_available();
    let rects = Memo::new(move || compute_boxes(justify.get(), grow_middle.get()));

    let boxes: Vec<AnyView> = [IconTileTone::Blue, IconTileTone::Green, IconTileTone::Purple]
        .into_iter()
        .enumerate()
        .map(|(i, tone)| {
            AnyView::new(view! {
                Node(
                    test_id: format!("yoga-box-{i}"),
                    style: move || {
                        let r = rects.get()[i];
                        let palette = tone.palette(&use_theme());
                        TypedStyle::col()
                            .position_absolute()
                            .inset_left_px(r.x)
                            .inset_top_px(r.y)
                            .width_px(r.width)
                            .height_px(r.height)
                            .radius(8.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .background(palette.bg_bottom)
                            .border(1.0, palette.border)
                    },
                ) {
                    Text(
                        move || {
                            let r = rects.get()[i];
                            format!("{:.0}×{:.0}", r.width, r.height)
                        },
                        style: move || TypedStyle::new()
                            .font_size(11.5)
                            .font_weight(600)
                            .tabular_nums()
                            .color(use_theme().text.primary),
                    )
                }
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::col().width_px(BOX_W + 2.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                style: move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .radius(12.0)
                        .overflow_clip()
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(
                    test_id: "yoga-canvas",
                    style: TypedStyle::new()
                        .position_relative()
                        .width_px(BOX_W)
                        .max_width_pct(100.0)
                        .height_px(BOX_H)
                        .overflow_clip(),
                ) {
                    {boxes}
                }
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: "Middle flex_grow(1)",
                    test_id: "yoga-grow",
                    aria_pressed: move || Some(AriaTriState::from(grow_middle.get())),
                    size: ButtonSize::Sm,
                    variant: move || if grow_middle.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| grow_middle.set(!grow_middle.peek()),
                )
                Text(
                    if show_native_yoga { "Yoga C++20" } else { "Browser preview (Yoga links natively)" },
                    test_id: "yoga-engine",
                    style: move || TypedStyle::new().font_size(11.5).color(use_theme().status.accent.text),
                )
            }
            Text(
                move || {
                    let boxes = rects.get();
                    format!(
                        "x=[{:.0}, {:.0}, {:.0}] · middle w={:.0}px",
                        boxes[0].x, boxes[1].x, boxes[2].x, boxes[1].width
                    )
                },
                test_id: "yoga-readout",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new().font_size(12.0).tabular_nums().color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const JUSTIFY_MODES: [(JustifyContent, &str, &str); 3] = [
    (JustifyContent::FlexStart, "start", "Start"),
    (JustifyContent::Center, "center", "Center"),
    (JustifyContent::SpaceBetween, "between", "Space between"),
];

/// The file whose region `demo` the page shows.
pub(super) const FILE: &str = file!();

#[component]
pub fn ModuleLayoutYogaDemo() -> impl View {
    let justify = LocalSignal::new(JustifyContent::SpaceBetween);
    DemoPanel::new("pg-mod-layout-yoga-root")
        .control(demo_choice(
            "pg-mod-layout-yoga-justify",
            "Justify",
            &JUSTIFY_MODES,
            move || justify.get(),
            move |j| justify.set(j),
        ))
        .demo(FlexboxLayoutInspector::new(justify))
        .build()
}
