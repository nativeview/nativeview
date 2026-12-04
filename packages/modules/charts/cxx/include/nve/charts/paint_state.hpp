// Shared per-node snapshot cache for `nve.chart` `PaintComponent` adapters
// (GTK4, Qt Widgets/Quick, Windows D2D), reusing `nve_charts_cxx` (`chart_model.hpp`).
#pragma once

#include "chart_model.hpp"

#include <nve/host/component_registry.hpp>
#include <nve/paint_helpers.hpp>

#include <algorithm>
#include <array>
#include <cstdint>
#include <span>
#include <string>
#include <unordered_map>
#include <vector>

namespace nve::charts {

class ChartPaintState {
 public:
  struct Entry {
    uint32_t spec_id = 0u;
    uint32_t palette_id = 0u;
    std::string title;
    std::string aria_label;
    std::vector<uint8_t> spec_bytes;
    std::vector<uint8_t> palette_bytes;
    ChartPalette palette = kDefaultDarkPalette;
  };

  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t spec_id = table.resource(*row, NVE_TABLE_CHART_SPEC).value_or(0u);
      const uint32_t palette_id = table.resource(*row, NVE_TABLE_CHART_PALETTE).value_or(0u);

      std::array<uint32_t, 2u> res_ids{};
      size_t res_count = 0u;
      if (spec_id != 0u) res_ids[res_count++] = spec_id;
      if (palette_id != 0u && palette_id != spec_id) res_ids[res_count++] = palette_id;
      if (res_count == 0u) {
        binder.clear(nid);
      } else {
        binder.set(nid, std::span<const uint32_t>(res_ids.data(), res_count));
      }

      std::string next_title;
      if (const auto span = table.str(*row, NVE_TABLE_CHART_TITLE); span && span->len > 0u) {
        if (const auto sv = scene.text(span->offset, span->len)) next_title.assign(sv->begin(), sv->end());
      }
      std::string next_aria;
      if (const auto span = table.str(*row, NVE_TABLE_CHART_ARIA_LABEL); span && span->len > 0u) {
        if (const auto sv = scene.text(span->offset, span->len)) next_aria.assign(sv->begin(), sv->end());
      }

      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      bool changed = inserted;
      if (e.title != next_title) {
        e.title = std::move(next_title);
        changed = true;
      }
      if (e.aria_label != next_aria) {
        e.aria_label = std::move(next_aria);
        changed = true;
      }

      const bool spec_id_changed = inserted || e.spec_id != spec_id;
      e.spec_id = spec_id;
      if (spec_id_changed || force_reread) {
        const std::span<const uint8_t> bytes = resources.get(spec_id, kChartSpecKind);
        if (inserted || !std::ranges::equal(bytes, e.spec_bytes)) {
          e.spec_bytes.assign(bytes.begin(), bytes.end());
          changed = true;
        }
      }

      const bool pal_id_changed = inserted || e.palette_id != palette_id;
      e.palette_id = palette_id;
      if (pal_id_changed || force_reread) {
        const std::span<const uint8_t> pbytes = resources.get(palette_id, kChartPaletteKind);
        if (inserted || !std::ranges::equal(pbytes, e.palette_bytes)) {
          e.palette_bytes.assign(pbytes.begin(), pbytes.end());
          e.palette = decode_palette(e.palette_bytes).value_or(kDefaultDarkPalette);
          changed = true;
        }
      }

      if (changed) invalidator.invalidate(nid);
    };

    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const Entry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nve::charts
