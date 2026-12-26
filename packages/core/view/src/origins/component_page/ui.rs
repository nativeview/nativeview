//! Apple/Linear-grade Component Page overlay UI (`origins` feature).
//!
//! Renders inside the selected component use's reactive scope so every ambient context
//! (`use_studio()`, `use_theme()`, `RecipeTheme`, `TraitScope`, app stores) resolves identically
//! to the real application, inheriting the active theme & brand tokens until overridden, while
//! surroundings update reactively with zero remounts.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_engine::devtools::{
    ComponentInfo, ComponentPageSurroundings, SourcePlace, PSEUDO_ACTIVE, PSEUDO_DISABLED,
    PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE, PSEUDO_HOVER,
};
use nativeview_reactive::{create_effect, try_use_context, untrack, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap, Overflow, Position};

use super::super::capture::{CapturedAxis, CapturedComponentUse};
use super::cells::{ForcedPseudoCell, GuardedMount};
use super::data::build_data_only_view;
#[cfg(target_arch = "wasm32")]
use super::focus::handle_overlay_tab;
use super::focus::{track_wasm_focus, FocusableTab0, OverlayFocusState};
use super::theme::{
    resolve_stage_theme, surroundings_to_traits, to_override, PageChrome, SurroundingsWrapper,
};
use crate::control::Show;
use crate::modifier::AriaProps;
use crate::node::{Node, Text};
use crate::theme::{ScopedTheme, ThemeScope};
use crate::traits::TraitScope;
use crate::view::{AnyView, View};

pub(super) const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

const PSEUDO_CASES: [(&str, &str, u8); 5] = [
    ("nv-comp-page-pseudo-default", "Default", 0),
    ("nv-comp-page-pseudo-hover", "Hover", PSEUDO_HOVER),
    ("nv-comp-page-pseudo-active", "Active", PSEUDO_ACTIVE),
    ("nv-comp-page-pseudo-focus", "Focus", PSEUDO_FOCUS | PSEUDO_FOCUS_VISIBLE),
    ("nv-comp-page-pseudo-disabled", "Disabled", PSEUDO_DISABLED),
];

/// Inputs needed to render the Component Page overlay.
pub(crate) struct ComponentPageViewSpec {
    pub(crate) name: String,
    pub(crate) defined: Option<SourcePlace>,
    pub(crate) active_uses: u32,
    pub(crate) captured: Option<CapturedComponentUse>,
    pub(crate) meta: Option<ComponentInfo>,
    pub(crate) surroundings: LocalSignal<ComponentPageSurroundings>,
    pub(crate) focus_state: Rc<OverlayFocusState>,
    pub(crate) on_wake: Rc<dyn Fn()>,
    pub(crate) on_close: Rc<dyn Fn()>,
    pub(crate) on_toggle_interactive: Rc<dyn Fn()>,
}

