// NV host runtime: RV2-hardened per-`table_key` leaf-measurer binder shared across GTK4, Qt 6
// (Widgets + Quick), and Windows hosts. Keeps registered plugin owners alive via `shared_ptr` until
// the runtime swaps or clears the C ABI callback (leaking on failed clear rather than risking UAF).
#pragma once

#include <cstdint>
#include <memory>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

#include "../runtime_session.hpp"

namespace nv::host {

inline void pin_unreleased_leaf_measurer_owner(std::shared_ptr<const void> owner) noexcept {
  if (!owner) return;
  try {
    static auto* mu = new std::mutex();
    static auto* pinned = new std::vector<std::shared_ptr<const void>>();
    std::lock_guard<std::mutex> lock(*mu);
    pinned->push_back(std::move(owner));
  } catch (...) {
  }
}

class LeafMeasurerBinder {
 public:
  struct Source {
    std::shared_ptr<const void> owner;
    NvRuntimeMeasureLeafFn fn = nullptr;
    void* ctx = nullptr;

    [[nodiscard]] bool active() const noexcept { return owner != nullptr && fn != nullptr && ctx != nullptr; }
  };

  /// Updates the `native` or `paint` source for `table_key` (preferring `native` when both supply a
  /// measurer) and registers/clears on `session` BEFORE releasing any previously registered owner.
  [[nodiscard]] bool sync_source(RuntimeSession* session, uint64_t table_key, bool is_native, Source next) {
    if (table_key == 0u) return false;
    auto it = slots_.find(table_key);
    const Source existing_native = it != slots_.end() ? it->second.native : Source{};
    const Source existing_paint = it != slots_.end() ? it->second.paint : Source{};
    const Source existing_active = it != slots_.end() ? it->second.active : Source{};
    const Source desired =
        is_native ? (next.active() ? next : existing_paint) : (existing_native.active() ? existing_native : next);

    if (session != nullptr && session->valid()) {
      if (desired.active()) {
        if (existing_active.fn != desired.fn || existing_active.ctx != desired.ctx) {
          if (session->set_leaf_measurer(table_key, desired.fn, desired.ctx) != NV_RUNTIME_OK) return false;
          slots_[table_key].active = desired;
        }
      } else if (existing_active.active()) {
        const auto st = session->clear_leaf_measurer(table_key);
        if (st != NV_RUNTIME_OK) pin_unreleased_leaf_measurer_owner(existing_active.owner);
        if (auto cur = slots_.find(table_key); cur != slots_.end()) cur->second.active = {};
      }
    } else if (!desired.active() && existing_active.active()) {
      pin_unreleased_leaf_measurer_owner(existing_active.owner);
      if (auto cur = slots_.find(table_key); cur != slots_.end()) cur->second.active = {};
    }

    it = slots_.find(table_key);
    if (next.active() || it != slots_.end()) {
      Slot& slot = it != slots_.end() ? it->second : slots_[table_key];
      (is_native ? slot.native : slot.paint) = std::move(next);
      if (!slot.native.active() && !slot.paint.active() && !slot.active.active()) {
        slots_.erase(table_key);
      }
    }
    return true;
  }

  /// Re-registers every active source onto a freshly created `session` (e.g. surface recreation).
  void bind_all(RuntimeSession& session) noexcept {
    if (!session.valid()) return;
    std::vector<uint64_t> keys;
    keys.reserve(slots_.size());
    for (const auto& [key, _] : slots_) keys.push_back(key);
    for (const uint64_t key : keys) {
      auto it = slots_.find(key);
      if (it == slots_.end()) continue;
      const Source desired = it->second.native.active() ? it->second.native : it->second.paint;
      if (desired.active() && session.set_leaf_measurer(key, desired.fn, desired.ctx) == NV_RUNTIME_OK) {
        if (auto cur = slots_.find(key); cur != slots_.end()) cur->second.active = desired;
      }
    }
  }

  /// Re-registers the currently active measurer for `table_key` so the runtime invalidates cached
  /// Taffy measurements for that table and schedules a relayout on the next tick.
  [[nodiscard]] bool invalidate_key(RuntimeSession& session, uint64_t table_key) noexcept {
    if (!session.valid() || table_key == 0u) return false;
    const auto it = slots_.find(table_key);
    if (it == slots_.end() || !it->second.active.active()) return false;
    const Source active = it->second.active;
    return session.set_leaf_measurer(table_key, active.fn, active.ctx) == NV_RUNTIME_OK;
  }

  /// Clears every bound leaf measurer from `session` (leaking owners on failed clear or invalid
  /// session rather than risking UAF). Keeps `native`/`paint` sources intact when `keep_sources` is true.
  void clear_from_session(RuntimeSession& session, bool keep_sources = false) noexcept {
    std::vector<uint64_t> keys;
    keys.reserve(slots_.size());
    for (const auto& [key, _] : slots_) keys.push_back(key);
    for (const uint64_t key : keys) {
      auto it = slots_.find(key);
      if (it == slots_.end() || !it->second.active.active()) continue;
      Source prev = std::move(it->second.active);
      it->second.active = {};
      if (!session.valid() || session.clear_leaf_measurer(key) != NV_RUNTIME_OK) {
        pin_unreleased_leaf_measurer_owner(std::move(prev.owner));
      }
    }
    if (!keep_sources) slots_.clear();
  }

  [[nodiscard]] size_t bound_count() const noexcept {
    size_t n = 0u;
    for (const auto& [_, slot] : slots_) {
      if (slot.active.active()) ++n;
    }
    return n;
  }

  [[nodiscard]] size_t slot_count() const noexcept { return slots_.size(); }

 private:
  struct Slot {
    Source native;
    Source paint;
    Source active;
  };

  std::unordered_map<uint64_t, Slot> slots_;
};

template <class Comp>
[[nodiscard]] inline uint32_t leaf_measure_component_trampoline(void* ctx, const NvLeafMeasureInput* input,
                                                                float* out_w, float* out_h) noexcept {
  if (ctx == nullptr || input == nullptr || out_w == nullptr || out_h == nullptr) return 0u;
  return static_cast<const Comp*>(ctx)->measure_leaf(*input, *out_w, *out_h) ? 1u : 0u;
}

template <class Comp>
[[nodiscard]] inline LeafMeasurerBinder::Source make_leaf_measurer_source(const std::shared_ptr<Comp>& comp) noexcept {
  if (!comp || !comp->has_leaf_measurer()) return {};
  return LeafMeasurerBinder::Source{
      std::static_pointer_cast<const void>(comp),
      &leaf_measure_component_trampoline<Comp>,
      comp.get(),
  };
}

}  // namespace nv::host
