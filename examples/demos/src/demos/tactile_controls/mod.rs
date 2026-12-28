//! Tactile Hardware Controls studio showcase.
//!
//! Six procedural 3D hardware controls (`AnalogClock`, `KnurledKnob`, `MixerFader`,
//! `ThermostatDial`, `MechanicalToggle`, and `PillSwitch`) sharing one [`TactileStageProvider`]
//! camera angle, studio lighting, polarity, and indicator accent while composing headless
//! `nativeview-primitives` (`rotary_dial`, `slider`, `switch`) and `nativeview-motion`
//! (`TransitionText`, spring physics).

pub mod controls;
pub mod shaders;
pub mod stage;
#[cfg(test)]
mod tests;

use nativeview_abi::{ColorRgba, EdgeInsets, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::value::{ColorMapping, Extrapolation, MotionValue, use_derived_color};
use nativeview_motion::NodeMotionExt;
use nativeview_shader::NodeShaderExt;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, BoxShadow, FlexWrap, Interaction, Overflow, UserSelect,
};
use nativeview_ui::parts::LayoutRect;
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, Node, SafeArea, SafeAreaEdges, Text, table_fn, use_node_rect,
    use_node_ref,
};

pub use controls::{
    AnalogClock, INITIAL_CLOCK_SECONDS, KnurledKnob, MechanicalToggle, MixerFader, PillSwitch,
    ThermostatDial,
};
pub use stage::{
    TACTILE_ACCENTS, TactileAccent, TactileStageProvider, TactileStageState, provide_tactile_stage,
    use_tactile_stage,
};

use controls::rotary::thermostat_oled_projection;
use shaders::{
    AnalogClockParams, KnurledKnobParams, MechanicalToggleParams, MixerFaderParams,
    PillSwitchParams, TACTILE_ACCENT_DEFAULT, TactileStudioParams, ThermostatDialParams,
};
use stage::with_tactile_focus_ring;

const LIGHT_CYCLORAMA: ColorRgba = ColorRgba::rgb(248, 249, 250);
const DARK_CYCLORAMA: ColorRgba = ColorRgba::rgb(17, 19, 23);
const PILL_BG_LIGHT: ColorRgba = ColorRgba::rgba(255, 255, 255, 232);
const PILL_BG_DARK: ColorRgba = ColorRgba::rgba(26, 29, 36, 232);
const PILL_BORDER_LIGHT: ColorRgba = ColorRgba::rgba(15, 23, 42, 20);
const PILL_BORDER_DARK: ColorRgba = ColorRgba::rgba(255, 255, 255, 24);
const BAR_SEP_LIGHT: ColorRgba = ColorRgba::rgba(15, 23, 42, 22);
const BAR_SEP_DARK: ColorRgba = ColorRgba::rgba(255, 255, 255, 24);

#[inline]
fn dark_mix_color(
    stage: TactileStageState,
    light: ColorRgba,
    dark: ColorRgba,
) -> MotionValue<ColorRgba> {
    use_derived_color(
        stage.dark_mv(),
        ColorMapping::interpolate(&[0.0, 1.0], &[light, dark], Extrapolation::Clamp),
    )
}

/// Computes the square cell dimension for each hardware control from the live stage viewport so
/// desktop renders a balanced 3×2 studio grid while tablet and mobile wrap cleanly to 2×3 or 1×6
/// with zero clipping.
#[inline]
#[must_use]
pub(crate) fn studio_cell_size(rect: Option<LayoutRect>) -> f32 {
    let Some(r) = rect else {
        return 200.0;
    };
    if !r.is_finite() || r.width <= 1.0 || r.height <= 1.0 {
        return 200.0;
    }
    let width_based = if r.width >= 760.0 {
        204.0
    } else if r.width >= 580.0 {
        ((r.width - 96.0) / 3.0).clamp(156.0, 196.0)
    } else if r.width >= 300.0 {
        ((r.width - 42.0) / 2.0).clamp(132.0, 178.0)
    } else {
        (r.width - 32.0).clamp(116.0, 156.0)
    };
    if r.width >= 580.0 && r.height < 540.0 {
        let height_cap = ((r.height - 116.0) * 0.5).clamp(136.0, 204.0);
        width_based.min(height_cap)
    } else {
        width_based
    }
}

fn preview_tile(shader_view: nativeview_shader::ShaderView, overlay: Option<AnyView>) -> Node {
    let mut tile = Node::new()
        .style(
            TypedStyle::row()
                .position_relative()
                .width_px(72.0)
                .height_px(72.0)
                .flex_shrink(0.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .overflow(Overflow::Visible),
        )
        .child(
            Node::new()
                .aria(AriaProps::new().hidden(true))
                .shader(shader_view)
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .inset_left_px(0.0)
                        .overflow(Overflow::Visible)
                        .pointer_events_none(),
                ),
        );
    if let Some(ov) = overlay {
        tile = tile.child(ov);
    }
    tile
}

