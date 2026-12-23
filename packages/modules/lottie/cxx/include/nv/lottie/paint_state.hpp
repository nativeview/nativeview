// Shared per-node state manager for `nv.lottie` desktop `PaintComponent`s (Windows Direct2D,
// GTK4, Qt 6): binds `nv.res.lottie` resources, steps `LottiePlaybackState`, evaluates into a
// reusable `LottieEvaluator`, and reports `has_live_nodes()` for 0 Hz idle at rest.
#pragma once

#include <nv/host/component_registry.hpp>
#include <nv/lottie/evaluator.hpp>

#include <chrono>
#include <cstdint>
#include <cstring>
#include <span>
#include <unordered_map>
#include <vector>

namespace nv::lottie_cxx {

inline constexpr host::Key64 kLottieAssetKind{NV_TABLE_LOTTIE_ASSET_RESOURCE_KIND};

inline LottieConfig decode_config(const host::TableReader& table, uint32_t row) noexcept {
  LottieConfig cfg{};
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
  return cfg;
}

class LottiePaintState final {
 public:
  struct Entry {
    uint32_t resource_id = 0u;
    std::vector<uint32_t> words;
    LottieHeader header{};
    bool valid = false;
    LottieConfig config{};
    LottiePlaybackState playback{};
    LottieEvaluator evaluator{};
    std::chrono::steady_clock::time_point last_tick{};
    bool has_tick = false;
    bool active_cache = false;
  };

  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners,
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
      binder.set_one(nid, res_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;
      e.config = decode_config(table, *row);
      if (inserted || force_reread || e.resource_id != res_id || scene.resource_dirty(res_id)) {
        e.resource_id = res_id;
        e.words.clear();
        e.valid = false;
        if (res_id != 0u) {
          const std::span<const uint8_t> bytes = resources.get(res_id, kLottieAssetKind);
          if (bytes.size() >= NV_LOTTIE_HEADER_WORDS * 4u && (bytes.size() & 3u) == 0u) {
            e.words.resize(bytes.size() / 4u);
            std::memcpy(e.words.data(), bytes.data(), bytes.size());
            e.valid = parse_header(e.words, e.header);
          }
        }
      }
      e.active_cache = e.valid && e.playback.wants_tick(e.config, e.header);
      invalidator.invalidate(nid);
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] Entry* step_for_paint(uint32_t node_id) {
    auto it = entries_.find(node_id);
    if (it == entries_.end() || !it->second.valid) return nullptr;
    Entry& e = it->second;
    const auto now = std::chrono::steady_clock::now();
    float dt_s = 0.0f;
    if (e.has_tick) {
      dt_s = std::chrono::duration<float>(now - e.last_tick).count();
    }
    const PlaybackStep st = e.playback.step(e.config, e.header, dt_s);
    e.active_cache = st.active;
    if (st.active) {
      e.last_tick = now;
      e.has_tick = true;
    } else {
      e.has_tick = false;
    }
    e.evaluator.evaluate_frame(e.words, e.header, st.frame);
    return &e;
  }

  [[nodiscard]] bool has_live_nodes() const noexcept {
    for (const auto& [_, e] : entries_) {
      if (e.valid && (e.active_cache || e.playback.wants_tick(e.config, e.header))) return true;
    }
    return false;
  }

  void invalidate_live_nodes(host::PaintInvalidator invalidator) const noexcept {
    for (const auto& [id, e] : entries_) {
      if (e.valid && (e.active_cache || e.playback.wants_tick(e.config, e.header))) {
        invalidator.invalidate(id);
      }
    }
  }

  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::lottie_cxx
