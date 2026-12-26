//! Data-only fallback view rendered by the Component Page when a component is not mounted on
//! screen or has non-repeatable inputs (e.g. `FnOnce`, `Rc`/`Arc`, non-`Copy` custom structs).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;

use super::theme::PageChrome;
use super::ui::{ComponentPageViewSpec, MONO_FONT};
use crate::node::{Node, Text};
use crate::view::AnyView;

pub(super) fn build_data_only_view<P: Fn() -> PageChrome + Copy + 'static>(
    spec: &ComponentPageViewSpec,
    missing_inputs: &[&'static str],
    pal: P,
) -> AnyView {
    let mut blocks: Vec<AnyView> = Vec::new();

    let banner_msg = if !missing_inputs.is_empty() {
        format!(
            "Data-only view — non-repeatable inputs: {}",
            missing_inputs.join(", ")
        )
    } else {
        "Data-only view — component is not currently mounted on screen.".to_owned()
    };
    blocks.push(AnyView::passed_on(
        Node::new()
            .test_id("nv-comp-page-missing-inputs")
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .padding_xy(12.0, 10.0)
                    .border_radius(8.0)
                    .border_width(1.0)
                    .border_color(p.warn_border)
                    .bg(p.warn_bg)
                    .font_size(12.0)
                    .text_color(p.warn_text)
            })
            .child(Text(banner_msg)),
    ));

    if let Some(meta) = spec.meta.as_ref() {
        if !meta.props.is_empty() {
            let rows: Vec<AnyView> = meta
                .props
                .iter()
                .map(|prop| {
                    let req = if prop.required {
                        "required".to_owned()
                    } else if let Some(ref def) = prop.default {
                        format!("default = {def}")
                    } else {
                        "optional".to_owned()
                    };
                    data_row(format!("{}: {}", prop.name, prop.ty), req, pal)
                })
                .collect();
            blocks.push(data_section("nv-comp-page-meta-props", "Props", rows, pal));
        }

        if let Some(ref recipe) = meta.recipe {
            let mut rows = vec![data_row(
                format!("Recipe {}", recipe.name),
                format!("slots: {}", recipe.slots.join(", ")),
                pal,
            )];
            for ax in &recipe.axes {
                rows.push(data_row(
                    format!("{}: {}", ax.name, ax.enum_name),
                    ax.cases.join(" | "),
                    pal,
                ));
            }
            blocks.push(data_section("nv-comp-page-meta-recipe", "Recipe & Axes", rows, pal));
        }

        if !meta.uses.is_empty() {
            let rows: Vec<AnyView> = meta
                .uses
                .iter()
                .map(|u| {
                    let args_str = u
                        .args
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    data_row(format!("{}:{}:{}", u.file, u.line, u.col), args_str, pal)
                })
                .collect();
            blocks.push(data_section("nv-comp-page-meta-uses", "Uses", rows, pal));
        }

        if !meta.shared.is_empty() {
            let rows: Vec<AnyView> = meta
                .shared
                .iter()
                .map(|s| data_row(s.to_string(), s.code.clone().unwrap_or_default(), pal))
                .collect();
            blocks.push(data_section("nv-comp-page-meta-shared", "Shared Styles", rows, pal));
        }
    }

    AnyView::passed_on(
        Node::new()
            .test_id("nv-comp-page-data-only")
            .style(TypedStyle::new().flex_col().gap(14.0).width_pct(100.0))
            .children(blocks),
    )
}

fn data_section<P: Fn() -> PageChrome + Copy + 'static>(
    test_id: &'static str,
    title: &'static str,
    rows: Vec<AnyView>,
    pal: P,
) -> AnyView {
    AnyView::passed_on(
        Node::new()
            .test_id(test_id)
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .flex_col()
                    .gap(6.0)
                    .padding(12.0)
                    .border_radius(8.0)
                    .border_width(1.0)
                    .border_color(p.border)
                    .bg(p.card_bg)
            })
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_size(11.5)
                            .font_weight(600)
                            .text_color(pal().text_muted)
                    })
                    .child(Text(title)),
            )
            .children(rows),
    )
}

fn data_row<P: Fn() -> PageChrome + Copy + 'static>(
    left: String,
    right: String,
    pal: P,
) -> AnyView {
    AnyView::passed_on(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(12.0),
            )
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_family(MONO_FONT)
                            .font_size(11.0)
                            .text_color(pal().text)
                    })
                    .child(Text(left)),
            )
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_family(MONO_FONT)
                            .font_size(10.5)
                            .text_color(pal().text_muted)
                    })
                    .child(Text(right)),
            ),
    )
}