/// Compact static zero-timer gallery preview card displaying all six procedural tactile controls
/// in a 3×2 studio arrangement.
#[must_use]
pub fn preview() -> AnyView {
    let studio = TactileStudioParams {
        tilt: 0.65,
        dark: 0.0,
        ..TactileStudioParams::default()
    };

    let (ty, sx, sy) = thermostat_oled_projection(studio.tilt, 0.0, 72.0);
    let mini_temp = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(
            TypedStyle::row()
                .position_relative()
                .z_index(1)
                .padding_left(2.0)
                .translate_y(ty)
                .scale_xy(sx, sy)
                .pointer_events_none(),
        )
        .child(
            Text("24°").style(
                TypedStyle::new()
                    .font_size(14.5)
                    .font_weight(300)
                    .letter_spacing(-0.4)
                    .tabular_nums()
                    .color(ColorRgba::rgba(248, 250, 252, 244)),
            ),
        )
        .into_any_view();

    let row_style = || {
        TypedStyle::row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::Center)
            .gap(10.0)
            .overflow(Overflow::Visible)
    };

    let row1 = Node::new().style(row_style()).children((
        preview_tile(
            AnalogClockParams {
                studio,
                hours: 10.16,
                minutes: 9.5,
                seconds: 30.0,
            }
            .into_view(),
            None,
        ),
        preview_tile(KnurledKnobParams::from_ratio(studio, 0.72).into_view(), None),
        preview_tile(
            MixerFaderParams {
                studio,
                value: 0.78,
            }
            .into_view(),
            None,
        ),
    ));

    let row2 = Node::new().style(row_style()).children((
        preview_tile(
            ThermostatDialParams::from_ratio(studio, 0.64).into_view(),
            Some(mini_temp),
        ),
        preview_tile(
            MechanicalToggleParams {
                studio,
                progress: 1.0,
            }
            .into_view(),
            None,
        ),
        preview_tile(
            PillSwitchParams {
                studio,
                progress: 1.0,
            }
            .into_view(),
            None,
        ),
    ));

    Node::new()
        .test_id("tactile-controls-preview")
        .style(
            TypedStyle::col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_height_px(156.0)
                .padding_xy(12.0, 8.0)
                .gap(4.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .radius(14.0)
                .bg(LIGHT_CYCLORAMA)
                .overflow_clip(),
        )
        .children((row1, row2))
        .into_any_view()
}

fn segment_tab(
    stage: TactileStageState,
    compact: impl Fn() -> bool + Copy + 'static,
    test_id: &'static str,
    label: &'static str,
    selected: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn() + Copy + 'static,
    on_toggle_sibling: impl Fn() + Copy + 'static,
) -> Node {
    Node::new()
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Tab)
                .label(label)
                .selected(move || AriaTriState::from(selected())),
        )
        .with(table_fn(|tx, node| {
            tx.edit::<Interaction>(node)
                .focusable(true)
                .tab_index(Some(0));
        }))
        .haptic(PressHaptic::Selection)
        .style(move || {
            let dark = stage.is_dark();
            let active = selected();
            let active_bg = if dark {
                ColorRgba::rgba(255, 255, 255, 28)
            } else {
                ColorRgba::rgba(15, 23, 42, 22)
            };
            with_tactile_focus_ring(
                TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .padding_xy(if compact() { 7.5 } else { 11.0 }, if compact() { 4.0 } else { 5.0 })
                    .radius(999.0)
                    .cursor(CursorKind::Pointer)
                    .user_select(UserSelect::None)
                    .bg(if active {
                        active_bg
                    } else {
                        ColorRgba::TRANSPARENT
                    }),
                stage.target_accent(),
            )
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            on_select();
        })
        .on_key(InteractionEvent::KeyDown, move |cx| match cx.event().key() {
            "Enter" | " " | "Space" => {
                cx.stop_propagation();
                cx.prevent_default();
                on_select();
            }
            "ArrowLeft" | "ArrowRight" | "Home" | "End" => {
                cx.stop_propagation();
                cx.prevent_default();
                on_toggle_sibling();
            }
            _ => {}
        })
        .child(Text(label).style(move || {
            let dark = stage.is_dark();
            let active = selected();
            let ink_active = if dark {
                ColorRgba::rgb(248, 250, 252)
            } else {
                ColorRgba::rgb(15, 23, 42)
            };
            let ink_idle = if dark {
                ColorRgba::rgb(148, 163, 184)
            } else {
                ColorRgba::rgb(100, 116, 139)
            };
            TypedStyle::new()
                .font_size(12.0)
                .font_weight(if active { 600 } else { 500 })
                .letter_spacing(-0.1)
                .color(if active { ink_active } else { ink_idle })
        }))
}

