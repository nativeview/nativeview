// `nv.particles` GTK4 standalone Cairo renderer (`paint_particles_cairo`, `GtkParticlesView`)
// and thin `GtkPaintComponent` Scene Adapter (`nv::particles_gtk`).
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/particles/paint_state.hpp>
#include <nv/particles/player.hpp>

#include <memory>

typedef struct _cairo cairo_t;

namespace nv::particles_gtk {

/// Renders active particles from `pool` onto a Cairo context at `(x, y, w, h)`.
/// Usable standalone in any GTK4 `GtkDrawingArea` / `GtkSnapshot` without `NvGtkHost`.
bool paint_particles_cairo(cairo_t* cr, const particles_cxx::ParticlePool& pool,
                           const particles_cxx::ParticleConfig& config, float x, float y, float w,
                           float h) noexcept;

/// Standalone GTK4/Cairo particle emitter wrapping `ParticlesPlayer` + `paint_particles_cairo`.
class GtkParticlesView final {
 public:
  explicit GtkParticlesView(
      particles_cxx::ParticleConfig config = particles_cxx::ParticleConfig::confetti(),
      uint64_t salt = 0u) noexcept
      : player_(config, salt) {}

  [[nodiscard]] particles_cxx::ParticlesPlayer& player() noexcept { return player_; }
  [[nodiscard]] const particles_cxx::ParticlesPlayer& player() const noexcept { return player_; }

  uint32_t fire_burst(float w = 0.0f, float h = 0.0f) noexcept { return player_.fire_burst(w, h); }

  /// Advances by wall clock and paints onto `cr`. Returns `true` while another frame is needed.
  bool step_and_paint(cairo_t* cr, float x, float y, float w, float h) {
    const bool active = player_.step_now(w, h);
    paint_particles_cairo(cr, player_.pool(), player_.config(), x, y, w, h);
    return active;
  }

 private:
  particles_cxx::ParticlesPlayer player_;
};

class GtkParticlesPaintComponent final : public nv::gtk::GtkPaintComponent {
 public:
  GtkParticlesPaintComponent() noexcept = default;
  ~GtkParticlesPaintComponent() noexcept override = default;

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

  bool paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id,
             const NvLayoutRect& content_rect) override;

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override {}
  void on_memory_pressure(NvMemoryPressureLevel) noexcept override {}

 private:
  particles_cxx::ParticlesPaintState state_;
};

[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_particles_paint_component();

}  // namespace nv::particles_gtk
