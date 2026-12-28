// Shared per-node snapshot state, animation clock tracking, and bounded LRU surface cache for
// `nv.shader` desktop `PaintComponent` adapters (GTK4, Qt 6, Windows Direct2D).
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <list>
#include <optional>
#include <span>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

#include <nv/host/clock.hpp>
#include <nv/host/component_registry.hpp>
#include <nv/paint_helpers.hpp>

#include "animation.hpp"
#include "nv_shader_policy.generated.h"
#include "source.hpp"
#include "uniform_packer.hpp"
#include "uniforms.hpp"

namespace nv::shader_cxx {

/// Default maximum cached rasterized shader surfaces per desktop `PaintComponent`.
inline constexpr size_t kDefaultSurfaceCacheMaxEntries = 64u;
/// Default byte budget for cached rasterized shader surfaces (16 MiB).
inline constexpr size_t kDefaultSurfaceCacheMaxBytes = 16u * 1024u * 1024u;
/// Maximum raster width/height per axis to guard against runaway allocations on huge surfaces.
inline constexpr uint32_t kMaxShaderRasterDim = NV_MAX_SHADER_RASTER_DIM;
/// Time quantization frequency in Hz (exact for 0.05s, 0.1s, 0.25s, 0.5s, 1.0s and 60fps steps).
inline constexpr double kTimeQuantizeHz = 60.0;
inline constexpr uint32_t kFrameIntervalMs = static_cast<uint32_t>(1000.0 / kTimeQuantizeHz);

/// Quantizes `time_s` into deterministic 60 Hz cache buckets (overflow-safe).
[[nodiscard]] inline int64_t quantize_time_s(float time_s) noexcept {
  const float t = sanitize_f32(time_s);
  constexpr double kMaxBucket = 1e15;
  const double scaled = std::clamp(static_cast<double>(t) * kTimeQuantizeHz, -kMaxBucket, kMaxBucket);
  return static_cast<int64_t>(std::llround(scaled));
}

/// Converts a quantized bucket back to seconds for deterministic rendering.
[[nodiscard]] inline float dequantize_time_s(int64_t bucket) noexcept {
  return sanitize_f32(static_cast<float>(static_cast<double>(bucket) / kTimeQuantizeHz));
}

/// Quantizes device pixel scale (`iScale`) into deterministic 1/1000th buckets for cache keys.
[[nodiscard]] inline uint32_t quantize_scale(float scale) noexcept {
  const float s = (std::isfinite(scale) && scale > 0.0f) ? sanitize_f32(scale) : 1.0f;
  const double scaled = std::clamp(static_cast<double>(s) * 1000.0, 1.0, 1e9);
  return static_cast<uint32_t>(std::llround(scaled));
}

/// Computes bounded integer raster dimensions `(w, h)` preserving aspect ratio when capped.
[[nodiscard]] inline std::pair<uint32_t, uint32_t> resolve_raster_dimensions(float logical_w, float logical_h,
                                                                             float scale = 1.0f) noexcept {
  if (!std::isfinite(logical_w) || !std::isfinite(logical_h) || logical_w <= 0.0f || logical_h <= 0.0f) {
    return {0u, 0u};
  }
  const float s = (std::isfinite(scale) && scale > 0.0f) ? std::clamp(scale, 1.0f, 4.0f) : 1.0f;
  double pw = std::ceil(static_cast<double>(logical_w) * static_cast<double>(s));
  double ph = std::ceil(static_cast<double>(logical_h) * static_cast<double>(s));
  const double max_dim = static_cast<double>(kMaxShaderRasterDim);
  if (pw > max_dim || ph > max_dim) {
    const double ratio = max_dim / std::max(pw, ph);
    pw = std::floor(pw * ratio);
    ph = std::floor(ph * ratio);
  }
  const auto w = static_cast<uint32_t>(std::clamp(pw, 1.0, max_dim));
  const auto h = static_cast<uint32_t>(std::clamp(ph, 1.0, max_dim));
  return {w, h};
}

/// Cache key identifying one rasterized shader surface.
struct ShaderSurfaceKey {
  uint8_t preset = 0u;
  uint64_t uniform_hash = 0u;
  int64_t quantized_time = 0;
  uint32_t width = 0u;
  uint32_t height = 0u;
  uint64_t source_hash = 0u;
  uint32_t quantized_scale = 1000u;