/// Builds the complete Component Page overlay view mounted inside the selected use's reactive scope.
pub(crate) fn build_component_page_view(spec: ComponentPageViewSpec) -> AnyView {
    let surr = spec.surroundings;
    let surr_ro = surr.read_only();
    let inherited_theme = try_use_context::<ThemeScope>().map(|ts| ts.theme_signal());
    let pal = move || PageChrome::from_theme(&resolve_stage_theme(surr.get(), inherited_theme));

    let close_key = Rc::clone(&spec.on_close);
    let close_custom = Rc::clone(&spec.on_close);
    let close_btn = Rc::clone(&spec.on_close);
    let toggle_int = Rc::clone(&spec.on_toggle_interactive);
    let focus_state = Rc::clone(&spec.focus_state);
    let on_wake = Rc::clone(&spec.on_wake);

    let header = build_header(&spec, surr_ro, pal, &focus_state, &on_wake, toggle_int, close_btn);
    let body = build_body(&spec, surr_ro, pal);

    // Wrap the preview body in `SurroundingsWrapper` (when inside `ThemeProvider`/`UiProvider`,
    // which keeps `ScopedTheme`, `use_theme()`, and `RecipeTheme` in lockstep) or a fallback
    // `ScopedTheme` preserving the inherited ambient `ThemeScope` when unoverridden.
    let wrapped_body = match try_use_context::<SurroundingsWrapper>() {
        Some(wrapper) => {
            let ov_local = LocalSignal::new(to_override(untrack(|| surr_ro.get())));
            create_effect(move || {
                let next = to_override(surr_ro.get());
                if ov_local.with_untracked(|cur| *cur != next) {
                    let _ = ov_local.try_set(next);
                }
            });
            (wrapper.0)(ov_local.read_only(), body)
        }
        None => AnyView::passed_on(
            ScopedTheme::new(move || resolve_stage_theme(surr_ro.get(), inherited_theme))
                .children(body),
        ),
    };
    let scoped_body = TraitScope::new(move || surroundings_to_traits(surr_ro.get()), wrapped_body);

    let sheet = Node::new()
        .test_id("nv-comp-page-sheet")
        .aria(
            AriaProps::new()
                .role(AriaRole::Dialog)
                .modal(true)
                .label(format!("{} Component Page", spec.name)),
        )
        .style(move || {
            let p = pal();
            let s = surr_ro.get().sanitized();
            let mut st = TypedStyle::new()
                .flex_col()
                .max_width_pct(96.0)
                .max_height_pct(94.0)
                .border_radius(12.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.sheet_bg)
                .text_color(p.text)
                .overflow(Overflow::Hidden);
            if let Some(eff_w) = s.effective_preview_width(ComponentPageSurroundings::MAX_SHEET_WIDTH) {
                st = st.width_px(eff_w);
            } else {
                st = st.width_px(960.0);
            }
            st
        })
        .child(header)
        .child(
            Node::new()
                .test_id("nv-comp-page-scroll")
                .style(move || {
                    let s = surr_ro.get().sanitized();
                    let mut st = TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_height_px(0.0)
                        .max_width_pct(100.0)
                        .container_inline_size()
                        .overflow_x(Overflow::Auto)
                        .overflow_y(Overflow::Auto)
                        .padding(20.0)
                        .gap(20.0);
                    if let Some(eff_w) =
                        s.effective_preview_width(ComponentPageSurroundings::MAX_SHEET_WIDTH)
                    {
                        st = st.width_px(eff_w);
                    } else {
                        st = st.width_pct(100.0);
                    }
                    st
                })
                .child(scoped_body),
        );

    let overlay_focus = Rc::clone(&focus_state);
    let overlay_wake = Rc::clone(&on_wake);
    AnyView::passed_on(track_wasm_focus(
        Node::new()
            .test_id("nv-comp-page-overlay")
            .with(FocusableTab0 {
                autofocus: true,
                modal_overlay: true,
            })
            .on_custom("close", move |cx| {
                cx.prevent_default();
                (close_custom)();
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if cx.is_default_prevented() {
                    return;
                }
                match cx.event().key() {
                    "Escape" => {
                        cx.prevent_default();
                        cx.stop_propagation();
                        (close_key)();
                    }
                    #[cfg(target_arch = "wasm32")]
                    "Tab" => {
                        let overlay_root = cx.current_target();
                        handle_overlay_tab(cx, overlay_root, &focus_state, &*on_wake);
                    }
                    _ => {
                        #[cfg(not(target_arch = "wasm32"))]
                        let _ = (&focus_state, &on_wake);
                    }
                }
            })
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .position(Position::Absolute)
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .z_index(999_999)
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .padding(16.0)
                    .bg(p.backdrop)
            })
            .child(sheet),
        &overlay_focus,
        &overlay_wake,
    ))
}

