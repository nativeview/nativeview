use nativeview_shader_macros::shader;

shader! {
    pub struct CollidingUniformShader;
    source = r#"
        struct Uniforms {
            uTint: vec4<f32>,
            uTintColor: f32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(u.uTint.rgb * u.uTintColor, 1.0);
        }
    "#;
}

fn main() {}