  friend constexpr bool operator==(const ShaderSurfaceKey&, const ShaderSurfaceKey&) noexcept = default;
};

struct ShaderSurfaceKeyHash {
  [[nodiscard]] size_t operator()(const ShaderSurfaceKey& k) const noexcept {
    host::Xxh64Hasher h(0u);
    h.update_u32(static_cast<uint32_t>(k.preset));
    h.update_u64(k.uniform_hash);
    h.update_u64(static_cast<uint64_t>(k.quantized_time));
    h.update_u32(k.width);
    h.update_u32(k.height);
    h.update_u64(k.source_hash);
    h.update_u32(k.quantized_scale);
    return static_cast<size_t>(h.digest());
  }
};

/// Bounded byte- and entry-budgeted O(1) LRU cache for toolkit raster surfaces (`cairo_surface_t*`,
/// `QImage`, `ID2D1Bitmap*`).
template <class SurfaceT, class DestroyFn>
class ShaderSurfaceCache {
 public:
  explicit ShaderSurfaceCache(size_t max_entries = kDefaultSurfaceCacheMaxEntries,
                              size_t max_bytes = kDefaultSurfaceCacheMaxBytes,
                              DestroyFn destroy = DestroyFn{}) noexcept
      : max_entries_(std::max<size_t>(1u, max_entries)),
        max_bytes_(std::max<size_t>(4096u, max_bytes)),
        destroy_(std::move(destroy)) {}

  ~ShaderSurfaceCache() noexcept { clear(); }

  ShaderSurfaceCache(const ShaderSurfaceCache&) = delete;
  ShaderSurfaceCache& operator=(const ShaderSurfaceCache&) = delete;

  [[nodiscard]] SurfaceT* find(const ShaderSurfaceKey& key) noexcept {
    const auto it = index_.find(key);
    if (it == index_.end()) return nullptr;
    lru_.splice(lru_.begin(), lru_, it->second);
    return &it->second->surface;
  }

  /// Inserts `surface` (consuming ownership) if it fits the byte budget, returning a pointer to
  /// the cached surface or `nullptr` if rejected/uninserted (destroying `surface` on rejection).
  [[nodiscard]] SurfaceT* insert(const ShaderSurfaceKey& key, SurfaceT surface, size_t byte_cost) {
    const size_t cost = std::max<size_t>(1u, byte_cost);
    if (cost > max_bytes_) {
      destroy_(surface);
      return nullptr;
    }
    if (const auto it = index_.find(key); it != index_.end()) {
      destroy_(it->second->surface);
      total_bytes_ -= it->second->byte_cost;
      it->second->surface = std::move(surface);
      it->second->byte_cost = cost;
      total_bytes_ += cost;
      lru_.splice(lru_.begin(), lru_, it->second);
      evict_to(max_entries_, max_bytes_);
      return &it->second->surface;
    }
    evict_to(max_entries_ - 1u, max_bytes_ - cost);
    lru_.push_front(Node{key, std::move(surface), cost});
    try {
      index_.emplace(key, lru_.begin());
    } catch (...) {
      destroy_(lru_.front().surface);
      lru_.pop_front();
      return nullptr;
    }
    total_bytes_ += cost;
    return &lru_.front().surface;
  }

  void trim_memory(NvMemoryPressureLevel level) noexcept {
    switch (level) {
      case NV_MEMORY_PRESSURE_MODERATE:
        evict_to(std::max<size_t>(1u, max_entries_ / 2u), max_bytes_ / 2u);
        break;
      case NV_MEMORY_PRESSURE_BACKGROUND:
      case NV_MEMORY_PRESSURE_CRITICAL:
      default:
        clear();
        break;
    }
  }

  void clear() noexcept {
    for (auto& node : lru_) destroy_(node.surface);
    index_.clear();
    lru_.clear();
    total_bytes_ = 0u;
  }

  [[nodiscard]] size_t size() const noexcept { return lru_.size(); }
  [[nodiscard]] bool empty() const noexcept { return lru_.empty(); }
  [[nodiscard]] size_t total_bytes() const noexcept { return total_bytes_; }
  [[nodiscard]] size_t max_entries() const noexcept { return max_entries_; }
  [[nodiscard]] size_t max_bytes() const noexcept { return max_bytes_; }

 private:
  struct Node {
    ShaderSurfaceKey key{};
    SurfaceT surface{};
    size_t byte_cost = 0u;
  };

  void evict_to(size_t target_entries, size_t target_bytes) noexcept {
    while (!lru_.empty() && (lru_.size() > target_entries || total_bytes_ > target_bytes)) {
      Node& tail = lru_.back();
      total_bytes_ -= tail.byte_cost;
      index_.erase(tail.key);
      destroy_(tail.surface);
      lru_.pop_back();
    }
  }