fn build_header<P: Fn() -> PageChrome + Copy + 'static>(
    spec: &ComponentPageViewSpec,
    surr: ReadSignal<ComponentPageSurroundings>,
    pal: P,
    focus_state: &Rc<OverlayFocusState>,
    on_wake: &Rc<dyn Fn()>,
    on_toggle_interactive: Rc<dyn Fn()>,
    on_close: Rc<dyn Fn()>,
) -> impl View + use<P> {
    let title = spec.name.clone();
    let location = spec
        .defined
        .as_ref()
        .map(ToString::to_string)
        .or_else(|| {
            spec.meta
                .as_ref()
                .map(|m| format!("{}:{}:{}", m.file, m.line, m.col))
        })
        .unwrap_or_else(|| "unknown location".to_owned());
    let uses_label = match spec.active_uses {
        0 => "Not mounted".to_owned(),
        1 => "1 active use".to_owned(),
        n => format!("{n} active uses"),
    };

    Node::new()
        .test_id("nv-comp-page-header")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(10.0)
                .padding_xy(20.0, 14.0)
                .border_bottom_width(1.0)
                .border_bottom_color(p.border)
                .bg(p.card_bg)
        })
        .child(
            Node::new()
                .style(TypedStyle::new().flex_col().flex_grow(1.0).min_width_px(0.0).gap(2.0))
                .child(
                    Node::new()
                        .test_id("nv-comp-page-title")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(16.0)
                                .font_weight(700)
                                .text_color(pal().text)
                        })
                        .child(Text(title)),
                )
                .child(
                    Node::new()
                        .test_id("nv-comp-page-location")
                        .style(move || {
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(11.0)
                                .text_color(pal().text_muted)
                        })
                        .child(Text(location)),
                ),
        )
        .child(
            Node::new()
                .test_id("nv-comp-page-uses")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .padding_xy(9.0, 4.0)
                        .border_radius(999.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.sheet_bg)
                        .font_size(11.0)
                        .font_weight(500)
                        .text_color(p.text_muted)
                })
                .child(Text(uses_label)),
        )
        .child(track_wasm_focus(
            Node::new()
                .test_id("nv-comp-page-interactive")
                .aria(AriaProps::new().role(AriaRole::Button).label("Toggle interactive previews"))
                .with(FocusableTab0 {
                    autofocus: false,
                    modal_overlay: false,
                })
                .on_press(move |_| (on_toggle_interactive)())
                .style(move || {
                    let p = pal();
                    let on = surr.get().interactive;
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(10.0, 5.0)
                        .border_radius(6.0)
                        .border_width(1.0)
                        .border_color(if on { p.accent } else { p.border })
                        .bg(if on { p.accent } else { p.sheet_bg })
                        .font_size(11.5)
                        .font_weight(600)
                        .text_color(if on { p.accent_fg } else { p.text })
                })
                .child(Text(move || {
                    if surr.get().interactive {
                        "Interactive: On"
                    } else {
                        "Interactive: Off"
                    }
                })),
            focus_state,
            on_wake,
        ))
        .child(track_wasm_focus(
            Node::new()
                .test_id("nv-comp-page-close")
                .aria(AriaProps::new().role(AriaRole::Button).label("Close Component Page"))
                .with(FocusableTab0 {
                    autofocus: false,
                    modal_overlay: false,
                })
                .on_press(move |_| (on_close)())
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(10.0, 5.0)
                        .border_radius(6.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.sheet_bg)
                        .font_size(11.5)
                        .font_weight(600)
                        .text_color(p.text)
                })
                .child(Text("Close")),
            focus_state,
            on_wake,
        ))
}

fn build_body<P: Fn() -> PageChrome + Copy + 'static>(
    spec: &ComponentPageViewSpec,
    surr: ReadSignal<ComponentPageSurroundings>,
    pal: P,
) -> AnyView {
    let Some(captured) = spec.captured.as_ref() else {
        return build_data_only_view(spec, &[], pal);
    };
    let Some(factory) = captured.factory.as_ref() else {
        return build_data_only_view(spec, &captured.missing_inputs, pal);
    };

    let primary_idx = choose_primary_axis_index(&captured.axes);
    let mut sections: Vec<AnyView> = Vec::new();

    sections.push(build_variants_section(captured, factory, primary_idx, surr, pal));

    let secondary: Vec<&CapturedAxis> = captured
        .axes
        .iter()
        .enumerate()
        .filter(|&(i, _)| Some(i) != primary_idx)
        .map(|(_, ax)| ax)
        .collect();
    if !secondary.is_empty() {
        let mut rows = Vec::with_capacity(secondary.len());
        for axis in secondary {
            rows.push(build_secondary_axis_row(axis, factory, surr, pal));
        }
        sections.push(AnyView::passed_on(
            Node::new()
                .test_id("nv-comp-page-axes")
                .style(TypedStyle::new().flex_col().gap(16.0).width_pct(100.0))
                .children(rows),
        ));
    }

    sections.push(build_pseudo_states_section(factory, surr, pal));

    AnyView::passed_on(
        Node::new()
            .test_id("nv-comp-page-live")
            .style(TypedStyle::new().flex_col().gap(20.0).width_pct(100.0))
            .children(sections),
    )
}

fn choose_primary_axis_index(axes: &[CapturedAxis]) -> Option<usize> {
    axes.iter()
        .position(|a| !a.is_bool && a.prop_name == "variant")
        .or_else(|| axes.iter().position(|a| !a.is_bool && a.prop_name == "look"))
        .or_else(|| axes.iter().position(|a| !a.is_bool))
        .or_else(|| (!axes.is_empty()).then_some(0))
}

fn build_variants_section<P: Fn() -> PageChrome + Copy + 'static>(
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
                    let prop_index = axis.prop_index;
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

fn build_secondary_axis_row<P: Fn() -> PageChrome + Copy + 'static>(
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
            let prop_index = axis.prop_index;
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

fn build_pseudo_states_section<P: Fn() -> PageChrome + Copy + 'static>(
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
    section_block("nv-comp-page-pseudo", "Interactive States".to_owned(), cards, pal)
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
                        TypedStyle::new()
                            .flex_col()
                            .padding(14.0)
                            .bg(p.stage_bg)
                    })
                    .child(preview),
            ),
    )
}
