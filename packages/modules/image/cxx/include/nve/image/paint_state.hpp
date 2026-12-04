// Shared per-node `nve.image` snapshot state for desktop component adapters
// (GTK4, Qt Widgets/Quick, Windows D2D).
#pragma once

#include "nve/image/image_source.hpp"
#include "nve/image/nve_image_tables.generated.h"
#include "nve/media_fit/placement.hpp"

#include <nve/host/component_registry.hpp>

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nve::image {

class ImagePaintState {
 public:
  struct Entry {
    uint32_t resource_id = 0u;
    uint8_t fit = NVE_IMAGE_FIT_COVER;
    uint8_t sampling = NVE_IMAGE_SAMPLING_AUTO;
    std::optional<uint32_t> tint;
    bool has_source = false;
    bool is_url = false;
    std::string url;
    std::vector<uint8_t> encoded;
    std::string cache_key;

    [[nodiscard]] bool empty() const noexcept { return !has_source || (url.empty() && encoded.empty()); }

    [[nodiscard]] ImageSource source_view() const noexcept {
      return is_url ? ImageSource::from_url(url) : ImageSource::from_encoded(encoded);
    }
  };

  using DropCallback = void (*)(void* ctx, uint32_t node_id) noexcept;
  using UpdateCallback = void (*)(void* ctx, uint32_t node_id, const Entry& entry, bool source_changed,
                                  bool visual_changed);

  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full,
                     DropCallback on_drop = nullptr, void* drop_ctx = nullptr,
                     UpdateCallback on_update = nullptr, void* update_ctx = nullptr) {
    const auto drop_owner = [&](uint32_t nid) {
      if (on_drop != nullptr) on_drop(drop_ctx, nid);
      binder.clear(nid);
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    const auto is_live_owner = [&](uint32_t nid) noexcept {
      const uint32_t idx = host::node_index(nid);
      return scene.is_live(idx) && scene.node_id(idx) == nid && table.row_of_node(idx).has_value();
    };
    for (const uint32_t nid : detached_owners) drop_owner(nid);
    if (full && !entries_.empty()) {
      std::vector<uint32_t> stale;
      for (const auto& [nid, _] : entries_) {
        if (!is_live_owner(nid)) stale.push_back(nid);
      }
      for (const uint32_t nid : stale) drop_owner(nid);
    }
    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = host::node_index(nid);
      const auto row =
          (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t src_id = table.resource(*row, NVE_TABLE_IMAGE_SRC).value_or(0u);
      const uint8_t fit = static_cast<uint8_t>(table.bits(*row, NVE_TABLE_IMAGE_FIT).value_or(0u));
      const uint8_t sampling =
          static_cast<uint8_t>(table.bits(*row, NVE_TABLE_IMAGE_SAMPLING).value_or(0u));
      const auto raw_tint = table.color(*row, NVE_TABLE_IMAGE_TINT);
      const std::optional<uint32_t> tint =
          raw_tint ? std::optional<uint32_t>(raw_tint->packed) : std::nullopt;

      binder.set_one(nid, src_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      const bool props_changed = !inserted && (e.fit != fit || e.sampling != sampling || e.tint != tint);
      const bool tint_changed = !inserted && (e.tint != tint);
      const bool id_changed = inserted || e.resource_id != src_id;
      e.resource_id = src_id;
      e.fit = fit;
      e.sampling = sampling;
      e.tint = tint;

      bool source_changed = false;
      if (id_changed || force_reread) {
        const std::span<const uint8_t> wire = resources.get(src_id, kImageSrcKind);
        const std::optional<ImageSource> decoded = decode_image_src(wire);
        if (!decoded || (decoded->url.empty() && decoded->encoded.empty())) {
          if (e.has_source) {
            e.has_source = false;
            e.is_url = false;
            e.url.clear();
            e.encoded.clear();
            e.cache_key.clear();
            source_changed = true;
          }
        } else if (decoded->is_url()) {
          if (!e.has_source || !e.is_url || e.url != decoded->url) {
            e.has_source = true;
            e.is_url = true;
            e.url.assign(decoded->url);
            e.encoded.clear();
            e.cache_key = image_cache_key(*decoded);
            source_changed = true;
          }
        } else {
          std::string next_key = image_cache_key(*decoded);
          if (!e.has_source || e.is_url || e.cache_key != next_key ||
              !std::ranges::equal(decoded->encoded, e.encoded)) {
            e.has_source = true;
            e.is_url = false;
            e.url.clear();
            e.encoded.assign(decoded->encoded.begin(), decoded->encoded.end());
            e.cache_key = std::move(next_key);
            source_changed = true;
          }
        }
      }

      const bool visual_changed = inserted || props_changed || source_changed;
      if (on_update != nullptr && (visual_changed || tint_changed)) {
        on_update(update_ctx, nid, e, inserted || source_changed, visual_changed);
      }
      if (visual_changed) invalidator.invalidate(nid);
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const Entry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nve::image
