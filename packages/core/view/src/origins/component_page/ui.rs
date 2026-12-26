//! Apple/Linear-grade Component Page overlay UI (`origins` feature).
//!
//! Renders inside the selected component use's reactive scope so every ambient context
//! (`use_studio()`, `use_theme()`, `RecipeTheme`, `TraitScope`, app stores) resolves identically
//! to the real application, while surroundings (`dark`, `high_contrast`, `text_scale`,
//! `preview_width`) update reactively via [`TraitScope`] + [`ScopedTheme`] with zero remounts.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, ColorScheme, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_engine::devtools::{
    ComponentInfo, ComponentPageSurroundings, SourcePlace, PSEUDO_ACTIVE, PSEUDO_DISABLED,
    PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE, PSEUDO_HOVER,
};
use nativeview_interop::traits::{HighContrast, TextScale, TraitOverrides, UiDensity};
use nativeview_reactive::{try_use_context, LocalSignal, ReadSignal};
use nativeview_store::NodeId;
use nativeview_style::{ThemeValues, TypedStyle};
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap, Interaction, Overflow, Position};

use super::super::capture::{CapturedAxis, CapturedComponentUse};
use super::cells::{build_data_only_view, ForcedPseudoCell, GuardedMount};
use crate::context::MountCx;
use crate::modifier::{AriaProps, Modifier};
use crate::node::{Node, Text};
use crate::theme::ScopedTheme;
use crate::traits::TraitScope;
use crate::view::{AnyView, View};

pub(super) const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

struct FocusableTab0;

impl Modifier for FocusableTab0 {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx
            .edit::<Interaction>(node)
            .focusable(true)
            .tab_index(Some(0));
    }
}

const PSEUDO_CASES: [(&str, &str, u8); 5] = [
    ("nv-comp-page-pseudo-default", "Default", 0),
    ("nv-comp-page-pseudo-hover", "Hover", PSEUDO_HOVER),
    ("nv-comp-page-pseudo-active", "Active", PSEUDO_ACTIVE),
    ("nv-comp-page-pseudo-focus", "Focus", PSEUDO_FOCUS | PSEUDO_FOCUS_VISIBLE),
    ("nv-comp-page-pseudo-disabled", "Disabled", PSEUDO_DISABLED),
];

/// Optional ambient hook provided by higher-level theme layers (such as `nativeview-ui`'s
/// `ThemeProvider`) so the Component Page's surroundings controls also drive framework theme
/// contexts (`use_theme()`, `RecipeTheme`) without `nativeview-view` depending on `nativeview-ui`.
#[derive(Clone)]
pub struct SurroundingsWrapper(
    pub Rc<dyn Fn(ReadSignal<ComponentPageSurroundings>, AnyView) -> AnyView>,
);

/// Inputs needed to render the Component Page overlay.
pub(crate) struct ComponentPageViewSpec {
    pub(crate) name: String,
    pub(crate) defined: Option<SourcePlace>,
    pub(crate) active_uses: u32,
    pub(crate) captured: Option<CapturedComponentUse>,
    pub(crate) meta: Option<ComponentInfo>,
    pub(crate) surroundings: LocalSignal<ComponentPageSurroundings>,
    pub(crate) on_close: Rc<dyn Fn()>,
}

/// Converts [`ComponentPageSurroundings`] into [`TraitOverrides`] for [`TraitScope`].
pub(crate) fn surroundings_to_traits(s: ComponentPageSurroundings) -> TraitOverrides {
    let s = s.sanitized();
    let scheme = if s.dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    };
    let density = if s.preview_width <= 420.0 {
        UiDensity::Spacious
    } else {
        UiDensity::Comfortable
    };
    TraitOverrides::new()
        .with::<ColorScheme>(scheme)
        .with::<HighContrast>(s.high_contrast)
        .with::<TextScale>(s.text_scale)
        .with::<UiDensity>(density)
        .with_container_size(s.preview_width, 640.0)
}

