//! Interactive Shader Field demo.
//!
//! Full-bleed magnetic light-field fragment shader lowered across 5 targets (`SkSL`,
//! `GLSL ES 3.00`, `WGSL`, `MSL`, `HLSL`) with spring-smoothed pointer, idle drift, energy
//! bloom uniforms, `MotionValue` focal halo parallax, reduced-motion awareness, and a floating
//! Liquid Glass preset dock.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent, ValidatedEvent};
use nativeview_glass::{GlassSpec, NodeGlassExt};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::value::{use_animated_signal, use_motion_value, use_spring, with_spring};
use nativeview_motion::{MotionPreference, MotionValues, NodeMotionExt, SpringSpec};
use nativeview_reactive::{LocalSignal, ReadSignal};
use nativeview_shader::{NodeShaderExt, ShaderSource, ShaderUniforms, ShaderView};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, AriaTriState, BoxShadow, FlexWrap, UserSelect};
use nativeview_ui::parts::{LayoutRect, ReducedMotion, Rgba, use_trait};
use nativeview_view::{
    AnyView, AriaProps, EventCx, IntoAnyView, Node, Text, use_node_rect, use_node_ref,
};

const REST_POINTER: [f32; 2] = [0.58, 0.42];
const CALM_VIVID: f32 = 0.84;
const HIGH_VIVID: f32 = 1.22;
const PRESS_ENERGY: f32 = 1.15;

/// Single-source fragment math instantiated across `SkSL`, `GLSL ES 3.00`, `WGSL`, `MSL`, and `HLSL`.
const FIELD_CORE: &str = "\
    $D1 t = $UiTime * 0.55 * $UuMotion;\n\
    $D2 focus = $UuPointer + $V2(sin(t * 0.72) * 0.11, cos(t * 0.54) * 0.09) * $UuIdle * $UuMotion;\n\
    $D2 p = $V2((uv.x - focus.x) * (res.x / res.y), uv.y - focus.y);\n\
    $D1 dist = length(p);\n\
    $D2 q = uv - p * (exp(-dist * dist * 5.2) * (0.16 + 0.24 * $UuEnergy));\n\
    $D1 w1 = sin(q.x * 3.4 + t * 0.9 + sin(q.y * 2.6 - t * 0.6) * 0.85);\n\
    $D1 w2 = cos(q.y * 3.8 - t * 0.75 + cos(q.x * 2.9 + t * 0.5) * 0.85);\n\
    $D1 silkA = exp(-abs(w1 * 0.55 + (q.y - 0.42) * 2.2) * 2.5);\n\
    $D1 silkB = exp(-abs(w2 * 0.55 + (q.x - 0.54) * 2.1) * 2.3);\n\
    $D1 mesh = 0.5 + 0.5 * sin((q.x * 2.2 - q.y * 1.8) + t * 0.45 + w1 * 0.4);\n\
    $D1 well = exp(-dist * dist * (8.5 - 3.0 * min($UuEnergy, 1.0)));\n\
    $D1 core = exp(-dist * dist * 34.0) * (0.45 + 0.65 * $UuEnergy);\n\
    $D1 ring = (0.5 + 0.5 * sin(dist * 24.0 - $UiTime * 5.4 * $UuMotion - $UuEnergy * 4.5))\n\
        * exp(-dist * 3.6) * smoothstep(0.02, 0.28, dist) * $UuEnergy;\n\
    $D3 base = $MIX($UuBg.xyz, $MIX($UuColorA.xyz, $UuColorB.xyz, mesh) * 0.44 + $UuBg.xyz * 0.56, 0.74);\n\
    $D3 light = $UuColorA.xyz * (silkA * 0.82) + $UuColorB.xyz * (silkB * 0.78)\n\
        + $MIX($UuColorA.xyz, $UuAccent.xyz, 0.62) * (well * (0.58 + 0.52 * $UuEnergy))\n\
        + $UuAccent.xyz * (core * 0.75 + ring * 0.58);\n\
    $D3 raw = base + light * $UuVivid;\n\
    $D3 col = raw / ($V3(1.0, 1.0, 1.0) + raw * 0.36);\n\
    $D1 vig = 1.0 - 0.28 * dot(uv - $V2(0.5, 0.5), uv - $V2(0.5, 0.5));\n\
    $D3 out_rgb = clamp(col * vig, $V3(0.0, 0.0, 0.0), $V3(1.0, 1.0, 1.0));\n";

