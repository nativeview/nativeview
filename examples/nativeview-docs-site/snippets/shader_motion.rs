//! Compiled source for shader uniform animation code blocks in
//! `packages/modules/shader/docs/animation-clipping-and-views.mdx`.

// region: motion_param_shader
use nativeview_abi::ColorRgba;
use nativeview_motion::value::{
    ColorMapping, Extrapolation, use_derived_color, use_motion_value, with_spring,
};
use nativeview_motion::{NodeMotionExt, SpringSpec};
use nativeview_shader::{NodeShaderExt, ShaderPreset, ShaderView};
use nativeview_style::TypedStyle;
use nativeview_view::{Node, Text, View, component};

#[component]
pub fn FocusGlowCard() -> impl View {
    let progress = use_motion_value(0.0);
    let accent = use_derived_color(
        progress,
        ColorMapping::interpolate(
            &[0.0, 1.0],
            &[ColorRgba::rgb(59, 130, 246), ColorRgba::rgb(16, 185, 129)],
            Extrapolation::Clamp,
        ),
    );

    Node::new()
        .style(TypedStyle::col().width_px(320.0).height_px(180.0).border_radius(20.0))
        .shader(
            ShaderView::preset(ShaderPreset::AuroraGlow)
                .uniform_float("uProgress", 0.0)
                .uniform_color("uAccent", ColorRgba::rgb(59, 130, 246))
                .clip_to_bounds(true),
        )
        .motion_param("uProgress", progress)
        .motion_param_color("uAccent", accent)
        .on_press(move |_| {
            let target = if progress.get() > 0.5 { 0.0 } else { 1.0 };
            progress.animate(with_spring(target, SpringSpec::snappy()));
        })
        .child(Text("Toggle focus glow"))
}
// endregion: motion_param_shader
