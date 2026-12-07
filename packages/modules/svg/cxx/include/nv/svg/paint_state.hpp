// Shared per-node SVG picture snapshot cache for `nv.svg` `PaintComponent` adapters
// (GTK4, Qt Widgets/Quick, Windows D2D).
#pragma once

#include "svg.hpp"

#include <nv/host/component_registry.hpp>

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <unordered_map>
#include <vector>

namespace nv::svg {

class SvgPaintState {
 public:
  struct Entry {
    uint32_t resource_id = 0u;
    std::optional<uint32_t> tint;
    bool has_current_color = false;
    bool mirror = false;
    std::vector<uint8_t> bytes;
  };

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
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
      const uint32_t pic_id = table.resource(*row, NV_TABLE_SVG_PICTURE).value_or(0u);
      const auto raw_tint = table.color(*row, NV_TABLE_SVG_TINT);
      binder.set_one(nid, pic_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      const bool id_changed = inserted || e.resource_id != pic_id;
      e.resource_id = pic_id;
      bool bytes_changed = false;
      if (id_changed || force_reread) {
        const std::span<const uint8_t> bytes = resources.get(pic_id, kSvgPictureKind);
        if (inserted || !std::ranges::equal(bytes, e.bytes)) {
          e.bytes.assign(bytes.begin(), bytes.end());
          const auto vr = picture::validate(e.bytes);
          e.has_current_color =
              vr.ok() &&
              ((vr.seen_flags & (picture::kPaintFillCurrentColor | picture::kPaintStrokeCurrentColor)) != 0u);
          bytes_changed = true;
        }
      }
      std::optional<uint32_t> next_tint;
      if (e.has_current_color) {
        next_tint = raw_tint ? std::optional<uint32_t>(raw_tint->packed)
                             : std::optional<uint32_t>(host::resolve_inherited_text_color(scene, tables, idx));
      }
      const bool retint = !inserted && e.tint != next_tint;
      e.tint = next_tint;
      const bool next_mirror = table.boolean(*row, NV_TABLE_SVG_MIRROR_DIRECTIONAL) && scene.is_rtl(idx);
      const bool mirror_changed = !inserted && e.mirror != next_mirror;
      e.mirror = next_mirror;
      if (inserted || bytes_changed || retint || mirror_changed) {
        invalidator.invalidate(nid);
      }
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

}  // namespace nv::svg