const FLAT_UNIFORMS: &str = "\
uniform $V2 iResolution; uniform float iTime; uniform float uEnergy; uniform $V2 uPointer;\n\
uniform float uVivid; uniform float uMotion; uniform $V4 uBg; uniform $V4 uColorA;\n\
uniform $V4 uColorB; uniform $V4 uAccent; uniform float uIdle;\n";

const C_STRUCT_UNIFORMS: &str = "struct Uniforms {\n\
    float2 iResolution; float iTime; float uEnergy; float2 uPointer; float uVivid; float uMotion;\n\
    float4 uBg; float4 uColorA; float4 uColorB; float4 uAccent; float uIdle;\n};\n";

fn emit_target(hdr: &str, ftr: &str, d: [&str; 3], v: [&str; 3], u: &str, mix: &str) -> String {
    let raw = format!("{hdr}{FIELD_CORE}{ftr}");
    raw.replace("$D1", d[0])
        .replace("$D2", d[1])
        .replace("$D3", d[2])
        .replace("$V2", v[0])
        .replace("$V3", v[1])
        .replace("$V4", v[2])
        .replace("$U", u)
        .replace("$MIX", mix)
}

/// Builds the validated 5-target custom [`ShaderSource`] bundle for the light-field shader.
#[must_use]
fn field_shader_source() -> ShaderSource {
    let sksl = emit_target(
        &format!("{FLAT_UNIFORMS}half4 main(float2 fragCoord) {{\n\
            float2 res = max(iResolution, float2(1.0, 1.0)); float2 uv = fragCoord / res;\n"),
        "    return half4(out_rgb, 1.0);\n}",
        ["float", "float2", "float3"], ["float2", "float3", "float4"], "", "mix",
    );
    let glsl = emit_target(
        &format!("#version 300 es\nprecision highp float;\nout vec4 fragColor;\n{FLAT_UNIFORMS}\
            void main() {{\n    vec2 res = max(iResolution, vec2(1.0, 1.0));\n\
            vec2 uv = vec2(gl_FragCoord.x, res.y - gl_FragCoord.y) / res;\n"),
        "    fragColor = vec4(out_rgb, 1.0);\n}",
        ["float", "vec2", "vec3"], ["vec2", "vec3", "vec4"], "", "mix",
    );
    let wgsl = emit_target(
        "struct Uniforms { iResolution: vec2<f32>, iTime: f32, uEnergy: f32, uPointer: vec2<f32>,\n\
         uVivid: f32, uMotion: f32, uBg: vec4<f32>, uColorA: vec4<f32>, uColorB: vec4<f32>,\n\
         uAccent: vec4<f32>, uIdle: f32 }\n@group(0) @binding(0) var<uniform> u: Uniforms;\n\
         @fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {\n\
             let res = max(u.iResolution, vec2<f32>(1.0, 1.0)); let uv = pos.xy / res;\n",
        "    return vec4<f32>(out_rgb, 1.0);\n}",
        ["let", "let", "let"], ["vec2<f32>", "vec3<f32>", "vec4<f32>"], "u.", "mix",
    );
    let msl = emit_target(
        &format!("// language: metal2.3\n#include <metal_stdlib>\nusing namespace metal;\n{C_STRUCT_UNIFORMS}\
            struct FsOut {{ float4 color [[color(0)]]; }};\n\
            fragment FsOut fs_main(float4 pos [[position]], constant Uniforms& u [[buffer(0)]]) {{\n\
                float2 res = max(u.iResolution, float2(1.0, 1.0)); float2 uv = pos.xy / res;\n"),
        "    return FsOut { float4(out_rgb, 1.0) };\n}",
        ["float", "float2", "float3"], ["float2", "float3", "float4"], "u.", "mix",
    );
    let hlsl = emit_target(
        &format!("{C_STRUCT_UNIFORMS}cbuffer UniformsBuf : register(b0) {{ Uniforms u; }}\n\
            struct FsIn {{ float4 pos : SV_Position; }};\n\
            float4 fs_main(FsIn inp) : SV_Target0 {{\n\
                float2 res = max(u.iResolution, float2(1.0, 1.0)); float2 uv = inp.pos.xy / res;\n"),
        "    return float4(out_rgb, 1.0);\n}",
        ["float", "float2", "float3"], ["float2", "float3", "float4"], "u.", "lerp",
    );
    ShaderSource::sksl(sksl).with_glsl_es300(glsl).with_wgsl(wgsl).with_msl(msl).with_hlsl(hlsl)
}

