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

    NvAppleParticlesParams p{};
    p.shape = row.bits(NV_TABLE_PARTICLES_SHAPE);
    p.emitter_shape = row.bits(NV_TABLE_PARTICLES_EMITTER_SHAPE);
    p.mode = row.bits(NV_TABLE_PARTICLES_MODE);
    p.flags = row.bits(NV_TABLE_PARTICLES_PARTICLE_FLAGS);
    p.burst_seq = row.bits(NV_TABLE_PARTICLES_BURST_SEQ);
    p.count = row.bits(NV_TABLE_PARTICLES_COUNT);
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
    p.palette_len = row.bits(NV_TABLE_PARTICLES_PALETTE_LEN);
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
