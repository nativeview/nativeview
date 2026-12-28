//! Variant, secondary-axis, and pseudo-state preview section builders for the Component Page UI.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    ComponentPageSurroundings, PSEUDO_ACTIVE, PSEUDO_DISABLED, PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE,
    PSEUDO_HOVER,
};
use nativeview_reactive::ReadSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Overflow};

use super::super::capture::{CapturedAxis, CapturedComponentUse};
use super::cells::{ForcedPseudoCell, GuardedMount};
use super::theme::PageChrome;
use super::ui::MONO_FONT;
use crate::control::Show;
use crate::node::{Node, Text};
use crate::view::AnyView;

const PSEUDO_CASES: [(&str, &str, u8); 5] = [
    ("nv-comp-page-pseudo-default", "Default", 0),
    ("nv-comp-page-pseudo-hover", "Hover", PSEUDO_HOVER),
    ("nv-comp-page-pseudo-active", "Active", PSEUDO_ACTIVE),
    (
        "nv-comp-page-pseudo-focus",
        "Focus",
        PSEUDO_FOCUS | PSEUDO_FOCUS_VISIBLE,
    ),
    ("nv-comp-page-pseudo-disabled", "Disabled", PSEUDO_DISABLED),
];

pub(super) fn choose_primary_axis_index(axes: &[CapturedAxis]) -> Option<usize> {
    axes.iter()
        .position(|a| !a.is_bool && a.prop_name == "variant")
        .or_else(|| {
            axes.iter()
                .position(|a| !a.is_bool && a.prop_name == "look")
        })
        .or_else(|| axes.iter().position(|a| !a.is_bool))
        .or_else(|| (!axes.is_empty()).then_some(0))
}

pub(super) fn build_variants_section<P: Fn() -> PageChrome + Copy + 'static>(
    captured: &CapturedComponentUse,
    factory: &Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
    primary_idx: Option<usize>,
    surr: ReadSignal<ComponentPageSurroundings>,
    pal: P,
) -> AnyView {
    let mut cards = Vec::new();
    let title = match primary_idx {
        Some(idx) => {
            let axis = &captured.axes[idx];
            for (case_idx, &case_name) in axis.cases.iter().enumerate() {
                let axis_sel = axis.clone();
                let preview = GuardedMount::new(surr, {
                    let f = Rc::clone(factory);
                    let prop_index = axis.prop_index.as_usize();
                    move || (f)(&[(prop_index, case_idx)])
                });
                cards.push(build_instance_card(
                    format!("nv-comp-page-variant-{case_name}"),
                    case_name.to_owned(),
                    Rc::new(move || axis_sel.active_case() == Some(case_idx)),
                    AnyView::passed_on(preview),
                    pal,
                ));
            }
            format!("Variants ({})", axis.prop_name)
        }
        None => {
            let preview = GuardedMount::new(surr, {
                let f = Rc::clone(factory);
                move || (f)(&[])
            });
            cards.push(build_instance_card(
                "nv-comp-page-variant-Default".to_owned(),
                "Default".to_owned(),
                Rc::new(|| true),
                AnyView::passed_on(preview),
                pal,
            ));
            "Default".to_owned()
        }
    };

    section_block("nv-comp-page-variants", title, cards, pal)
}

pub(super) fn build_secondary_axis_row<P: Fn() -> PageChrome + Copy + 'static>(
    axis: &CapturedAxis,
    factory: &Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
    surr: ReadSignal<ComponentPageSurroundings>,
    pal: P,
) -> AnyView {
    let mut cards = Vec::with_capacity(axis.cases.len());
    for (case_idx, &case_name) in axis.cases.iter().enumerate() {
        let axis_sel = axis.clone();
        let preview = GuardedMount::new(surr, {
            let f = Rc::clone(factory);
            let prop_index = axis.prop_index.as_usize();
            move || (f)(&[(prop_index, case_idx)])
        });
        let label = if axis.is_bool {
            format!("{}={case_name}", axis.prop_name)
        } else {
            case_name.to_owned()
        };
        cards.push(build_instance_card(
            format!("nv-comp-page-axis-{}-{case_name}", axis.prop_name),
            label,
            Rc::new(move || axis_sel.active_case() == Some(case_idx)),
            AnyView::passed_on(preview),
            pal,
        ));
    }
    section_block(
        format!("nv-comp-page-axis-{}", axis.prop_name),
        format!("Axis · {}", axis.prop_name),
        cards,
        pal,
    )
}