/// Curated art-directed palette preset for the interactive magnetic shader field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldPreset {
    /// Deep midnight indigo with luminous arctic cyan and violet silk.
    Aurora,
    /// Deep sapphire canvas with electric royal cobalt and crisp pearl highlights.
    CobaltSilk,
    /// Volcanic obsidian with molten amber and luminous coral ribbons.
    SolarEmber,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldPalette {
    bg: ColorRgba,
    color_a: ColorRgba,
    color_b: ColorRgba,
    accent: ColorRgba,
    swatch: ColorRgba,
}

impl FieldPreset {
    const ALL: [Self; 3] = [Self::Aurora, Self::CobaltSilk, Self::SolarEmber];

    const fn meta(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Aurora => ("aurora", "Aurora", "Aurora Field", "Indigo · Cyan · Violet"),
            Self::CobaltSilk => ("cobalt-silk", "Cobalt Silk", "Cobalt Silk", "Royal · Azure · Pearl"),
            Self::SolarEmber => ("solar-ember", "Solar Ember", "Solar Ember", "Obsidian · Amber · Coral"),
        }
    }

    const fn palette(self) -> FieldPalette {
        match self {
            Self::Aurora => FieldPalette {
                bg: ColorRgba::rgb(0x07, 0x0B, 0x1A), color_a: ColorRgba::rgb(0x22, 0xD3, 0xEE),
                color_b: ColorRgba::rgb(0x8B, 0x5C, 0xF6), accent: ColorRgba::rgb(0xE0, 0xF2, 0xFE),
                swatch: ColorRgba::rgb(0x38, 0xBD, 0xF8),
            },
            Self::CobaltSilk => FieldPalette {
                bg: ColorRgba::rgb(0x05, 0x0D, 0x24), color_a: ColorRgba::rgb(0x25, 0x63, 0xEB),
                color_b: ColorRgba::rgb(0x38, 0xBD, 0xF8), accent: ColorRgba::rgb(0xF8, 0xFA, 0xFC),
                swatch: ColorRgba::rgb(0x3B, 0x82, 0xF6),
            },
            Self::SolarEmber => FieldPalette {
                bg: ColorRgba::rgb(0x16, 0x0A, 0x0D), color_a: ColorRgba::rgb(0xF5, 0x9E, 0x0B),
                color_b: ColorRgba::rgb(0xF4, 0x3F, 0x5E), accent: ColorRgba::rgb(0xFF, 0xF7, 0xED),
                swatch: ColorRgba::rgb(0xFB, 0x92, 0x3C),
            },
        }
    }
}

/// Clamps a surface-space pointer coordinate (or host-provided normalized coordinate) to `[0, 1]`.
/// Falls back to `[0.5, 0.5]` for missing/zero-size rects or non-finite inputs.
#[must_use]
fn normalize_pointer(x: f32, y: f32, rect: Option<LayoutRect>, norm: Option<(f32, f32)>) -> [f32; 2] {
    if let Some((nx, ny)) = norm
        && nx.is_finite()
        && ny.is_finite()
    {
        return [nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0)];
    }
    let Some(r) = rect else { return [0.5, 0.5] };
    if !r.is_finite() || r.width <= 0.0 || r.height <= 0.0 || !x.is_finite() || !y.is_finite() {
        return [0.5, 0.5];
    }
    [((x - r.x) / r.width).clamp(0.0, 1.0), ((y - r.y) / r.height).clamp(0.0, 1.0)]
}

#[inline]
fn sanitize_range(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if v.is_finite() { v.clamp(min, max) } else { fallback }
}

#[inline]
fn color_to_vec4(c: ColorRgba) -> [f32; 4] {
    [f32::from(c.r) / 255.0, f32::from(c.g) / 255.0, f32::from(c.b) / 255.0, f32::from(c.a) / 255.0]
}

#[must_use]
fn build_field_uniforms(
    colors: [[f32; 4]; 4],
    pointer: [f32; 2],
    energy: f32,
    vivid: f32,
    idle: f32,
    pref: MotionPreference,
) -> ShaderUniforms {
    ShaderUniforms::new()
        .with_vec2("uPointer", [
            sanitize_range(pointer[0], 0.0, 1.0, REST_POINTER[0]),
            sanitize_range(pointer[1], 0.0, 1.0, REST_POINTER[1]),
        ])
        .with_float("uEnergy", sanitize_range(energy, 0.0, 1.5, 0.0))
        .with_float("uVivid", sanitize_range(vivid, 0.4, 1.6, CALM_VIVID))
        .with_float("uMotion", if pref == MotionPreference::Full { 1.0 } else { 0.0 })
        .with_float("uIdle", sanitize_range(idle, 0.0, 1.0, 1.0))
        .with_vec4("uBg", colors[0])
        .with_vec4("uColorA", colors[1])
        .with_vec4("uColorB", colors[2])
        .with_vec4("uAccent", colors[3])
}

