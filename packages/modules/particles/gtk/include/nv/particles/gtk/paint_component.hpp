// `nv.particles` GTK4 `PaintComponent` (`nv::particles_gtk`) painting via `GtkSnapshot` / Cairo.
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/particles/paint_state.hpp>

#include <memory>

namespace nv::particles_gtk {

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
