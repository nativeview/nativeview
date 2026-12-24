// `nv.particles` Qt 6 standalone `QPainter` renderer (`paint_particles_qt`, `QtParticlesView`)
// and thin `QtPaintComponent` Scene Adapter (`nv::particles_qt`).
#pragma once

#include <nv/particles/paint_state.hpp>
#include <nv/particles/player.hpp>
#include <nv/qt/component.hpp>

#include <memory>

class QPainter;

namespace nv::particles_qt {

/// Renders active particles from `pool` onto `painter` at `(x, y, w, h)` without requiring `NvQtHost`.
bool paint_particles_qt(QPainter& painter, const particles_cxx::ParticlePool& pool,
                        const particles_cxx::ParticleConfig& config, float x, float y, float w,
                        float h);

/// Standalone Qt 6 particle emitter wrapping `ParticlesPlayer` + `paint_particles_qt`.
class QtParticlesView final {
 public:
  explicit QtParticlesView(
      particles_cxx::ParticleConfig config = particles_cxx::ParticleConfig::confetti(),
      uint64_t salt = 0u) noexcept
      : player_(config, salt) {}

  [[nodiscard]] particles_cxx::ParticlesPlayer& player() noexcept { return player_; }
  [[nodiscard]] const particles_cxx::ParticlesPlayer& player() const noexcept { return player_; }

  uint32_t fire_burst(float w = 0.0f, float h = 0.0f) noexcept { return player_.fire_burst(w, h); }

  /// Advances by wall clock and paints onto `painter`. Returns `true` while another frame is needed.
  bool step_and_paint(QPainter& painter, float x, float y, float w, float h) {
    const bool active = player_.step_now(w, h);
    paint_particles_qt(painter, player_.pool(), player_.config(), x, y, w, h);
    return active;
  }

 private:
  particles_cxx::ParticlesPlayer player_;
};

class QtParticlesPaintComponent final : public nv::qt::QtPaintComponent {
 public:
  QtParticlesPaintComponent() noexcept = default;
  ~QtParticlesPaintComponent() noexcept override = default;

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

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id,
             const NvLayoutRect& content_rect) override;

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override {}
  void on_memory_pressure(NvMemoryPressureLevel) noexcept override {}

 private:
  particles_cxx::ParticlesPaintState state_;
};

[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_particles_paint_component();

}  // namespace nv::particles_qt
