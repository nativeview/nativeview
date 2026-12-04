// Shared per-node SVG picture snapshot cache for `nve.svg` `PaintComponent` adapters
// (GTK4, Qt Widgets/Quick, Windows D2D).
#pragma once

#include "svg.hpp"

#include <nve/host/component_registry.hpp>

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <unordered_map>
#include <vector>

namespace nve::svg {

class SvgPaintState {
 public:
  struct Entry {
    uint32_t resource_id = 0u;
    std::optional<uint32_t> tint;
    std::vector<uint8_t> bytes;
  };

  void prepare_batch(const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners, std::span<const uint32_t> resource_dirty_owners,
                     host::ResourceBinder& binder, host::ResourceLookup resources,
                     host::PaintInvalidator invalidator, void (*on_drop)(void*, uint32_t) noexcept = nullptr,
                     void* drop_ctx = nullptr) {
    const auto drop_owner = [&](uint32_t nid) {
      if (on_drop != nullptr) on_drop(drop_ctx, nid);
      binder.clear(nid);
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    for (const uint32_t nid : detached_owners) drop_owner(nid);
    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const auto row = table.row_of_node(host::node_index(nid));
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t pic_id = table.resource(*row, NVE_TABLE_SVG_PICTURE).value_or(0u);
      const auto raw_tint = table.color(*row, NVE_TABLE_SVG_TINT);
      const std::optional<uint32_t> tint = raw_tint ? std::optional<uint32_t>(raw_tint->packed) : std::nullopt;
      binder.set_one(nid, pic_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      const bool retint = !inserted && e.tint != tint;
      const bool id_changed = inserted || e.resource_id != pic_id;
      e.tint = tint;
      e.resource_id = pic_id;
      if (id_changed || force_reread) {
        const std::span<const uint8_t> bytes = resources.get(pic_id, kSvgPictureKind);
        if (inserted || retint || !std::ranges::equal(bytes, e.bytes)) {
          e.bytes.assign(bytes.begin(), bytes.end());
          invalidator.invalidate(nid);
        }
      } else if (retint) {
        invalidator.invalidate(nid);
      }
    };
    for (const uint32_t nid : dirty_owners) sync_owner(nid, false);
    for (const uint32_t nid : resource_dirty_owners) sync_owner(nid, true);
  }

  [[nodiscard]] const Entry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nve::svg