fn bar_divider(stage: TactileStageState, compact: impl Fn() -> bool + Copy + 'static) -> Node {
    let sep_mv = dark_mix_color(stage, BAR_SEP_LIGHT, BAR_SEP_DARK);
    Node::new()
        .style(move || {
            let sep = if stage.is_dark() {
                BAR_SEP_DARK
            } else {
                BAR_SEP_LIGHT
            };
            TypedStyle::new()
                .width_px(1.0)
                .height_px(15.0)
                .margin_xy(if compact() { 1.5 } else { 3.0 }, 0.0)
                .bg(sep)
        })
        .motion_bg(sep_mv)
}

fn accent_dot(
    stage: TactileStageState,
    compact: impl Fn() -> bool + Copy + 'static,
    idx: usize,
    accent: TactileAccent,
) -> Node {
    let is_selected = move || stage.target_accent() == accent.color;
    Node::new()
        .test_id(format!("tactile-accent-{}", accent.slug))
        .aria(
            AriaProps::new()
                .role(AriaRole::Radio)
                .label(accent.label)
                .checked(move || AriaTriState::from(is_selected())),
        )
        .with(table_fn(|tx, node| {
            tx.edit::<Interaction>(node)
                .focusable(true)
                .tab_index(Some(0));
        }))
        .haptic(PressHaptic::Selection)
        .style(move || {
            let active = is_selected();
            let ring = if stage.is_dark() {
                ColorRgba::rgba(248, 250, 252, 210)
            } else {
                ColorRgba::rgba(15, 23, 42, 165)
            };
            let outer = if compact() { 19.0 } else { 22.0 };
            let mut st = TypedStyle::row()
                .width_px(outer)
                .height_px(outer)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .radius(999.0)
                .cursor(CursorKind::Pointer);
            if active {
                st = st.border(1.5, ring);
            }
            with_tactile_focus_ring(st, stage.target_accent())
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            stage.set_accent(accent.color);
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let count = TACTILE_ACCENTS.len();
            let target = match cx.event().key() {
                "Enter" | " " | "Space" => Some(idx),
                "ArrowRight" | "ArrowDown" => Some((idx + 1) % count),
                "ArrowLeft" | "ArrowUp" => Some((idx + count - 1) % count),
                "Home" => Some(0),
                "End" => Some(count - 1),
                _ => None,
            };
            if let Some(next) = target {
                cx.stop_propagation();
                cx.prevent_default();
                stage.set_accent(TACTILE_ACCENTS[next].color);
            }
        })
        .child(
            Node::new().style(move || {
                let inner = if compact() { 10.5 } else { 12.0 };
                TypedStyle::new()
                    .width_px(inner)
                    .height_px(inner)
                    .radius(999.0)
                    .bg(accent.color)
                    .pointer_events_none()
            }),
        )
}

fn studio_control_bar(
    stage: TactileStageState,
    compact: impl Fn() -> bool + Copy + 'static,
) -> Node {
    let angle_group = Node::new()
        .aria(AriaProps::new().role(AriaRole::TabList).label("Camera angle"))
        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(2.0))
        .children((
            segment_tab(
                stage,
                compact,
                "tactile-angle-flat",
                "Flat",
                move || !stage.is_tilted(),
                move || stage.set_tilted(false),
                move || stage.set_tilted(!stage.is_tilted()),
            ),
            segment_tab(
                stage,
                compact,
                "tactile-angle-3d",
                "3D",
                move || stage.is_tilted(),
                move || stage.set_tilted(true),
                move || stage.set_tilted(!stage.is_tilted()),
            ),
        ));

    let polarity_group = Node::new()
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label("Studio lighting polarity"),
        )
        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(2.0))
        .children((
            segment_tab(
                stage,
                compact,
                "tactile-studio-light",
                "Light",
                move || !stage.is_dark(),
                move || stage.set_dark(false),
                move || stage.set_dark(!stage.is_dark()),
            ),
            segment_tab(
                stage,
                compact,
                "tactile-studio-dark",
                "Dark",
                move || stage.is_dark(),
                move || stage.set_dark(true),
                move || stage.set_dark(!stage.is_dark()),
            ),
        ));

    let accent_group = Node::new()
        .test_id("tactile-accent-group")
        .aria(
            AriaProps::new()
                .role(AriaRole::RadioGroup)
                .label("Hardware indicator accent"),
        )
        .style(move || {
            TypedStyle::row()
                .align_items(FlexAlign::Center)
                .gap(if compact() { 2.0 } else { 3.0 })
                .padding_xy(if compact() { 1.0 } else { 2.0 }, 0.0)
        })
        .children(
            TACTILE_ACCENTS
                .into_iter()
                .enumerate()
                .map(|(idx, acc)| accent_dot(stage, compact, idx, acc).into_any_view())
                .collect::<Vec<_>>(),
        );

    let pill_bg_mv = dark_mix_color(stage, PILL_BG_LIGHT, PILL_BG_DARK);
    let pill_border_mv = dark_mix_color(stage, PILL_BORDER_LIGHT, PILL_BORDER_DARK);

    Node::new()
        .test_id("tactile-studio-bar")
        .style(move || {
            let dark = stage.is_dark();
            let is_compact = compact();
            let pill_bg = if dark { PILL_BG_DARK } else { PILL_BG_LIGHT };
            let pill_border = if dark {
                PILL_BORDER_DARK
            } else {
                PILL_BORDER_LIGHT
            };
            let pill_shadow = if dark {
                ColorRgba::rgba(0, 0, 0, 120)
            } else {
                ColorRgba::rgba(15, 23, 42, 18)
            };
            TypedStyle::row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .flex_wrap(FlexWrap::Wrap)
                .gap(if is_compact { 2.0 } else { 4.0 })
                .padding_xy(if is_compact { 6.0 } else { 8.0 }, if is_compact { 4.0 } else { 5.0 })
                .radius(999.0)
                .bg(pill_bg)
                .border(1.0, pill_border)
                .box_shadows([BoxShadow::new(0.0, 8.0, 24.0, pill_shadow.into())])
        })
        .motion_bg(pill_bg_mv)
        .motion_border_color(pill_border_mv)
        .children((
            angle_group,
            bar_divider(stage, compact),
            polarity_group,
            bar_divider(stage, compact),
            accent_group,
        ))
}

