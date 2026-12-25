// Shared per-node state manager for `nv.lottie` desktop `PaintComponent`s (Windows Direct2D,
// GTK4, Qt 6): binds `nv.res.lottie` + `nv.res.lottie_slots` resources, resolves inherited
// `Typography::color` and `LayoutDirection::Rtl`, steps `LottiePlaybackState`, evaluates into a
// reusable `LottieEvaluator`, and reports `has_live_nodes()` for 0 Hz idle at rest.
#pragma once

#include <nv/host/component_registry.hpp>
#include <nv/host/text_style.hpp>
#include <nv/lottie/player.hpp>

#include <cstdint>
#include <span>
#include <unordered_map>
#include <vector>

namespace nv::lottie_cxx {

inline constexpr host::Key64 kLottieAssetKind{NV_TABLE_LOTTIE_ASSET_RESOURCE_KIND};
inline constexpr host::Key64 kLottieSlotsKind{NV_TABLE_LOTTIE_SLOTS_RESOURCE_KIND};

inline LottieProps decode_config(const host::TableReader& table, uint32_t row) noexcept {
  LottieProps cfg{};
  cfg.playing = table.boolean(row, NV_TABLE_LOTTIE_PLAYING).value_or(cfg.playing);
  cfg.loop_mode = table.bits(row, NV_TABLE_LOTTIE_LOOP_MODE).value_or(cfg.loop_mode);
  cfg.fit = table.bits(row, NV_TABLE_LOTTIE_FIT).value_or(cfg.fit);
  cfg.flags = table.bits(row, NV_TABLE_LOTTIE_LOTTIE_FLAGS).value_or(cfg.flags);
  cfg.speed = table.f32(row, NV_TABLE_LOTTIE_SPEED).value_or(cfg.speed);
  cfg.progress = table.f32(row, NV_TABLE_LOTTIE_PROGRESS).value_or(cfg.progress);
  cfg.start_frame = table.f32(row, NV_TABLE_LOTTIE_START_FRAME).value_or(cfg.start_frame);
  cfg.end_frame = table.f32(row, NV_TABLE_LOTTIE_END_FRAME).value_or(cfg.end_frame);
  cfg.reduced_motion_frame =
      table.f32(row, NV_TABLE_LOTTIE_REDUCED_MOTION_FRAME).value_or(cfg.reduced_motion_frame);
  cfg.play_seq = table.bits(row, NV_TABLE_LOTTIE_PLAY_SEQ).value_or(cfg.play_seq);
  if (const auto tint = table.color(row, NV_TABLE_LOTTIE_TINT)) cfg.tint_rgba = tint->packed;
  return cfg;
}

class LottiePaintState final {
 public:
  struct Entry {
    uint32_t resource_id = 0u;
    uint32_t slots_id = 0u;
    LottiePlayer player{};
  };

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners,
                     host::ResourceBinder& binder, host::ResourceLookup resources,
                     host::PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    for (const uint32_t nid : detached_owners) drop_owner(nid);
    if (full && !entries_.empty()) {
      std::vector<uint32_t> stale;
      for (const auto& [nid, _] : entries_) {
        const uint32_t idx = host::node_index(nid);
        if (!scene.is_live(idx) || scene.node_id(idx) != nid || !table.row_of_node(idx).has_value()) {
          stale.push_back(nid);
        }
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
      const uint32_t res_id = table.bits(*row, NV_TABLE_LOTTIE_ASSET).value_or(0u);
      const uint32_t slots_id = table.bits(*row, NV_TABLE_LOTTIE_SLOTS).value_or(0u);
      uint32_t bound[2];
      size_t n_bound = 0;
      if (res_id != 0u) bound[n_bound++] = res_id;
      if (slots_id != 0u && slots_id != res_id) bound[n_bound++] = slots_id;
      if (n_bound == 0u) binder.clear(nid);
      else binder.set(nid, std::span<const uint32_t>(bound, n_bound));

      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      const LottieProps cfg = decode_config(table, *row);
      e.player.set_props(cfg);
      e.player.set_rtl(scene.is_rtl(idx));
      if (cfg.inherit_text_color() && !cfg.tint_rgba.has_value()) {
        e.player.set_inherited_text_color(
            host::resolve_inherited_text_color(scene, tables.typography, idx));
      } else {
        e.player.set_inherited_text_color(std::nullopt);
      }
      if (inserted || force_reread || e.resource_id != res_id ||
          (res_id != 0u && scene.resource_dirty(res_id))) {
        e.resource_id = res_id;
        if (res_id != 0u) e.player.set_asset(resources.get(res_id, kLottieAssetKind));
        else e.player.clear_asset();
      }
      if (inserted || force_reread || e.slots_id != slots_id ||
          (slots_id != 0u && scene.resource_dirty(slots_id))) {
        e.slots_id = slots_id;
        if (slots_id != 0u) e.player.set_slots(resources.get(slots_id, kLottieSlotsKind));
        else e.player.clear_slots();
      }
      invalidator.invalidate(nid);
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] LottiePlayer* step_for_paint(uint32_t node_id) {
    auto it = entries_.find(node_id);
    if (it == entries_.end() || !it->second.player.valid()) return nullptr;
    it->second.player.step_now();
    return &it->second.player;
  }

  [[nodiscard]] bool has_live_nodes() const noexcept {
    for (const auto& [_, e] : entries_) {
      if (e.player.is_active()) return true;
    }
    return false;
  }

  void invalidate_live_nodes(host::PaintInvalidator invalidator) const noexcept {
    for (const auto& [id, e] : entries_) {
      if (e.player.is_active()) invalidator.invalidate(id);
    }
  }

  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::lottie_cxx
