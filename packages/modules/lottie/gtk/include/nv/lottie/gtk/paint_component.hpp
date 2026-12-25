// `nv.lottie` GTK4 `PaintComponent` (`nv::lottie_gtk`) painting via `GtkSnapshot` / Cairo.
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/lottie/paint_state.hpp>

#include <memory>

namespace nv::lottie_gtk {

class GtkLottiePaintComponent final : public nv::gtk::GtkPaintComponent {
 public:
  GtkLottiePaintComponent() noexcept = default;
  ~GtkLottiePaintComponent() noexcept override = default;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_LOTTIE_KEY; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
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
  lottie_cxx::LottiePaintState state_;
};

[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_lottie_paint_component();

}  // namespace nv::lottie_gtk