pub(super) fn build_pseudo_states_section<P: Fn() -> PageChrome + Copy + 'static>(
    factory: &Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
    surr: ReadSignal<ComponentPageSurroundings>,
    pal: P,
) -> AnyView {
    let mut cards = Vec::with_capacity(PSEUDO_CASES.len());
    for (tid, label, mask) in PSEUDO_CASES {
        let preview = ForcedPseudoCell {
            pseudo_mask: mask,
            surroundings: surr,
            factory: Rc::clone(factory),
        };
        cards.push(build_instance_card(
            tid.to_owned(),
            label.to_owned(),
            Rc::new(move || mask == 0),
            AnyView::passed_on(preview),
            pal,
        ));
    }
    section_block(
        "nv-comp-page-pseudo",
        "Interactive States".to_owned(),
        cards,
        pal,
    )
}

fn section_block<P: Fn() -> PageChrome + Copy + 'static>(
    test_id: impl Into<String>,
    heading: String,
    cards: Vec<AnyView>,
    pal: P,
) -> AnyView {
    AnyView::passed_on(
        Node::new()
            .test_id(test_id.into())
            .style(TypedStyle::new().flex_col().gap(10.0).width_pct(100.0))
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_size(11.5)
                            .font_weight(600)
                            .text_color(pal().text_muted)
                    })
                    .child(Text(heading)),
            )
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::FlexStart)
                            .gap(12.0)
                            .width_pct(100.0),
                    )
                    .children(cards),
            ),
    )
}

fn build_instance_card<P: Fn() -> PageChrome + Copy + 'static>(
    test_id: String,
    label: String,
    selected: Rc<dyn Fn() -> bool>,
    preview: AnyView,
    pal: P,
) -> AnyView {
    let sel_label = Rc::clone(&selected);
    let sel_badge = Rc::clone(&selected);
    let sel_border = Rc::clone(&selected);

    AnyView::passed_on(
        Node::new()
            .test_id(test_id)
            .style(move || {
                let p = pal();
                let is_sel = (sel_border)();
                TypedStyle::new()
                    .flex_col()
                    .min_width_px(140.0)
                    .border_radius(8.0)
                    .border_width(if is_sel { 1.5 } else { 1.0 })
                    .border_color(if is_sel { p.accent } else { p.border })
                    .bg(p.card_bg)
                    .overflow(Overflow::Hidden)
            })
            .child(
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(8.0)
                            .padding_xy(10.0, 6.0)
                            .border_bottom_width(1.0)
                            .border_bottom_color(p.border)
                    })
                    .child(
                        Node::new()
                            .style(move || {
                                let p = pal();
                                let is_sel = (sel_label)();
                                TypedStyle::new()
                                    .font_family(MONO_FONT)
                                    .font_size(11.0)
                                    .font_weight(600)
                                    .text_color(if is_sel { p.accent } else { p.text })
                            })
                            .child(Text(label)),
                    )
                    .child(Show::new(
                        move || (sel_badge)(),
                        move || {
                            Node::new()
                                .test_id("nv-comp-page-selected-badge")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .padding_xy(6.0, 2.0)
                                        .border_radius(999.0)
                                        .bg(p.accent_soft)
                                        .font_size(10.0)
                                        .font_weight(600)
                                        .text_color(p.accent)
                                })
                                .child(Text("Selected"))
                        },
                    )),
            )
            .child(
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new().flex_col().padding(14.0).bg(p.stage_bg)
                    })
                    .child(preview),
            ),
    )
}