  size_t max_entries_ = kDefaultSurfaceCacheMaxEntries;
  size_t max_bytes_ = kDefaultSurfaceCacheMaxBytes;
  size_t total_bytes_ = 0u;
  DestroyFn destroy_{};
  std::list<Node> lru_;
  std::unordered_map<ShaderSurfaceKey, typename std::list<Node>::iterator, ShaderSurfaceKeyHash> index_;
};

/// Shared per-node snapshot state for `nv.shader` desktop `PaintComponent` adapters.
class ShaderPaintState {
 public:
  /// Pointer-stable per-node shader snapshot: `uniforms_view` and `source_view` borrow directly
  /// from `uniforms_bytes` / `source_bytes` and are always reset before mutating those buffers.
  struct Entry {
    ShaderRow row{};
    float border_radius = 0.0f;
    uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
    std::vector<uint8_t> uniforms_bytes;
    std::optional<ShaderUniformsView> uniforms_view;
    uint64_t uniforms_hash = 0u;
    std::vector<NvParamOverride> param_overrides;
    uint64_t effective_uniforms_hash = 0u;
    std::vector<uint8_t> source_bytes;
    std::optional<ShaderSourceView> source_view;
    uint64_t source_hash = 0u;
    AnimationClock clock;

    [[nodiscard]] ShaderUniformOverlay effective_uniforms() const noexcept {
      return ShaderUniformOverlay(uniforms_view ? &*uniforms_view : nullptr, param_overrides);
    }

    void sync_clock(bool reduced, uint64_t now_ms) noexcept {
      clock.sync(row.time_s, row.flags.animate(), row.flags.is_running(), reduced, now_ms);
    }

    Entry() = default;
    Entry(const Entry&) = delete;
    Entry& operator=(const Entry&) = delete;
    Entry(Entry&&) = delete;
    Entry& operator=(Entry&&) = delete;

    [[nodiscard]] float resolved_time_s(uint64_t now_ms) const noexcept {
      return clock.time(now_ms);
    }

    [[nodiscard]] float clamped_radius(float w, float h) const noexcept {
      if (!row.flags.clip_to_bounds() || !std::isfinite(border_radius) || border_radius <= 0.0f) return 0.0f;
      return std::min(border_radius, 0.5f * std::min(w, h));
    }
  };

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
    prepare_batch_at(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                     invalidator, full, host::steady_now_ms());
  }

  /// Deterministic-clock variant of `prepare_batch` (also used directly by unit tests).
  void prepare_batch_at(const host::SceneReader& scene, const host::SceneTables& tables,
                        const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                        std::span<const uint32_t> detached_owners, std::span<const uint32_t> resource_dirty_owners,
                        host::ResourceBinder& binder, host::ResourceLookup resources,
                        host::PaintInvalidator invalidator, bool full, uint64_t now_ms) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      live_nodes_.erase(nid);
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = host::node_index(nid);
      const auto row_idx =
          (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row_idx) {
        drop_owner(nid);
        return;
      }
      const auto decoded_row = ShaderRow::from_table(table, *row_idx);
      if (!decoded_row) {
        drop_owner(nid);
        return;
      }

      std::array<uint32_t, 2u> res_ids{};
      size_t res_count = 0u;
      if (decoded_row->uniforms_id != 0u) res_ids[res_count++] = decoded_row->uniforms_id;
      if (decoded_row->source_id != 0u && decoded_row->source_id != decoded_row->uniforms_id) {
        res_ids[res_count++] = decoded_row->source_id;
      }
      if (res_count == 0u) {
        binder.clear(nid);
      } else {
        binder.set(nid, std::span<const uint32_t>(res_ids.data(), res_count));
      }

      float border_radius = 0.0f;
      uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
      if (const NvNodeRow* node_row = scene.row(idx)) {
        if (const host::RowRef vr = tables.visual.at(idx, *node_row); vr.present()) {
          const float br = vr.f32(NV_TABLE_VISUAL_BORDER_RADIUS);
          border_radius = (std::isfinite(br) && br > 0.0f) ? br : 0.0f;
          corner_curve = static_cast<uint8_t>(vr.bits(NV_TABLE_VISUAL_CORNER_CURVE));
        }
      }

      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      bool changed = inserted;

