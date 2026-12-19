#import <nv/particles/apple/emitter_view.h>

#if !TARGET_OS_WATCH

#include <nv/host/bound_table.hpp>

namespace nv::particles::apple {

namespace {

class ParticlesTablePlugin final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_PARTICLES_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool uses_host_press_recognizer() const noexcept override { return false; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_PARTICLES_DESC);
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &) override {
    return [[NvAppleParticlesView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleParticlesView class]]) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    const uint32_t flags = row.bits(NV_TABLE_PARTICLES_PARTICLE_FLAGS);
    const uint32_t rawCount = row.bits(NV_TABLE_PARTICLES_COUNT);
    const uint32_t clampedCount =
        rawCount == 0u ? NV_PARTICLES_DEFAULT_COUNT
                       : (rawCount > NV_PARTICLES_MAX_POOL_CAPACITY ? NV_PARTICLES_MAX_POOL_CAPACITY : rawCount);
    const uint32_t rawPal = row.bits(NV_TABLE_PARTICLES_PALETTE_LEN);
    const uint32_t clampedPal =
        rawPal == 0u ? 1u
                     : (rawPal > NV_PARTICLES_MAX_PALETTE_COLORS ? NV_PARTICLES_MAX_PALETTE_COLORS : rawPal);

    NvAppleParticlesParams p{};
    p.shape = row.bits(NV_TABLE_PARTICLES_SHAPE);
    p.emitter_shape = row.bits(NV_TABLE_PARTICLES_EMITTER_SHAPE);
    p.mode = row.bits(NV_TABLE_PARTICLES_MODE);
    p.reduced_motion = (flags & NV_PARTICLES_FLAG_REDUCED_MOTION) != 0u;
    p.paused = (flags & NV_PARTICLES_FLAG_PAUSED) != 0u;
    p.clip_to_bounds = (flags & NV_PARTICLES_FLAG_CLIP_TO_BOUNDS) != 0u;
    p.burst_seq = row.bits(NV_TABLE_PARTICLES_BURST_SEQ);
    p.count = clampedCount;
    p.reduced_max_count = NV_PARTICLES_REDUCED_MOTION_MAX_COUNT;
    p.birth_rate = row.f32(NV_TABLE_PARTICLES_BIRTH_RATE);
    p.lifetime_ms = row.bits(NV_TABLE_PARTICLES_LIFETIME_MS);
    p.velocity = row.f32(NV_TABLE_PARTICLES_VELOCITY);
    p.spread_deg = row.f32(NV_TABLE_PARTICLES_SPREAD_DEG);
    p.direction_deg = row.f32(NV_TABLE_PARTICLES_DIRECTION_DEG);
    p.gravity = row.f32(NV_TABLE_PARTICLES_GRAVITY);
    p.drag = row.f32(NV_TABLE_PARTICLES_DRAG);
    p.spin_speed = row.f32(NV_TABLE_PARTICLES_SPIN_SPEED);
    p.scale = row.f32(NV_TABLE_PARTICLES_SCALE);
    p.origin_x = row.f32(NV_TABLE_PARTICLES_ORIGIN_X);
    p.origin_y = row.f32(NV_TABLE_PARTICLES_ORIGIN_Y);
    p.palette_len = clampedPal;
    p.palette[0] = row.color(NV_TABLE_PARTICLES_COLOR0).packed;
    p.palette[1] = row.color(NV_TABLE_PARTICLES_COLOR1).packed;
    p.palette[2] = row.color(NV_TABLE_PARTICLES_COLOR2).packed;
    p.palette[3] = row.color(NV_TABLE_PARTICLES_COLOR3).packed;
    p.palette[4] = row.color(NV_TABLE_PARTICLES_COLOR4).packed;
    p.palette[5] = row.color(NV_TABLE_PARTICLES_COLOR5).packed;
    p.base_opacity = ctx.view_data != nullptr ? ctx.view_data->style.opacity : 1.0f;
    p.visible = (ctx.view_data == nullptr || ctx.view_data->style.visible);

    [(NvAppleParticlesView *)view applyParticlesParams:p];
  }

 private:
  nv::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_particles_table_plugin() {
  return std::make_shared<ParticlesTablePlugin>();
}

}  // namespace nv::particles::apple

#endif
