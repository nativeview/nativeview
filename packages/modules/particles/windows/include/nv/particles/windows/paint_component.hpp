// `nv.particles` Windows Direct2D standalone renderer (`paint_particles_d2d`, `WinParticlesView`)
// and thin `WinPaintComponent` Scene Adapter (`nv::particles_windows`).
#pragma once

#include <nv/particles/paint_state.hpp>
#include <nv/particles/player.hpp>
#include <nv/windows/component.hpp>

#include <memory>

namespace nv::particles_windows {

/// Renders active particles from `pool` onto `ctx` at `(x, y, w, h)` without requiring `NvWinHost`.
bool paint_particles_d2d(nv::win::WinPaintContext& ctx, const particles_cxx::ParticlePool& pool,
                         const particles_cxx::ParticleConfig& config, float x, float y, float w,
                         float h) noexcept;

/// Standalone Windows Direct2D particle emitter wrapping `ParticlesPlayer` + `paint_particles_d2d`.
class WinParticlesView final {
 public:
  explicit WinParticlesView(
      particles_cxx::ParticleConfig config = particles_cxx::ParticleConfig::confetti(),
      uint64_t salt = 0u) noexcept
      : player_(config, salt) {}

  [[nodiscard]] particles_cxx::ParticlesPlayer& player() noexcept { return player_; }
  [[nodiscard]] const particles_cxx::ParticlesPlayer& player() const noexcept { return player_; }

  uint32_t fire_burst(float w = 0.0f, float h = 0.0f) noexcept { return player_.fire_burst(w, h); }

  /// Advances by wall clock and paints onto `ctx`. Returns `true` while another frame is needed.
  bool step_and_paint(nv::win::WinPaintContext& ctx, float x, float y, float w, float h) {
    const bool active = player_.step_now(w, h);
    paint_particles_d2d(ctx, player_.pool(), player_.config(), x, y, w, h);
    return active;
  }

 private:
  particles_cxx::ParticlesPlayer player_;
};

class WinParticlesPaintComponent final : public nv::win::WinPaintComponent {
 public:
  WinParticlesPaintComponent() noexcept = default;
  ~WinParticlesPaintComponent() noexcept override = default;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PARTICLES_KEY; }
  [[nodiscard]] bool has_live_paint() const noexcept override { return state_.has_live_nodes(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override {
    state_.invalidate_live_nodes(invalidator);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator,
                     bool full) override;

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id,
             const NvLayoutRect& content_rect) override;

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override {}
  void on_memory_pressure(NvMemoryPressureLevel) noexcept override {}

 private:
  particles_cxx::ParticlesPaintState state_;
};

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_particles_paint_component();

}  // namespace nv::particles_windows
