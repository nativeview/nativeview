// Shared per-node draw-list snapshot cache for `nve.canvas` `PaintComponent` adapters
// (GTK4, Qt Widgets/Quick, Windows D2D).
#pragma once

#include "canvas.hpp"

#include <nve/host/component_registry.hpp>

#include <algorithm>
#include <cstdint>
#include <span>
#include <unordered_map>
#include <vector>

namespace nve::canvas {

class CanvasPaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full,
                     void (*on_drop)(void*, uint32_t) noexcept = nullptr, void* drop_ctx = nullptr) {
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
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t res_id = table.resource(*row, NVE_TABLE_CANVAS_DRAW_LIST).value_or(0u);
      binder.set_one(nid, res_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      const bool id_changed = inserted || e.resource_id != res_id;
      e.resource_id = res_id;
      if (id_changed || force_reread) {
        const std::span<const uint8_t> bytes = resources.get(res_id, kDrawListKind);
        if (inserted || !std::ranges::equal(bytes, e.bytes)) {
          e.bytes.assign(bytes.begin(), bytes.end());
          invalidator.invalidate(nid);
        }
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] std::span<const uint8_t> bytes_for(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? std::span<const uint8_t>{} : std::span<const uint8_t>(it->second.bytes);
  }

  void clear() noexcept { entries_.clear(); }

 private:
  struct Entry {
    uint32_t resource_id = 0u;
    std::vector<uint8_t> bytes;
  };
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nve::canvas
