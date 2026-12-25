//! `module-shader`: the header of a weather app with an animated background.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{ColorRgba, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_shader::{NodeShaderExt, ShaderPreset, ShaderView};
use nativeview_style::TypedStyle;
use nativeview_view::{Node, Text, View, component};

#[component]
pub fn WeatherHeader(background: LocalSignal<ShaderPreset>) -> impl View {
    let line = |size: f32, weight: u16| {
        TypedStyle::new().font_size(size).font_weight(weight).color(ColorRgba::WHITE)
    };

    Node::new()
        .style(
            TypedStyle::col()
                .position_relative()
                .width_pct(100.0)
                .height_px(260.0)
                .justify_content(FlexJustify::FlexEnd)
                .padding(24.0)
                .radius(12.0)
                .overflow_clip(),
        )
        .child(
            Node::new()
                .test_id("weather-background")
                .shader(move || ShaderView::preset(background.get()).animate(true))
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_left_px(0.0)
                        .width_pct(100.0)
                        .height_pct(100.0),
                ),
        )
        .child(
            Node::new()
                .style(TypedStyle::col().position_relative())
                .child(Text("Tromsø").style(line(16.0, 500)))
                .child(Text("−4°").style(line(56.0, 600)))
                .child(Text("Clear night, northern lights likely").style(line(16.0, 500))),
        )
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("shader.rs"), "demo")
}

#[component]
pub fn ModuleShaderDemo() -> impl View {
    const PRESETS: [(ShaderPreset, &str, &str); 3] = [
        (ShaderPreset::AuroraGlow, "aurora", "Aurora"),
        (ShaderPreset::MeshGradient, "mesh", "Mesh gradient"),
        (ShaderPreset::RippleWave, "ripple", "Ripple"),
    ];
    let background = LocalSignal::new(ShaderPreset::AuroraGlow);
    DemoPanel::new("pg-mod-shader-root")
        .control(demo_choice("pg-mod-shader-preset", "Preset", &PRESETS, move || background.get(), move |p| background.set(p)))
        .demo(WeatherHeader::new(background))
        .fill()
        .build()
}
