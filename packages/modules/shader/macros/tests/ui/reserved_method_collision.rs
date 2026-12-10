use nativeview_shader_macros::shader;

shader! {
    pub struct ReservedMethodShader;
    source = r#"
        struct Uniforms {
            timeS: f32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;

        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(u.timeS, 0.0, 0.0, 1.0);
        }
    "#;
}

fn main() {}