/// Converts [`ComponentPageSurroundings`] into [`ThemeValues`] for [`ScopedTheme`].
pub(crate) fn surroundings_to_theme(s: ComponentPageSurroundings) -> ThemeValues {
    match (s.dark, s.high_contrast) {
        (true, true) => ThemeValues::high_contrast_dark(),
        (true, false) => ThemeValues::dark(),
        (false, true) => ThemeValues::high_contrast_light(),
        (false, false) => ThemeValues::light(),
    }
}

#[derive(Clone, Copy)]
pub(super) struct PagePalette {
    pub(super) backdrop: ColorRgba,
    pub(super) sheet_bg: ColorRgba,
    pub(super) card_bg: ColorRgba,
    pub(super) stage_bg: ColorRgba,
    pub(super) border: ColorRgba,
    pub(super) accent: ColorRgba,
    pub(super) accent_soft: ColorRgba,
    pub(super) text: ColorRgba,
    pub(super) text_muted: ColorRgba,
    pub(super) warn_bg: ColorRgba,
    pub(super) warn_border: ColorRgba,
    pub(super) warn_text: ColorRgba,
}

fn palette_for(s: ComponentPageSurroundings) -> PagePalette {
    match (s.dark, s.high_contrast) {
        (true, true) => PagePalette {
            backdrop: ColorRgba::rgba(0, 0, 0, 215),
            sheet_bg: ColorRgba::rgb(10, 12, 16),
            card_bg: ColorRgba::rgb(18, 22, 30),
            stage_bg: ColorRgba::rgb(0, 0, 0),
            border: ColorRgba::rgb(100, 116, 139),
            accent: ColorRgba::rgb(96, 165, 250),
            accent_soft: ColorRgba::rgba(96, 165, 250, 42),
            text: ColorRgba::rgb(255, 255, 255),
            text_muted: ColorRgba::rgb(203, 213, 225),
            warn_bg: ColorRgba::rgba(245, 158, 11, 40),
            warn_border: ColorRgba::rgb(251, 191, 36),
            warn_text: ColorRgba::rgb(254, 243, 199),
        },
        (true, false) => PagePalette {
            backdrop: ColorRgba::rgba(9, 11, 16, 196),
            sheet_bg: ColorRgba::rgb(15, 18, 25),
            card_bg: ColorRgba::rgb(22, 26, 36),
            stage_bg: ColorRgba::rgb(12, 14, 20),
            border: ColorRgba::rgb(42, 49, 64),
            accent: ColorRgba::rgb(99, 102, 241),
            accent_soft: ColorRgba::rgba(99, 102, 241, 36),
            text: ColorRgba::rgb(241, 245, 249),
            text_muted: ColorRgba::rgb(148, 163, 184),
            warn_bg: ColorRgba::rgba(245, 158, 11, 26),
            warn_border: ColorRgba::rgba(245, 158, 11, 128),
            warn_text: ColorRgba::rgb(253, 230, 138),
        },
        (false, true) => PagePalette {
            backdrop: ColorRgba::rgba(15, 23, 42, 160),
            sheet_bg: ColorRgba::rgb(255, 255, 255),
            card_bg: ColorRgba::rgb(248, 250, 252),
            stage_bg: ColorRgba::rgb(255, 255, 255),
            border: ColorRgba::rgb(71, 85, 105),
            accent: ColorRgba::rgb(29, 78, 216),
            accent_soft: ColorRgba::rgba(29, 78, 216, 28),
            text: ColorRgba::rgb(0, 0, 0),
            text_muted: ColorRgba::rgb(51, 65, 85),
            warn_bg: ColorRgba::rgb(254, 243, 199),
            warn_border: ColorRgba::rgb(180, 83, 9),
            warn_text: ColorRgba::rgb(120, 53, 15),
        },
        (false, false) => PagePalette {
            backdrop: ColorRgba::rgba(15, 23, 42, 128),
            sheet_bg: ColorRgba::rgb(255, 255, 255),
            card_bg: ColorRgba::rgb(248, 250, 252),
            stage_bg: ColorRgba::rgb(255, 255, 255),
            border: ColorRgba::rgb(226, 232, 240),
            accent: ColorRgba::rgb(79, 70, 229),
            accent_soft: ColorRgba::rgba(79, 70, 229, 22),
            text: ColorRgba::rgb(15, 23, 42),
            text_muted: ColorRgba::rgb(100, 116, 139),
            warn_bg: ColorRgba::rgb(255, 251, 235),
            warn_border: ColorRgba::rgb(245, 158, 11),
            warn_text: ColorRgba::rgb(146, 64, 14),
        },
    }
}