#[derive(Clone, Copy)]
struct AnimatedColor {
    r: ReadSignal<f32>,
    g: ReadSignal<f32>,
    b: ReadSignal<f32>,
}

impl AnimatedColor {
    fn new(preset: LocalSignal<FieldPreset>, pick: fn(FieldPalette) -> ColorRgba, spec: SpringSpec) -> Self {
        let init = color_to_vec4(pick(preset.peek().palette()));
        Self {
            r: use_animated_signal(init[0], move || with_spring(color_to_vec4(pick(preset.get().palette()))[0], spec)),
            g: use_animated_signal(init[1], move || with_spring(color_to_vec4(pick(preset.get().palette()))[1], spec)),
            b: use_animated_signal(init[2], move || with_spring(color_to_vec4(pick(preset.get().palette()))[2], spec)),
        }
    }

    #[inline]
    fn get(self) -> [f32; 4] {
        [self.r.get().clamp(0.0, 1.0), self.g.get().clamp(0.0, 1.0), self.b.get().clamp(0.0, 1.0), 1.0]
    }
}

#[inline]
fn active_motion_preference() -> MotionPreference {
    if use_trait::<ReducedMotion>() {
        MotionPreference::Reduce
    } else {
        MotionValues::global().with_arena_ref(|arena| arena.preference())
    }
}

#[inline]
fn full_bleed() -> TypedStyle {
    TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(0.0).width_pct(100.0).height_pct(100.0)
}

#[inline]
fn radial_bloom(cx: f32, cy: f32, radius: f32, stops: [(f32, ColorRgba); 3]) -> Node {
    let vec = stops.into_iter().map(|(o, c)| GradientStop::new(o, c)).collect::<Vec<_>>();
    Node::new().style(full_bleed().radial_gradient(cx, cy, radius, vec))
}

#[inline]
fn dot_style(size: f32, color: ColorRgba, opacity: f32) -> TypedStyle {
    TypedStyle::new().width_px(size).height_px(size).radius(999.0).bg(color).opacity(opacity)
}

#[inline]
fn dock_pill_style(bg_alpha: u8, border_alpha: u8) -> TypedStyle {
    TypedStyle::row()
        .align_items(FlexAlign::Center).gap(6.0).padding_xy(11.0, 6.0).radius(999.0)
        .cursor(CursorKind::Pointer)
        .bg(ColorRgba::rgba(0xFF, 0xFF, 0xFF, bg_alpha))
        .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, border_alpha))
}

/// Compact zero-CPU gallery preview for the Interactive Shader Field demo.
///
/// Uses static layered gradients so the `/demos` grid card allocates zero GPU contexts and zero
/// animation timers at rest.
#[must_use]
pub fn preview() -> AnyView {
    let dots = FieldPreset::ALL
        .into_iter()
        .map(|p| Node::new().style(dot_style(7.0, p.palette().swatch, 1.0)).into_any_view())
        .collect::<Vec<_>>();

    Node::new()
        .style(
            TypedStyle::new()
                .position_relative().width_pct(100.0).height_pct(100.0)
                .min_height_px(136.0).radius(14.0).overflow_clip()
                .linear_gradient(140.0, vec![
                    GradientStop::new(0.0, ColorRgba::rgb(0x07, 0x0B, 0x1A)),
                    GradientStop::new(0.55, ColorRgba::rgb(0x13, 0x17, 0x3C)),
                    GradientStop::new(1.0, ColorRgba::rgb(0x08, 0x10, 0x26)),
                ]),
        )
        .children((
            radial_bloom(0.72, 0.32, 0.78, [
                (0.0, ColorRgba::rgba(0x22, 0xD3, 0xEE, 178)),
                (0.52, ColorRgba::rgba(0x38, 0xBD, 0xF8, 56)),
                (1.0, ColorRgba::TRANSPARENT),
            ]),
            radial_bloom(0.28, 0.72, 0.82, [
                (0.0, ColorRgba::rgba(0x8B, 0x5C, 0xF6, 176)),
                (0.55, ColorRgba::rgba(0x63, 0x66, 0xF1, 52)),
                (1.0, ColorRgba::TRANSPARENT),
            ]),
            radial_bloom(0.60, 0.42, 0.36, [
                (0.0, ColorRgba::rgba(0xE0, 0xF2, 0xFE, 210)),
                (0.45, ColorRgba::rgba(0x22, 0xD3, 0xEE, 85)),
                (1.0, ColorRgba::TRANSPARENT),
            ]),
            Node::new()
                .style(
                    TypedStyle::row().position_absolute().inset_bottom_px(12.0)
                        .inset_left_px(0.0).inset_right_px(0.0).justify_content(FlexJustify::Center),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::row().align_items(FlexAlign::Center).gap(6.0)
                                .padding_xy(10.0, 5.0).radius(999.0)
                                .bg(ColorRgba::rgba(0x0A, 0x0F, 0x24, 155))
                                .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 46)),
                        )
                        .children(dots),
                ),
        ))
        .into_any_view()
}

