use nativeview_shader_macros::include_shader;

include_shader! {
    pub struct MissingFileShader;
    path = "shaders/does_not_exist.wesl";
}

fn main() {}
