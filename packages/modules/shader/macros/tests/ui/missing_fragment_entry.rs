use nativeview_shader_macros::shader;

shader! {
    pub struct ComputeOnlyShader;
    source = r#"
        @compute @workgroup_size(1)
        fn cs_main() {}
    "#;
}

fn main() {}