      const bool uniforms_id_changed = inserted || e.row.uniforms_id != decoded_row->uniforms_id;
      const bool source_id_changed = inserted || e.row.source_id != decoded_row->source_id;
      const bool row_changed = inserted || e.row.preset != decoded_row->preset ||
                               e.row.flags != decoded_row->flags ||
                               std::bit_cast<uint32_t>(e.row.time_s) != std::bit_cast<uint32_t>(decoded_row->time_s);
      if (row_changed || uniforms_id_changed || source_id_changed) {
        e.row = *decoded_row;
        changed = true;
      }

      if (std::bit_cast<uint32_t>(e.border_radius) != std::bit_cast<uint32_t>(border_radius) ||
          e.corner_curve != corner_curve) {
        e.border_radius = border_radius;
        e.corner_curve = corner_curve;
        changed = true;
      }

      if (uniforms_id_changed || force_reread) {
        const std::span<const uint8_t> bytes = resources.get(e.row.uniforms_id, kUniformsKind);
        if (inserted || !std::ranges::equal(bytes, e.uniforms_bytes)) {
          e.uniforms_view.reset();
          e.uniforms_hash = 0u;
          e.uniforms_bytes.assign(bytes.begin(), bytes.end());
          if (!e.uniforms_bytes.empty()) {
            e.uniforms_view = ShaderUniformsView::decode(e.uniforms_bytes);
            if (e.uniforms_view) e.uniforms_hash = e.uniforms_view->content_hash();
          }
          changed = true;
        }
      }

      if (source_id_changed || force_reread) {
        const std::span<const uint8_t> bytes = resources.get(e.row.source_id, kSourceKind);
        if (inserted || !std::ranges::equal(bytes, e.source_bytes)) {
          e.source_view.reset();
          e.source_hash = 0u;
          e.source_bytes.assign(bytes.begin(), bytes.end());
          if (!e.source_bytes.empty()) {
            e.source_view = ShaderSourceView::decode(e.source_bytes);
            if (e.source_view) e.source_hash = e.source_view->content_hash();
          }
          changed = true;
        }
      }

      const std::span<const NvParamOverride> ovs = scene.param_overrides_of(nid);
      static_assert(sizeof(NvParamOverride) == NV_PARAM_OVERRIDE_SIZE);
      const bool ovs_same = ovs.size() == e.param_overrides.size() &&
                            (ovs.empty() || std::memcmp(ovs.data(), e.param_overrides.data(),
                                                        ovs.size() * sizeof(NvParamOverride)) == 0);
      if (inserted || !ovs_same) {
        e.param_overrides.assign(ovs.begin(), ovs.end());
        changed = true;
      }
      if (changed) {
        e.effective_uniforms_hash = combine_uniforms_hash(e.uniforms_hash, hash_param_overrides(e.param_overrides));
      }

      e.sync_clock(reduced_, now_ms);
      if (e.row.flags.is_running()) live_nodes_.insert(nid);
      else live_nodes_.erase(nid);

      if (changed) invalidator.invalidate(nid);
    };

    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const Entry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  /// The cached `ShaderSourceView::content_hash()` tracked for `node_id` (0 if absent / preset).
  [[nodiscard]] uint64_t source_hash(uint32_t node_id) const noexcept {
    const Entry* e = find(node_id);
    return e != nullptr ? e->source_hash : 0u;
  }

  /// The attached SPIR-V module header of `node_id`, if present and valid.
  [[nodiscard]] std::optional<SpirvHeaderInfo> inspect_spirv(uint32_t node_id) const noexcept {
    const Entry* e = find(node_id);
    if (e == nullptr || !e->source_view.has_value()) return std::nullopt;
    return inspect_spirv_header(*e->source_view);
  }

  // Keep the authored live set while held. Toggling the preference requires no
  // table rebind, resource reads or set allocations.
  void set_reduced_motion(bool reduced, uint64_t now_ms = host::steady_now_ms()) noexcept {
    if (reduced_ == reduced) return;
    reduced_ = reduced;
    for (uint32_t nid : live_nodes_) {
      if (auto it = entries_.find(nid); it != entries_.end()) it->second.sync_clock(reduced_, now_ms);
    }
  }
  [[nodiscard]] const auto& animated_nodes() const noexcept { return live_nodes_; }
  [[nodiscard]] bool has_live_nodes() const noexcept { return !reduced_ && !live_nodes_.empty(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) const noexcept {
    if (reduced_) return;
    for (const uint32_t nid : live_nodes_) invalidator.invalidate(nid);
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept {
    entries_.clear();
    live_nodes_.clear();
  }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
  bool reduced_ = false;
  std::unordered_set<uint32_t> live_nodes_;
};

}  // namespace nv::shader_cxx
