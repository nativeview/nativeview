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

#include "runtime_session.hpp"

namespace nv::host {

inline void pin_unreleased_leaf_measurer_owner(std::shared_ptr<const void> owner) noexcept {
  if (!owner) return;
  try {
    static std::mutex mu;
    static auto* pinned = new std::vector<std::shared_ptr<const void>>();
    std::lock_guard<std::mutex> lock(mu);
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
    Slot& slot = slots_[table_key];
    const Source& desired =
        is_native ? (next.active() ? next : slot.paint) : (slot.native.active() ? slot.native : next);

    if (session != nullptr && session->valid()) {
      if (desired.active()) {
        if (slot.active.fn != desired.fn || slot.active.ctx != desired.ctx) {
          if (session->set_leaf_measurer(table_key, desired.fn, desired.ctx) != NV_RUNTIME_OK) return false;
          slot.active = desired;
        }
      } else if (slot.active.active()) {
        if (session->clear_leaf_measurer(table_key) != NV_RUNTIME_OK) {
          pin_unreleased_leaf_measurer_owner(std::move(slot.active.owner));
        }
        slot.active = {};
      }
    } else if (!desired.active()) {
      slot.active = {};
    }

    (is_native ? slot.native : slot.paint) = std::move(next);
    if (!slot.native.active() && !slot.paint.active() && !slot.active.active()) {
      slots_.erase(table_key);
    }
    return true;
  }

  /// Re-registers every active source onto a freshly created `session` (e.g. surface recreation).
  void bind_all(RuntimeSession& session) noexcept {
    if (!session.valid()) return;
    for (auto& [key, slot] : slots_) {
      const Source& desired = slot.native.active() ? slot.native : slot.paint;
      if (desired.active() && session.set_leaf_measurer(key, desired.fn, desired.ctx) == NV_RUNTIME_OK) {
        slot.active = desired;
      }
    }
  }

  /// Clears every bound leaf measurer from `session` (leaking owners on failed clear rather than
  /// UAF). Keeps `native`/`paint` sources intact when `keep_sources` is true.
  void clear_from_session(RuntimeSession& session, bool keep_sources = false) noexcept {
    for (auto& [key, slot] : slots_) {
      if (slot.active.active()) {
        if (session.valid() && session.clear_leaf_measurer(key) != NV_RUNTIME_OK) {
          pin_unreleased_leaf_measurer_owner(std::move(slot.active.owner));
        }
        slot.active = {};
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
