use nativeview_shader_macros::shader;

shader! {
    pub struct BrokenSyntaxShader;
    source = r#"
        @fragment
        fn fs_main( -> @location(0) vec4<f32> {
            return vec4<f32>(1.0);
        }
    "#;
}

fn main() {}
