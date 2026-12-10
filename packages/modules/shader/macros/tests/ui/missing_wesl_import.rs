use nativeview_shader_macros::shader;

shader! {
    pub struct MissingImportShader;
    source = r#"
        import package::nonexistent::helper;

        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(helper(), 0.0, 0.0, 1.0);
        }
    "#;
}

fn main() {}
