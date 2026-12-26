//! DevTools Component Page controls strip and ancestor component stack switcher UI.

use nativeview_abi::FlexAlign;
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap};
use nativeview_view::{For, Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;

/// Surroundings control strip and ancestor component stack switcher shown in the DevTools Source
/// pane while the Component Page is open.
pub(crate) fn component_page_controls_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (open, state) = (state.clone(), state.clone());
    Show::new(
        move || open.component_page_open(),
        move || {
            let s_info = state.clone();
            let s_stack = state.clone();
            let s_auto_on = state.clone();
            let s_auto_click = state.clone();
            let s_light_on = state.clone();
            let s_light_click = state.clone();
            let s_dark_on = state.clone();
            let s_dark_click = state.clone();
            let s_hc_on = state.clone();
            let s_hc_click = state.clone();
            let s_sc100_on = state.clone();
            let s_sc100_click = state.clone();
            let s_sc125_on = state.clone();
            let s_sc125_click = state.clone();
            let s_sc150_on = state.clone();
            let s_sc150_click = state.clone();
            let s_w390_on = state.clone();
            let s_w390_click = state.clone();
            let s_w640_on = state.clone();
            let s_w640_click = state.clone();
            let s_w960_on = state.clone();
            let s_w960_click = state.clone();
            let s_int_on = state.clone();
            let s_int_click = state.clone();
            let s_reset_click = state.clone();

            Node::new()
                .test_id("nv-dt-component-page-controls")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_col()
                        .gap(6.0)
                        .padding(8.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_elevated)
                })
                .child(
                    Node::new()
                        .test_id("nv-dt-component-page-summary")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(10.5)
                                .text_color(pal().text_muted)
                        })
                        .child(Text(move || match s_info.component_page_status() {
                            Some(st) if !st.missing_inputs.is_empty() => format!(
                                "{} · data-only (non-repeatable: {})",
                                st.component.as_deref().unwrap_or("Component"),
                                st.missing_inputs.join(", ")
                            ),
                            Some(st) => format!(
                                "{} · {} active · {} axes",
                                st.component.as_deref().unwrap_or("Component"),
                                st.active_uses,
                                st.axes.len()
                            ),
                            None => "Component Page open".to_owned(),
                        })),
                )
                .child(component_stack_switcher(&s_stack, pal))
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(4.0),
                        )
                        .child(chip(
                            pal,
                            "nv-dt-cp-auto",
                            "Auto",
                            move || s_auto_on.component_page_surroundings().dark.is_none(),
                            move || s_auto_click.set_component_page_dark(None),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-light",
                            "Light",
                            move || s_light_on.component_page_surroundings().dark == Some(false),
                            move || s_light_click.set_component_page_dark(Some(false)),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-dark",
                            "Dark",
                            move || s_dark_on.component_page_surroundings().dark == Some(true),
                            move || s_dark_click.toggle_component_page_dark(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-hc",
                            "High Contrast",
                            move || s_hc_on.component_page_surroundings().high_contrast == Some(true),
                            move || s_hc_click.toggle_component_page_high_contrast(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-100",
                            "1.0x",
                            move || {
                                s_sc100_on
                                    .component_page_surroundings()
                                    .text_scale
                                    .is_some_and(|v| (v - 1.0).abs() < 0.05)
                            },
                            move || s_sc100_click.set_component_page_text_scale(1.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-125",
                            "1.25x",
                            move || {
                                s_sc125_on
                                    .component_page_surroundings()
                                    .text_scale
                                    .is_some_and(|v| (v - 1.25).abs() < 0.05)
                            },
                            move || s_sc125_click.set_component_page_text_scale(1.25),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-scale-150",
                            "1.5x",
                            move || {
                                s_sc150_on
                                    .component_page_surroundings()
                                    .text_scale
                                    .is_some_and(|v| (v - 1.5).abs() < 0.05)
                            },
                            move || s_sc150_click.set_component_page_text_scale(1.5),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-390",
                            "390px",
                            move || {
                                s_w390_on
                                    .component_page_surroundings()
                                    .preview_width
                                    .is_some_and(|v| (v - 390.0).abs() < 10.0)
                            },
                            move || s_w390_click.set_component_page_preview_width(390.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-640",
                            "640px",
                            move || {
                                s_w640_on
                                    .component_page_surroundings()
                                    .preview_width
                                    .is_some_and(|v| (v - 640.0).abs() < 10.0)
                            },
                            move || s_w640_click.set_component_page_preview_width(640.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-width-960",
                            "960px",
                            move || {
                                s_w960_on
                                    .component_page_surroundings()
                                    .preview_width
                                    .is_some_and(|v| (v - 960.0).abs() < 10.0)
                            },
                            move || s_w960_click.set_component_page_preview_width(960.0),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-interactive",
                            "Interactive",
                            move || s_int_on.component_page_surroundings().interactive,
                            move || s_int_click.toggle_component_page_interactive(),
                        ))
                        .child(chip(
                            pal,
                            "nv-dt-cp-reset",
                            "Reset",
                            || false,
                            move || s_reset_click.reset_component_page_surroundings(),
                        )),
                )
        },
    )
}

fn component_stack_switcher<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let has_many = state.clone();
    let list_state = state.clone();
    let click_state = state.clone();
    Show::new(
        move || {
            has_many
                .detail
                .with(|d| d.as_ref().is_some_and(|d| d.components.len() > 1))
        },
        move || {
            let ls = list_state.clone();
            let cs = click_state.clone();
            Node::new()
                .test_id("nv-dt-cp-stack")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                )
                .child(For::new(
                    move || {
                        ls.detail.with(|d| {
                            d.as_ref()
                                .map(|d| {
                                    d.components
                                        .iter()
                                        .enumerate()
                                        .map(|(i, c)| (i, c.name.clone()))
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_default()
                        })
                    },
                    |(i, name)| format!("{i}:{name}"),
                    move |item| {
                        let (idx, name) = untrack(|| item.get());
                        let sel_on = cs.clone();
                        let sel_click = cs.clone();
                        let tid = format!("nv-dt-cp-target-{idx}");
                        let node = Node::new().test_id(tid).style(move || {
                            let p = pal();
                            let on = sel_on.selected_component_page_target_index() == Some(idx);
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .padding_xy(6.0, 2.0)
                                .border_radius(4.0)
                                .border_width(1.0)
                                .border_color(if on { p.accent } else { p.border })
                                .bg(if on { p.accent } else { p.bg_subtle })
                                .font_size(10.0)
                                .font_weight(if on { 600 } else { 400 })
                                .text_color(if on { p.accent_fg } else { p.text })
                        });
                        pressable(node, AriaRole::Button, name.clone(), move || {
                            sel_click.select_component_page_target(idx);
                        })
                        .child(Text(name))
                    },
                ))
        },
    )
}

fn chip<P: Fn() -> DevToolsPalette + Copy + 'static>(
    pal: P,
    test_id: &'static str,
    label: &'static str,
    active: impl Fn() -> bool + 'static,
    on_press: impl Fn() + Clone + 'static,
) -> impl View {
    let node = Node::new().test_id(test_id).style(move || {
        let p = pal();
        let on = active();
        TypedStyle::new()
            .cursor(CursorKind::Pointer)
            .padding_xy(6.0, 2.0)
            .border_radius(4.0)
            .border_width(1.0)
            .border_color(if on { p.accent } else { p.border })
            .bg(if on { p.accent } else { p.bg_subtle })
            .font_size(10.0)
            .font_weight(if on { 600 } else { 400 })
            .text_color(if on { p.accent_fg } else { p.text })
    });
    pressable(node, AriaRole::Button, label, on_press).child(Text(label))
}