/// Builds the complete Component Page overlay view mounted inside the selected use's reactive scope.
pub(crate) fn build_component_page_view(spec: ComponentPageViewSpec) -> AnyView {
    let surr = spec.surroundings;
    let pal = move || palette_for(surr.get());
    let close_key = Rc::clone(&spec.on_close);
    let close_btn = Rc::clone(&spec.on_close);

    let header = build_header(&spec, pal, close_btn);
    let body = build_body(&spec, surr, pal);

    // Wrap the preview body in reactive `TraitScope` + `ScopedTheme` (+ optional UI wrapper)
    // so surroundings updates never remount the overlay or component instances.
    let themed_body = AnyView::passed_on(
        ScopedTheme::new(move || surroundings_to_theme(surr.get())).children(body),
    );
    let wrapped_body = match try_use_context::<SurroundingsWrapper>() {
        Some(wrapper) => (wrapper.0)(surr.read_only(), themed_body),
        None => themed_body,
    };
    let scoped_body = TraitScope::new(move || surroundings_to_traits(surr.get()), wrapped_body);

    let sheet = Node::new()
        .test_id("nv-comp-page-sheet")
        .aria(
            AriaProps::new()
                .role(AriaRole::Dialog)
                .label(format!("{} Component Page", spec.name)),
        )
        .style(move || {
            let p = pal();
            let s = surr.get().sanitized();
            TypedStyle::new()
                .flex_col()
                .width_px(s.preview_width.min(1280.0))
                .max_width_pct(96.0)
                .max_height_pct(94.0)
                .border_radius(12.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.sheet_bg)
                .text_color(p.text)
                .overflow(Overflow::Hidden)
        })
        .child(header)
        .child(
            Node::new()
                .test_id("nv-comp-page-scroll")
                .style(move || {
                    let s = surr.get().sanitized();
                    TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_height_px(0.0)
                        .width_px(s.preview_width)
                        .max_width_pct(100.0)
                        .container_inline_size()
                        .overflow_x(Overflow::Auto)
                        .overflow_y(Overflow::Auto)
                        .padding(20.0)
                        .gap(20.0)
                })
                .child(scoped_body),
        );

    AnyView::passed_on(
        Node::new()
            .test_id("nv-comp-page-overlay")
            .with(FocusableTab0)
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if cx.event().key() == "Escape" {
                    cx.prevent_default();
                    (close_key)();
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
    )
}

fn build_header<P: Fn() -> PagePalette + Copy + 'static>(
    spec: &ComponentPageViewSpec,
    pal: P,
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
                .gap(12.0)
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
        .child(
            Node::new()
                .test_id("nv-comp-page-close")
                .aria(AriaProps::new().role(AriaRole::Button).label("Close Component Page"))
                .with(FocusableTab0)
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
        )
}

fn build_body<P: Fn() -> PagePalette + Copy + 'static>(
    spec: &ComponentPageViewSpec,
    _surr: LocalSignal<ComponentPageSurroundings>,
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

    // 1. Primary Variants row / grid.
    sections.push(build_variants_section(captured, factory, primary_idx, pal));

    // 2. Secondary axes: strictly one row per remaining axis (never a Cartesian cross-product).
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
            rows.push(build_secondary_axis_row(axis, factory, pal));
        }
        sections.push(AnyView::passed_on(
            Node::new()
                .test_id("nv-comp-page-axes")
                .style(TypedStyle::new().flex_col().gap(16.0).width_pct(100.0))
                .children(rows),
        ));
    }

    // 3. Forced Pseudo-States row (Default, Hover, Active, Focus, Disabled).
    sections.push(build_pseudo_states_section(factory, pal));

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