fn control_dock(preset: LocalSignal<FieldPreset>, vivid: LocalSignal<bool>) -> AnyView {
    let preset_tabs = FieldPreset::ALL
        .into_iter()
        .map(|choice| {
            let (slug, label, _, _) = choice.meta();
            let is_active = move || preset.get() == choice;
            Node::new()
                .test_id(format!("shader-field-preset-{slug}"))
                .aria(AriaProps::new().role(AriaRole::Tab).label(label).selected(move || AriaTriState::from(is_active())))
                .haptic(PressHaptic::Selection)
                .style(move || if is_active() { dock_pill_style(44, 58) } else { dock_pill_style(0, 0) })
                .on_press(move |cx| { cx.stop_propagation(); preset.set(choice); })
                .children((
                    Node::new().style(move || dot_style(7.0, choice.palette().swatch, if is_active() { 1.0 } else { 0.65 })),
                    Text(label).style(move || {
                        let active = is_active();
                        TypedStyle::new().font_size(12.5).font_weight(if active { 600 } else { 500 })
                            .color(if active { ColorRgba::WHITE } else { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 185) })
                    }),
                ))
                .into_any_view()
        })
        .collect::<Vec<_>>();

    let energy_toggle = Node::new()
        .test_id("shader-field-energy-toggle")
        .aria(
            AriaProps::new().role(AriaRole::Button)
                .label("Toggle calm or vivid light field intensity")
                .pressed(move || AriaTriState::from(vivid.get())),
        )
        .haptic(move || if vivid.get() { PressHaptic::ToggleOff } else { PressHaptic::ToggleOn })
        .style(move || if vivid.get() { dock_pill_style(38, 64) } else { dock_pill_style(14, 28) })
        .on_press(move |cx| { cx.stop_propagation(); vivid.set(!vivid.peek()); })
        .children((
            Node::new().style(move || {
                let c = if vivid.get() { preset.get().palette().swatch } else { ColorRgba::rgba(0xE2, 0xE8, 0xF0, 170) };
                dot_style(6.5, c, 1.0)
            }),
            Text(move || if vivid.get() { "Vivid" } else { "Calm" }).style(move || {
                TypedStyle::new().font_size(12.5).font_weight(600)
                    .color(if vivid.get() { ColorRgba::WHITE } else { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 198) })
            }),
        ))
        .into_any_view();

    Node::new()
        .style(
            TypedStyle::row().position_absolute().inset_bottom_px(20.0)
                .inset_left_px(16.0).inset_right_px(16.0).justify_content(FlexJustify::Center).pointer_events_none(),
        )
        .child(
            Node::new()
                .test_id("shader-field-dock")
                .aria(AriaProps::new().role(AriaRole::TabList).label("Shader field presets"))
                .glass(Some(GlassSpec::tinted(ColorRgba::rgba(10, 14, 28, 128)).interactive(true)))
                .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
                .on_pointer(InteractionEvent::PointerMove, |cx| cx.stop_propagation())
                .style(
                    TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::Center)
                        .flex_wrap(FlexWrap::Wrap).gap(4.0).padding_xy(6.0, 5.0).radius(999.0)
                        .pointer_events(nativeview_tables::tables::PointerEvents::Auto)
                        .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 44))
                        .box_shadows([BoxShadow::new(0.0, 12.0, 32.0, Rgba::new(0, 0, 0, 110))]),
                )
                .children(preset_tabs)
                .child(Node::new().style(
                    TypedStyle::new().width_px(1.0).height_px(18.0).margin_xy(3.0, 0.0).bg(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 38)),
                ))
                .child(energy_toggle),
        )
        .into_any_view()
}

