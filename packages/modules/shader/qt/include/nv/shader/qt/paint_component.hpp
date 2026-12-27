// `nv.shader` Qt 6 `PaintComponent` plugin (`nv::shader_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <nv/qt/component.hpp>
#include <nv/shader/paint_state.hpp>
#include <nv/shader/qt/gl_renderer.hpp>

#include <QImage>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <vector>

namespace nv::shader_qt {

/// No-op deleter for value-owned `QImage` cache entries.
struct QImageDeleter {
  void operator()(QImage& image) const noexcept { image = QImage(); }
};

/// `nv.shader` Qt 6 `PaintComponent` backed by `nv::shader_cxx` and a bounded `QImage` LRU cache.
class QtShaderPaintComponent final : public nv::qt::QtPaintComponent {
 public:
  explicit QtShaderPaintComponent(size_t max_entries = shader_cxx::kDefaultSurfaceCacheMaxEntries,
                                  size_t max_bytes = shader_cxx::kDefaultSurfaceCacheMaxBytes) noexcept;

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

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;
  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override;

  /// Explicitly trims cached `QImage` surfaces according to OS memory pressure.
  void trim_memory(NvMemoryPressureLevel level) noexcept;

  /// Installs an optional SPIR-V custom shader renderer hook (e.g. Qt 6 RHI / `QShader`) and
  /// invalidates cached surfaces so subsequent paints reflect the updated renderer immediately.
  void set_spirv_render_hook(SpirvRenderHook hook) noexcept {
    spirv_hook_ = std::move(hook);
    cache_.clear();
  }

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
  [[nodiscard]] QImage rasterize_image(const shader_cxx::ShaderPaintState::Entry& entry, uint32_t w, uint32_t h,
                                       float time_s, float scale);

  shader_cxx::ShaderPaintState state_;
  shader_cxx::ShaderSurfaceCache<QImage, QImageDeleter> cache_;
  SpirvRenderHook spirv_hook_{};
  std::vector<uint32_t> spirv_scratch_{};
#if defined(QT_OPENGL_LIB)
  QtGlShaderRenderer gl_renderer_;
#endif
};

/// Factory creating the Qt 6 `nv.shader` `PaintComponent`.
[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_shader_paint_component();

}  // namespace nv::shader_qt