/// Full interactive Tactile Hardware Controls studio showcase view.
#[must_use]
pub fn view() -> AnyView {
    let stage = provide_tactile_stage(1.0, None, TACTILE_ACCENT_DEFAULT);
    let root_ref = use_node_ref();
    let root_rect = use_node_rect(root_ref);
    let cell_px = move || studio_cell_size(root_rect.get());
    let is_compact = move || root_rect.get().is_some_and(|r| r.is_finite() && r.width > 1.0 && r.width < 430.0);

    let grid = Node::new()
        .test_id("tactile-controls-grid")
        .style(move || {
            let dim = cell_px();
            let gap = if dim >= 190.0 {
                22.0
            } else if dim >= 158.0 {
                14.0
            } else {
                10.0
            };
            let three_col_max = dim * 3.0 + gap * 2.0 + 4.0;
            TypedStyle::row()
                .width_pct(100.0)
                .max_width_px(three_col_max)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(gap)
                .overflow(Overflow::Visible)
        })
        .children((
            AnalogClock::builder()
                .test_id("tactile-analog-clock")
                .size_px(cell_px)
                .build(),
            KnurledKnob::builder()
                .test_id("tactile-knurled-knob")
                .default_value(72.0)
                .size_px(cell_px)
                .build(),
            MixerFader::builder()
                .test_id("tactile-mixer-fader")
                .default_value(78.0)
                .size_px(cell_px)
                .build(),
            ThermostatDial::builder()
                .test_id("tactile-thermostat-dial")
                .default_value(24.0)
                .size_px(cell_px)
                .build(),
            MechanicalToggle::builder()
                .test_id("tactile-mechanical-toggle")
                .default_checked(true)
                .size_px(cell_px)
                .build(),
            PillSwitch::builder()
                .test_id("tactile-pill-switch")
                .default_checked(true)
                .size_px(cell_px)
                .build(),
        ));

    let cyclorama_bg_mv = dark_mix_color(stage, LIGHT_CYCLORAMA, DARK_CYCLORAMA);

    Node::new()
        .node_ref(root_ref)
        .test_id("tactile-controls-stage")
        .style(move || {
            let bg = if stage.is_dark() {
                DARK_CYCLORAMA
            } else {
                LIGHT_CYCLORAMA
            };
            TypedStyle::col()
                .width_pct(100.0)
                .height_pct(100.0)
                .bg(bg)
                .user_select(UserSelect::None)
                .overflow_y(Overflow::Auto)
        })
        .motion_bg(cyclorama_bg_mv)
        .child(
            SafeArea::new()
                .edges(SafeAreaEdges::ALL)
                .base_padding(EdgeInsets::all(12.0))
                .nv_style(move || {
                    TypedStyle::col()
                        .width_pct(100.0)
                        .min_height_pct(100.0)
                        .flex_shrink(0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .gap(if is_compact() { 12.0 } else { 18.0 })
                        .overflow(Overflow::Visible)
                })
                .children((studio_control_bar(stage, is_compact), grid)),
        )
        .into_any_view()
}