/// Full interactive Interactive Shader Field demo view.
#[must_use]
pub fn view() -> AnyView {
    let stage_ref = use_node_ref();
    let stage_rect = use_node_rect(stage_ref);
    let (preset, vivid, pressed) = (LocalSignal::new(FieldPreset::Aurora), LocalSignal::new(false), LocalSignal::new(false));
    let (target_x, target_y) = (LocalSignal::new(REST_POINTER[0]), LocalSignal::new(REST_POINTER[1]));
    let (target_energy, target_idle) = (LocalSignal::new(0.0_f32), LocalSignal::new(1.0_f32));

    let (ptr_spring, col_spring) = (SpringSpec::new(160.0, 22.0, 1.0), SpringSpec::new(135.0, 22.0, 1.0));
    let smooth_x = use_animated_signal(REST_POINTER[0], move || with_spring(target_x.get(), ptr_spring));
    let smooth_y = use_animated_signal(REST_POINTER[1], move || with_spring(target_y.get(), ptr_spring));
    let smooth_idle = use_animated_signal(1.0, move || with_spring(target_idle.get(), SpringSpec::gentle()));
    let smooth_vivid = use_animated_signal(CALM_VIVID, move || {
        with_spring(if vivid.get() { HIGH_VIVID } else { CALM_VIVID }, col_spring)
    });
    let smooth_energy = use_animated_signal(0.0, move || {
        let target = target_energy.get();
        let spec = if target > 0.05 { SpringSpec::new(260.0, 22.0, 1.0) } else { SpringSpec::new(62.0, 14.0, 1.0) };
        with_spring(target, spec)
    });

    let anim_bg = AnimatedColor::new(preset, |p| p.bg, col_spring);
    let anim_a = AnimatedColor::new(preset, |p| p.color_a, col_spring);
    let anim_b = AnimatedColor::new(preset, |p| p.color_b, col_spring);
    let anim_accent = AnimatedColor::new(preset, |p| p.accent, col_spring);

    let (raw_halo_x, raw_halo_y) = (use_motion_value(0.0), use_motion_value(0.0));
    let halo_x = use_spring(raw_halo_x, SpringSpec::new(340.0, 30.0, 1.0));
    let halo_y = use_spring(raw_halo_y, SpringSpec::new(340.0, 30.0, 1.0));
    let (halo_scale, halo_opacity) = (use_motion_value(1.0), use_motion_value(0.0));

    let track_pointer = move |cx: &mut EventCx<'_, ValidatedEvent<'_>>, snap_halo: bool| {
        let rect = stage_rect.peek();
        let ev = cx.event();
        let [nx, ny] = normalize_pointer(ev.x(), ev.y(), rect, ev.target_norm_x().zip(ev.target_norm_y()));
        target_x.set(nx);
        target_y.set(ny);
        target_idle.set(0.0);
        if let Some(r) = rect && r.is_finite() && r.width > 0.0 && r.height > 0.0 {
            let (hx, hy) = (nx * r.width, ny * r.height);
            raw_halo_x.set(hx);
            raw_halo_y.set(hy);
            if snap_halo {
                halo_x.set(hx);
                halo_y.set(hy);
                halo_opacity.animate(with_spring(0.85, SpringSpec::gentle()));
            }
        }
    };
    let release_energy = move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
        if !pressed.peek() { return; }
        let _ = cx.release_pointer_capture(cx.current_target());
        pressed.set(false);
        target_energy.set(0.0);
        halo_scale.animate(with_spring(1.0, SpringSpec::gentle()));
    };

    static CACHED_SOURCE: std::sync::OnceLock<ShaderSource> = std::sync::OnceLock::new();
    let shader_source = CACHED_SOURCE.get_or_init(field_shader_source).clone();

    Node::new()
        .node_ref(stage_ref)
        .test_id("shader-field-stage")
        .style(move || {
            let p = preset.get().palette();
            TypedStyle::new()
                .position_relative().width_pct(100.0).height_pct(100.0)
                .overflow_clip().user_select(UserSelect::None)
                .cursor(if pressed.get() { CursorKind::Grabbing } else { CursorKind::Grab })
                .linear_gradient(145.0, vec![
                    GradientStop::new(0.0, p.bg), GradientStop::new(0.6, p.color_b), GradientStop::new(1.0, p.bg),
                ])
        })
        .on_pointer(InteractionEvent::PointerEnter, move |cx| track_pointer(cx, true))
        .on_pointer(InteractionEvent::PointerMove, move |cx| track_pointer(cx, false))
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if cx.event().pointer_button() != 0 { return; }
            let _ = cx.set_pointer_capture(cx.current_target());
            track_pointer(cx, false);
            pressed.set(true);
            target_energy.set(PRESS_ENERGY);
            halo_scale.animate(with_spring(1.42, SpringSpec::snappy()));
        })
        .on_pointer(InteractionEvent::PointerUp, release_energy)
        .on_pointer(InteractionEvent::PointerCancel, release_energy)
        .on_pointer(InteractionEvent::LostPointerCapture, move |_| {
            if pressed.peek() {
                pressed.set(false);
                target_energy.set(0.0);
                halo_scale.animate(with_spring(1.0, SpringSpec::gentle()));
            }
        })
        .on_pointer(InteractionEvent::PointerLeave, move |_| {
            if !pressed.peek() {
                target_x.set(REST_POINTER[0]);
                target_y.set(REST_POINTER[1]);
                target_idle.set(1.0);
                halo_opacity.animate(with_spring(0.0, SpringSpec::gentle()));
            }
        })
        .children((
            Node::new()
                .test_id("shader-field-canvas")
                .shader(move || {
                    let pref = active_motion_preference();
                    let uniforms = build_field_uniforms(
                        [anim_bg.get(), anim_a.get(), anim_b.get(), anim_accent.get()],
                        [smooth_x.get(), smooth_y.get()],
                        smooth_energy.get(), smooth_vivid.get(), smooth_idle.get(), pref,
                    );
                    ShaderView::custom(shader_source.clone())
                        .uniforms(uniforms).animate(true).paused(pref == MotionPreference::Reduce)
                })
                .style(full_bleed().pointer_events_none()),
            Node::new()
                .motion_x(halo_x).motion_y(halo_y).motion_scale(halo_scale).motion_opacity(halo_opacity)
                .style(
                    TypedStyle::new().position_absolute().inset_top_px(-30.0).inset_left_px(-30.0)
                        .width_px(60.0).height_px(60.0).radius(999.0)
                        .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 76))
                        .bg(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 16)).pointer_events_none(),
                ),
            Node::new()
                .style(
                    TypedStyle::col().position_absolute().inset_top_px(20.0).inset_left_px(22.0)
                        .gap(2.0).pointer_events_none().user_select(UserSelect::None),
                )
                .children((
                    Text(move || preset.get().meta().2).test_id("shader-field-title").style(
                        TypedStyle::new().font_size(16.0).font_weight(600).letter_spacing(-0.3).color(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 235)),
                    ),
                    Text(move || preset.get().meta().3).style(
                        TypedStyle::new().font_size(11.5).font_weight(500).color(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 148)),
                    ),
                )),
            control_dock(preset, vivid),
        ))
        .into_any_view()
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_glass::Glass;
    use nativeview_shader::{PortableShader, Shader, ShaderLanguage, ShaderPreset, ShaderUniformValue};
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::ReactiveSurface;

    use super::*;

    fn uniforms_for(p: FieldPreset, ptr: [f32; 2], e: f32, vivid: bool, idle: f32, pref: MotionPreference) -> ShaderUniforms {
        let pal = p.palette();
        build_field_uniforms(
            [color_to_vec4(pal.bg), color_to_vec4(pal.color_a), color_to_vec4(pal.color_b), color_to_vec4(pal.accent)],
            ptr, e, if vivid { HIGH_VIVID } else { CALM_VIVID }, idle, pref,
        )
    }

    #[test]
    fn normalize_pointer_clamps_and_handles_edge_cases() {
        let rect = LayoutRect { x: 20.0, y: 40.0, width: 200.0, height: 100.0 };
        assert_eq!(normalize_pointer(120.0, 90.0, Some(rect), None), [0.5, 0.5]);
        assert_eq!(normalize_pointer(-50.0, 999.0, Some(rect), None), [0.0, 1.0]);
        assert_eq!(normalize_pointer(500.0, 0.0, Some(rect), None), [1.0, 0.0]);
        assert_eq!(normalize_pointer(0.0, 0.0, Some(rect), Some((0.25, 1.4))), [0.25, 1.0]);
        assert_eq!(normalize_pointer(10.0, 10.0, Some(rect), Some((f32::NAN, 0.2))), [0.0, 0.0]);
        for bad in [
            Some(LayoutRect { x: 0.0, y: 0.0, width: 0.0, height: 100.0 }),
            Some(LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 0.0 }),
            Some(LayoutRect { x: 0.0, y: 0.0, width: -10.0, height: 100.0 }),
            None,
        ] {
            assert_eq!(normalize_pointer(50.0, 50.0, bad, None), [0.5, 0.5]);
        }
        assert_eq!(normalize_pointer(f32::NAN, 50.0, Some(rect), None), [0.5, 0.5]);
        assert_eq!(normalize_pointer(50.0, f32::INFINITY, Some(rect), None), [0.5, 0.5]);
        assert_eq!(normalize_pointer(f32::NEG_INFINITY, 50.0, Some(rect), None), [0.5, 0.5]);
    }

    #[test]
    fn preset_uniforms_are_valid_and_distinct() {
        let aurora = uniforms_for(FieldPreset::Aurora, [0.2, 0.8], 0.9, false, 1.0, MotionPreference::Full);
        let cobalt = uniforms_for(FieldPreset::CobaltSilk, [0.5, 0.5], 0.0, true, 0.0, MotionPreference::Reduce);
        let ember = uniforms_for(FieldPreset::SolarEmber, [f32::NAN, 2.0], 5.0, false, f32::NAN, MotionPreference::Full);
        assert_eq!(aurora.get("uPointer"), Some(ShaderUniformValue::Vec2([0.2, 0.8])));
        assert_eq!(aurora.get("uEnergy"), Some(ShaderUniformValue::Float(0.9)));
        assert_eq!(aurora.get("uVivid"), Some(ShaderUniformValue::Float(CALM_VIVID)));
        assert_eq!(aurora.get("uMotion"), Some(ShaderUniformValue::Float(1.0)));
        assert_eq!(cobalt.get("uVivid"), Some(ShaderUniformValue::Float(HIGH_VIVID)));
        assert_eq!(cobalt.get("uMotion"), Some(ShaderUniformValue::Float(0.0)));
        assert_eq!(cobalt.get("uIdle"), Some(ShaderUniformValue::Float(0.0)));
        assert_eq!(ember.get("uPointer"), Some(ShaderUniformValue::Vec2([REST_POINTER[0], 1.0])));
        assert_eq!(ember.get("uEnergy"), Some(ShaderUniformValue::Float(1.5)));
        assert_eq!(ember.get("uIdle"), Some(ShaderUniformValue::Float(1.0)));
        assert_ne!(aurora.get("uColorA"), cobalt.get("uColorA"));
        assert_ne!(cobalt.get("uColorA"), ember.get("uColorA"));
        assert_ne!(aurora.get("uBg"), ember.get("uBg"));
    }

    #[test]
    fn custom_shader_source_validates_for_all_targets() {
        let src = field_shader_source();
        assert_eq!(src.validate_targets(), Ok(()));
        for lang in [ShaderLanguage::Sksl, ShaderLanguage::GlslEs300, ShaderLanguage::Wgsl, ShaderLanguage::Msl, ShaderLanguage::Hlsl] {
            let text = src.for_language(lang).expect("target source");
            assert!(!text.contains('$'), "unexpanded placeholder in {:?}", lang);
        }
    }

    #[test]
    fn preview_and_view_mount_cleanly_on_reactive_surface() {
        register_core_tables();
        let mut preview_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(101), preview);
        preview_surface.reconcile(FrameId(1));
        assert!(preview_surface.store().live_nodes().count() > 0);
        assert_eq!(preview_surface.store().live_nodes().filter(|&n| preview_surface.store().has::<Shader>(n)).count(), 0);

        let mut live_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(102), view);
        live_surface.reconcile(FrameId(1));
        let store = live_surface.store();
        let shader_node = store.live_nodes().find(|&n| store.has::<Shader>(n)).expect("Shader node");
        let row = store.try_row::<Shader>(shader_node).expect("shader row");
        assert_eq!(row.preset(), ShaderPreset::Custom);
        let src_view = store.resource::<ShaderSource>(row.source());
        for lang in [ShaderLanguage::Sksl, ShaderLanguage::GlslEs300, ShaderLanguage::Wgsl, ShaderLanguage::Msl, ShaderLanguage::Hlsl] {
            assert!(PortableShader::resolve_source(row.preset(), src_view, lang).is_some(), "missing {:?}", lang);
        }
        let uview = store.resource::<ShaderUniforms>(row.uniforms()).expect("shader uniforms");
        for name in ["uPointer", "uEnergy", "uVivid", "uMotion", "uIdle", "uBg", "uColorA", "uColorB", "uAccent"] {
            assert!(uview.get(name).is_some(), "missing uniform {name}");
        }
        assert!(store.live_nodes().any(|n| store.has::<Glass>(n)), "live view must mount Liquid Glass dock");
    }
}
