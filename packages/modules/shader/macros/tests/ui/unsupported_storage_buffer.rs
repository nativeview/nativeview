use nativeview_shader_macros::shader;

shader! {
    pub struct StorageBufferShader;
    source = r#"
        @group(0) @binding(0) var<storage, read> buf: array<f32>;

        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(buf[0], 0.0, 0.0, 1.0);
        }
    "#;
}

fn main() {}
