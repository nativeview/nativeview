// `nv.shader` GTK4 `PaintComponent` plugin (`nv::shader_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/shader/paint_state.hpp>
#include <nv/shader/uniform_packer.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>

namespace nv::shader_gtk {

class GtkGlShaderRenderer;

/// Destructor functor for cached `cairo_surface_t*` entries.
struct CairoSurfaceDeleter {
  void operator()(cairo_surface_t*& surface) const noexcept {
    if (surface != nullptr) {
      cairo_surface_destroy(surface);
      surface = nullptr;
    }
  }
};

/// `nv.shader` GTK4 `PaintComponent` backed by `nv::shader_cxx` and a bounded `cairo_surface_t` LRU cache.
class GtkShaderPaintComponent final : public nv::gtk::GtkPaintComponent {
 public:
  explicit GtkShaderPaintComponent(size_t max_entries = shader_cxx::kDefaultSurfaceCacheMaxEntries,
                                   size_t max_bytes = shader_cxx::kDefaultSurfaceCacheMaxBytes) noexcept;
  ~GtkShaderPaintComponent() noexcept override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SHADER_DESC.key; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  uint32_t live_paint_interval_ms() const noexcept override { return shader_cxx::kFrameIntervalMs; }
  void set_reduced_motion(bool reduced) noexcept override { state_.set_reduced_motion(reduced); }
  [[nodiscard]] bool has_live_paint() const noexcept override { return state_.has_live_nodes(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override {
    state_.invalidate_live_nodes(invalidator);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override;

  bool paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;
  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override;

  /// Explicitly trims cached Cairo surfaces according to OS memory pressure.
  void trim_memory(NvMemoryPressureLevel level) noexcept;

  /// Returns the cached `ShaderSourceView::content_hash()` tracked for `node_id` (0 if absent/preset).
  [[nodiscard]] uint64_t tracked_source_hash(uint32_t node_id) const noexcept {
    return state_.source_hash(node_id);
  }

  /// Inspects the attached SPIR-V module header for `node_id`, if present and valid.
  [[nodiscard]] std::optional<shader_cxx::SpirvHeaderInfo> inspect_node_spirv(uint32_t node_id) const noexcept {
    return state_.inspect_spirv(node_id);
  }

  [[nodiscard]] size_t cached_surface_count() const noexcept { return cache_.size(); }
  [[nodiscard]] size_t cached_surface_bytes() const noexcept { return cache_.total_bytes(); }

 private:
  [[nodiscard]] cairo_surface_t* rasterize_surface(const shader_cxx::ShaderPaintState::Entry& entry, uint32_t w,
                                                   uint32_t h, float time_s, float scale) noexcept;

  shader_cxx::ShaderPaintState state_;
  shader_cxx::ShaderSurfaceCache<cairo_surface_t*, CairoSurfaceDeleter> cache_;
  std::unique_ptr<GtkGlShaderRenderer> gl_renderer_;
};

/// Factory creating the GTK4 `nv.shader` `PaintComponent`.
[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_shader_paint_component();

}  // namespace nv::shader_gtk