fn build_variants_section<P: Fn() -> PagePalette + Copy + 'static>(
    captured: &CapturedComponentUse,
    factory: &Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
    primary_idx: Option<usize>,
    pal: P,
) -> AnyView {
    let mut cards = Vec::new();
    let title = match primary_idx {
        Some(idx) => {
            let axis = &captured.axes[idx];
            for (case_idx, &case_name) in axis.cases.iter().enumerate() {
                let is_active = case_idx == axis.active_case;
                let preview = GuardedMount::new({
                    let f = Rc::clone(factory);
                    let prop_index = axis.prop_index;
                    move || (f)(&[(prop_index, case_idx)])
                });
                cards.push(build_instance_card(
                    format!("nv-comp-page-variant-{case_name}"),
                    case_name.to_owned(),
                    is_active,
                    AnyView::passed_on(preview),
                    pal,
                ));
            }
            format!("Variants ({})", axis.prop_name)
        }
        None => {
            let preview = GuardedMount::new({
                let f = Rc::clone(factory);
                move || (f)(&[])
            });
            cards.push(build_instance_card(
                "nv-comp-page-variant-Default".to_owned(),
                "Default".to_owned(),
                true,
                AnyView::passed_on(preview),
                pal,
            ));
            "Default".to_owned()
        }
    };

    section_block("nv-comp-page-variants", title, cards, pal)
}

fn build_secondary_axis_row<P: Fn() -> PagePalette + Copy + 'static>(
    axis: &CapturedAxis,
    factory: &Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
    pal: P,
) -> AnyView {
    let mut cards = Vec::with_capacity(axis.cases.len());
    for (case_idx, &case_name) in axis.cases.iter().enumerate() {
        let is_active = case_idx == axis.active_case;
        let preview = GuardedMount::new({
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
            is_active,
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

fn build_pseudo_states_section<P: Fn() -> PagePalette + Copy + 'static>(
    factory: &Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
    pal: P,
) -> AnyView {
    let mut cards = Vec::with_capacity(PSEUDO_CASES.len());
    for (tid, label, mask) in PSEUDO_CASES {
        let preview = ForcedPseudoCell {
            pseudo_mask: mask,
            factory: Rc::clone(factory),
        };
        cards.push(build_instance_card(
            tid.to_owned(),
            label.to_owned(),
            mask == 0,
            AnyView::passed_on(preview),
            pal,
        ));
    }
    section_block("nv-comp-page-pseudo", "Interactive States".to_owned(), cards, pal)
}

fn section_block<P: Fn() -> PagePalette + Copy + 'static>(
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

fn build_instance_card<P: Fn() -> PagePalette + Copy + 'static>(
    test_id: String,
    label: String,
    selected: bool,
    preview: AnyView,
    pal: P,
) -> AnyView {
    let mut header_children: Vec<AnyView> = vec![AnyView::passed_on(
        Node::new()
            .style(move || {
                TypedStyle::new()
                    .font_family(MONO_FONT)
                    .font_size(11.0)
                    .font_weight(600)
                    .text_color(if selected { pal().accent } else { pal().text })
            })
            .child(Text(label)),
    )];
    if selected {
        header_children.push(AnyView::passed_on(
            Node::new()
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
                .child(Text("Selected")),
        ));
    }

    AnyView::passed_on(
        Node::new()
            .test_id(test_id)
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .flex_col()
                    .min_width_px(140.0)
                    .border_radius(8.0)
                    .border_width(if selected { 1.5 } else { 1.0 })
                    .border_color(if selected { p.accent } else { p.border })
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
                    .children(header_children),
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
