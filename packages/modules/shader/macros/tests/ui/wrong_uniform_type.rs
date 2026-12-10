use nativeview_shader_macros::shader;

shader! {
    pub struct TypedUniformShader;
    source = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            uSpeed: f32,
            uTint: vec4<f32>,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(u.uTint.rgb * u.uSpeed, 1.0);
        }
    "#;
}

fn main() {
    let _view = TypedUniformShader::view()
        .u_speed("not-a-float")
        .into_view();
}
