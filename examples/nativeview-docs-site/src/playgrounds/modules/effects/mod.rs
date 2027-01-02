//! Playgrounds of the effect modules (`adaptive-paint`, `glass`, `paint-effects`, `particles`, `shader`), in the `pg_effects` chunk.

mod adaptive_paint;
mod glass;
#[path = "paint.rs"]
mod paint_effects;
mod particles;
mod shader;

use crate::playgrounds::source::demo_source;
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_view::{AnyView, define_split_view};

const GLASS: u8 = 0;
const PARTICLES: u8 = 1;
const SHADER: u8 = 2;
const PAINT_EFFECTS: u8 = 3;
const ADAPTIVE_PAINT: u8 = 4;

define_split_view!(
    pg_effects_split,
    "pg_effects",
    |kind: u8| match kind {
        GLASS => AnyView::new(glass::ModuleGlassDemo::new()),
        PARTICLES => AnyView::new(particles::ModuleParticlesDemo::new()),
        SHADER => AnyView::new(shader::ModuleShaderDemo::new()),
        PAINT_EFFECTS => AnyView::new(paint_effects::ModulePaintEffectsDemo::new()),
        ADAPTIVE_PAINT => AnyView::new(adaptive_paint::ModuleAdaptivePaintDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_effects", |reg| {
            nativeview_slider_web::register(reg);
            nativeview_progress_web::register(reg);
            nativeview_checkbox_web::register(reg);
            nativeview_adaptive_paint_web::register(reg);
            nativeview_paint_effects_web::register_paint_effects_web(reg);
            reg.register(nativeview_glass_web::GlassWebSystem::new())
                .register(nativeview_particles_web::ParticlesWebSystem::new())
                .register(nativeview_shader_web::ShaderWebSystem::new());
        });
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-adaptive-paint", "Adaptive Paint", demo_source(adaptive_paint::FILE))
            .with_description("Show a notice in light and in dark surroundings.")
            .with_default_height(320),
        || pg_effects_split(ADAPTIVE_PAINT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-glass", "Glass", demo_source(glass::FILE))
            .with_description("Zoom the photo with the glass buttons and switch the kind of glass.")
            .with_default_height(400),
        || pg_effects_split(GLASS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-paint-effects", "Paint Effects", demo_source(paint_effects::FILE))
            .with_description("Switch the pattern behind an empty page and its fade.")
            .with_default_height(400),
        || pg_effects_split(PAINT_EFFECTS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-particles", "Particles", demo_source(particles::FILE))
            .with_description("Add money until the goal is reached, then try another preset.")
            .with_default_height(400),
        || pg_effects_split(PARTICLES),
    );
    reg.register_split(
        PlaygroundMeta::new("module-shader", "Shader", demo_source(shader::FILE))
            .with_description("Switch the animated background of a weather header.")
            .with_default_height(360),
        || pg_effects_split(SHADER),
    );
}
