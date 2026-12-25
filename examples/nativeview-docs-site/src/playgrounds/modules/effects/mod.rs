//! Playgrounds of the effect modules (`glass`, `particles`, `shader`), in the `pg_effects` chunk.

mod glass;
mod particles;
mod shader;

use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const GLASS: u8 = 0;
const PARTICLES: u8 = 1;
const SHADER: u8 = 2;

define_split_view!(
    pg_effects_split,
    "pg_effects",
    |kind: u8| match kind {
        GLASS => AnyView::new(glass::ModuleGlassDemo::new()),
        PARTICLES => AnyView::new(particles::ModuleParticlesDemo::new()),
        SHADER => AnyView::new(shader::ModuleShaderDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_effects", |reg| {
            nativeview_slider_web::register(reg);
            nativeview_progress_web::register(reg);
            reg.register(nativeview_glass_web::GlassWebSystem::new())
                .register(nativeview_particles_web::ParticlesWebSystem::new())
                .register(nativeview_shader_web::ShaderWebSystem::new());
        });
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-glass", "Glass", glass::source())
            .with_description("Zoom the photo with the glass buttons, and move them apart until they separate.")
            .with_default_height(400),
        || pg_effects_split(GLASS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-particles", "Particles", particles::source())
            .with_description("Add money until the goal is reached, then try another preset.")
            .with_default_height(400),
        || pg_effects_split(PARTICLES),
    );
    reg.register_split(
        PlaygroundMeta::new("module-shader", "Shader", shader::source())
            .with_description("Switch the animated background of a weather header.")
            .with_default_height(360),
        || pg_effects_split(SHADER),
    );
}
