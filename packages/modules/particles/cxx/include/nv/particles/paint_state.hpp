// Shared per-node state manager for `nv.particles` desktop `PaintComponent`s (Windows Direct2D,
// GTK4, Qt 6): decodes dirty `Particles` rows, steps `ParticlePool`, and reports `has_live_nodes()`
// for 0 Hz idle when all particles expire.
#pragma once

#include <nv/host/component_registry.hpp>
#include <nv/particles/pool.hpp>

#include <chrono>
#include <cstdint>
#include <span>
#include <unordered_map>

namespace nv::particles_cxx {

class ParticlesPaintState final {
 public:
  struct Entry {
    ParticleConfig config{};
    ParticlePool pool;
    std::chrono::steady_clock::time_point last_tick{};
    bool has_tick = false;
    bool active_cache = false;

    explicit Entry(uint32_t node_id) noexcept : pool(static_cast<uint64_t>(node_id)) {}
  };

  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     host::PaintInvalidator invalidator, bool full) {
    if (full) {
      std::unordered_map<uint32_t, Entry> next;
      const uint32_t rows = table.row_count();
      for (uint32_t r = 0; r < rows; ++r) {
        const uint32_t owner = table.owner(r);
        if (owner == 0u) continue;
        auto it = entries_.find(owner);
        if (it != entries_.end()) {
          it->second.config = decode_config(table, r);
          auto [ins, _] = next.emplace(owner, std::move(it->second));
          mark_dirty_if_needed(ins->second, owner, invalidator);
        } else {
          auto [ins, _] = next.emplace(owner, Entry(owner));
          ins->second.config = decode_config(table, r);
          mark_dirty_if_needed(ins->second, owner, invalidator);
        }
      }
      entries_.swap(next);
      return;
    }

    for (const uint32_t id : detached_owners) {
      entries_.erase(id);
    }
    for (const uint32_t id : dirty_owners) {
      const int32_t idx = scene.resolve(id);
      const int32_t row = idx > 0 ? scene.row_of(table, static_cast<uint32_t>(idx)) : -1;
      if (row < 0) {
        entries_.erase(id);
        continue;
      }
      auto it = entries_.find(id);
      if (it == entries_.end()) {
        it = entries_.emplace(id, Entry(id)).first;
      }
      it->second.config = decode_config(table, static_cast<uint32_t>(row));
      mark_dirty_if_needed(it->second, id, invalidator);
    }
  }

  [[nodiscard]] Entry* step_for_paint(uint32_t node_id, float w, float h) noexcept {
    auto it = entries_.find(node_id);
    if (it == entries_.end()) return nullptr;
    Entry& e = it->second;
    const bool bursted = e.pool.sync_config(e.config, w, h);
    const auto now = std::chrono::steady_clock::now();
    float dt_s = 0.016f;
    if (e.has_tick && !bursted) {
      dt_s = std::chrono::duration<float>(now - e.last_tick).count();
    }
    e.last_tick = now;
    e.has_tick = true;
    e.active_cache = e.pool.step(e.config, dt_s, w, h);
    if (!e.active_cache) {
      e.has_tick = false;
    }
    return &e;
  }

  [[nodiscard]] bool has_live_nodes() const noexcept {
    for (const auto& [_, e] : entries_) {
      if (e.active_cache || e.pool.is_active()) return true;
      if (!e.config.paused() &&
          (e.config.mode == EmissionMode::Stream && e.config.birth_rate > 0.0f)) {
        return true;
      }
    }
    return false;
  }

  void invalidate_live_nodes(host::PaintInvalidator invalidator) const noexcept {
    for (const auto& [id, e] : entries_) {
      if (e.active_cache || e.pool.is_active()) {
        invalidator.invalidate(id);
      }
    }
  }

  void clear() noexcept { entries_.clear(); }
  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }

 private:
  static void mark_dirty_if_needed(Entry& e, uint32_t owner,
                                   host::PaintInvalidator invalidator) noexcept {
    if (!e.config.paused() &&
        ((e.config.mode == EmissionMode::Stream && e.config.birth_rate > 0.0f) ||
         e.config.burst_seq > 0u)) {
      e.active_cache = true;
      invalidator.invalidate(owner);
    }
  }

  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::particles_cxx
