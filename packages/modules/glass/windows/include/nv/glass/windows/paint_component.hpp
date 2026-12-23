// Thin Windows Direct2D `WinPaintComponent` Scene Adapter for `nv.glass`, delegating rendering
// and O(1) shared backdrop blur pyramid management to standalone `nv::glass_windows::GlassRenderer`.
#pragma once

#include <nv/glass/spec.hpp>
#include <nv/glass/windows/glass_renderer.hpp>
#include <nv/windows/component.hpp>

#include <cstdint>
#include <memory>

namespace nv::glass_windows {

class WinGlassPaintComponent final : public nv::win::WinPaintComponent {
 public:
  WinGlassPaintComponent() noexcept = default;
  ~WinGlassPaintComponent() noexcept override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GLASS_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override;

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;
  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override;

  [[nodiscard]] size_t tracked_node_count() const noexcept { return state_.size(); }
  [[nodiscard]] uint64_t pyramid_build_count() const noexcept { return renderer_.pyramid_build_count(); }

 private:
  glass_cxx::GlassPaintState state_;
  GlassRenderer renderer_;
};

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_glass_paint_component();

}  // namespace nv::glass_windows
