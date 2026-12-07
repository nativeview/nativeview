// NV host runtime: shared idle-time native view preallocation planner and bounded FIFO pool.
#pragma once

#include <nv/generated/nv_view_prealloc_policy.generated.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <optional>
#include <utility>

namespace nv::host {

/// Native view categories eligible for bounded idle-time preallocation.
enum class PreallocKind : uint8_t {
  Container = 0u,
  Text = 1u,
  Scroll = 2u,
};

inline constexpr size_t kPreallocKindCount = 3u;
/// Nominal 60 Hz frame budget in nanoseconds used when a display refresh rate is unavailable.
inline constexpr uint64_t kDefaultFrameBudgetNs = 16'666'666u;

[[nodiscard]] constexpr size_t prealloc_kind_index(PreallocKind kind) noexcept {
  const auto idx = static_cast<size_t>(kind);
  return idx < kPreallocKindCount ? idx : 0u;
}

/// Bounded pool capacities and inter-frame idle slack limits (defaults from `VIEW_PREALLOC_POLICY`).
struct PreallocBudget {
  size_t max_containers = NV_PREALLOC_MAX_CONTAINERS;
  size_t max_texts = NV_PREALLOC_MAX_TEXTS;
  size_t max_scrolls = NV_PREALLOC_MAX_SCROLLS;
  uint64_t min_idle_slack_ns = NV_PREALLOC_MIN_IDLE_SLACK_NS;
  uint32_t max_items_per_slice = NV_PREALLOC_MAX_ITEMS_PER_SLICE;

  [[nodiscard]] constexpr size_t cap(PreallocKind kind) const noexcept {
    switch (kind) {
      case PreallocKind::Container: return max_containers;
      case PreallocKind::Text: return max_texts;
      case PreallocKind::Scroll: return max_scrolls;
    }
    return 0u;
  }
};

/// Schedules bounded idle-time view preallocation across `Container`, `Text`, and `Scroll` pools,
/// enforcing per-frame remaining slack, per-slice caps, and memory-pressure pause/drain.
class IdlePreallocPlanner {
 public:
  explicit constexpr IdlePreallocPlanner(PreallocBudget budget = {}) noexcept : budget_(budget) {}

  [[nodiscard]] constexpr const PreallocBudget &budget() const noexcept { return budget_; }
  constexpr void set_budget(PreallocBudget budget) noexcept { budget_ = budget; }
  [[nodiscard]] constexpr bool is_paused() const noexcept { return paused_; }
  [[nodiscard]] constexpr uint32_t slice_allocated() const noexcept { return slice_allocated_; }

  [[nodiscard]] constexpr size_t target(PreallocKind kind) const noexcept {
    return paused_ ? 0u : budget_.cap(kind);
  }

  [[nodiscard]] constexpr size_t pooled_count(PreallocKind kind) const noexcept {
    return pooled_[prealloc_kind_index(kind)];
  }

  [[nodiscard]] constexpr size_t total_pooled() const noexcept {
    return pooled_[0u] + pooled_[1u] + pooled_[2u];
  }

  [[nodiscard]] constexpr bool needs_prealloc() const noexcept {
    if (paused_) return false;
    return pooled_[0u] < budget_.max_containers || pooled_[1u] < budget_.max_texts ||
           pooled_[2u] < budget_.max_scrolls;
  }

  constexpr void begin_slice() noexcept { slice_allocated_ = 0u; }

  /// Returns `true` when the previous frame overran `frame_budget_ns` and less than one quiet
  /// frame budget has elapsed since `last_frame_end_ns`.
  [[nodiscard]] static constexpr bool is_in_overrun_cooldown(
      uint64_t now_ns, uint64_t last_frame_start_ns, uint64_t last_frame_end_ns,
      uint64_t frame_budget_ns) noexcept {
    if (frame_budget_ns == 0u) return true;
    if (last_frame_start_ns == 0u || last_frame_end_ns <= last_frame_start_ns) return false;
    if ((last_frame_end_ns - last_frame_start_ns) < frame_budget_ns) return false;
    return now_ns < last_frame_end_ns || (now_ns - last_frame_end_ns) < frame_budget_ns;
  }

  /// Returns `true` when the planner is active, at least one kind is below target, the current
  /// slice cap has not been reached, and `frame_budget_ns - elapsed_ns >= min_idle_slack_ns`.
  [[nodiscard]] constexpr bool should_allocate_next(uint64_t elapsed_ns,
                                                    uint64_t frame_budget_ns) const noexcept {
    if (paused_ || !needs_prealloc()) return false;
    if (budget_.max_items_per_slice == 0u || slice_allocated_ >= budget_.max_items_per_slice) {
      return false;
    }
    if (elapsed_ns >= frame_budget_ns) return false;
    return (frame_budget_ns - elapsed_ns) >= budget_.min_idle_slack_ns;
  }

  /// Selects the next needy kind in round-robin priority order if slack and slice cap allow.
  [[nodiscard]] constexpr std::optional<PreallocKind> next_kind_to_prealloc(
      uint64_t elapsed_ns, uint64_t frame_budget_ns) noexcept {
    if (!should_allocate_next(elapsed_ns, frame_budget_ns)) return std::nullopt;
    return pick_round_robin();
  }

  /// Selects the next needy kind in round-robin priority order if active and within the slice cap.
  [[nodiscard]] constexpr std::optional<PreallocKind> next_kind_to_prealloc() noexcept {
    if (paused_ || !needs_prealloc()) return std::nullopt;
    if (budget_.max_items_per_slice == 0u || slice_allocated_ >= budget_.max_items_per_slice) {
      return std::nullopt;
    }
    return pick_round_robin();
  }

  /// Records one idle-preallocated view (counts against both pool cap and current slice cap).
  constexpr bool record_preallocated(PreallocKind kind) noexcept {
    const size_t idx = prealloc_kind_index(kind);
    if (paused_ || slice_allocated_ >= budget_.max_items_per_slice || pooled_[idx] >= budget_.cap(kind)) {
      return false;
    }
    ++pooled_[idx];
    ++slice_allocated_;
    return true;
  }

  /// Records one pooled view without consuming the current idle slice cap (e.g. direct recycle).
  constexpr bool record_pooled(PreallocKind kind) noexcept {
    const size_t idx = prealloc_kind_index(kind);
    if (paused_ || pooled_[idx] >= budget_.cap(kind)) return false;
    ++pooled_[idx];
    return true;
  }

  /// Records that a preallocated view was acquired by scene reconciliation.
  constexpr bool record_acquired(PreallocKind kind) noexcept {
    const size_t idx = prealloc_kind_index(kind);
    if (pooled_[idx] == 0u) return false;
    --pooled_[idx];
    return true;
  }

  /// Clears targets/counts and pauses preallocation until `resume_after_memory_pressure()`.
  constexpr void on_memory_pressure() noexcept {
    paused_ = true;
    pooled_ = {0u, 0u, 0u};
    slice_allocated_ = 0u;
  }

  constexpr void resume_after_memory_pressure() noexcept {
    paused_ = false;
    slice_allocated_ = 0u;
  }

  /// Resets live pooled counts while preserving pause state (e.g. surface clear/detach).
  constexpr void clear() noexcept {
    pooled_ = {0u, 0u, 0u};
    slice_allocated_ = 0u;
  }

 private:
  [[nodiscard]] constexpr std::optional<PreallocKind> pick_round_robin() noexcept {
    for (size_t offset = 0u; offset < kPreallocKindCount; ++offset) {
      const size_t idx = (rr_cursor_ + offset) % kPreallocKindCount;
      const auto kind = static_cast<PreallocKind>(idx);
      if (pooled_[idx] < budget_.cap(kind)) {
        rr_cursor_ = (idx + 1u) % kPreallocKindCount;
        return kind;
      }
    }
    return std::nullopt;
  }

  PreallocBudget budget_{};
  std::array<size_t, kPreallocKindCount> pooled_{0u, 0u, 0u};
  bool paused_ = false;
  uint32_t slice_allocated_ = 0u;
  size_t rr_cursor_ = 0u;
};

/// Bounded per-kind FIFO pool of pristine preallocated native views driven by `IdlePreallocPlanner`.
template <typename T>
class ViewPool {
 public:
  explicit ViewPool(PreallocBudget budget = {}) noexcept : planner_(budget) {}

  [[nodiscard]] const IdlePreallocPlanner &planner() const noexcept { return planner_; }
  [[nodiscard]] IdlePreallocPlanner &planner() noexcept { return planner_; }

  [[nodiscard]] size_t size(PreallocKind kind) const noexcept {
    return pools_[prealloc_kind_index(kind)].size();
  }

  [[nodiscard]] size_t total_size() const noexcept {
    return pools_[0u].size() + pools_[1u].size() + pools_[2u].size();
  }

  [[nodiscard]] bool empty() const noexcept { return total_size() == 0u; }
  [[nodiscard]] bool needs_prealloc() const noexcept { return planner_.needs_prealloc(); }

  /// Enqueues one freshly preallocated view (counts against current slice budget).
  bool push_preallocated(PreallocKind kind, T view) {
    if (!view || !planner_.record_preallocated(kind)) return false;
    pools_[prealloc_kind_index(kind)].push_back(std::move(view));
    return true;
  }

  /// Enqueues one pristine view without consuming slice budget.
  bool recycle(PreallocKind kind, T view) {
    if (!view || !planner_.record_pooled(kind)) return false;
    pools_[prealloc_kind_index(kind)].push_back(std::move(view));
    return true;
  }

  /// Acquires the oldest pooled view of `kind` (FIFO), or `std::nullopt` when empty.
  [[nodiscard]] std::optional<T> acquire(PreallocKind kind) {
    auto &q = pools_[prealloc_kind_index(kind)];
    if (q.empty()) return std::nullopt;
    T out = std::move(q.front());
    q.pop_front();
    (void)planner_.record_acquired(kind);
    return out;
  }

  /// Runs one bounded idle preallocation slice within `frame_budget_ns`, stopping as soon as
  /// remaining slack drops below `min_idle_slack_ns`, slice cap is hit, or pools are full.
  template <typename ClockNs, typename Factory>
  uint32_t run_idle_slice(uint64_t frame_budget_ns, ClockNs &&now_ns, Factory &&create,
                          uint64_t slice_origin_ns = 0u) {
    planner_.begin_slice();
    const uint64_t origin = slice_origin_ns != 0u ? slice_origin_ns : now_ns();
    uint32_t allocated = 0u;
    for (;;) {
      const uint64_t cur = now_ns();
      const uint64_t elapsed = cur >= origin ? (cur - origin) : 0u;
      const auto kind = planner_.next_kind_to_prealloc(elapsed, frame_budget_ns);
      if (!kind) break;
      T view = create(*kind);
      if (!view || !push_preallocated(*kind, std::move(view))) break;
      ++allocated;
    }
    return allocated;
  }

  /// Drops every pooled view (invoking `on_drop(view)` first) and resets live counts.
  template <typename OnDrop>
  size_t drain_with(OnDrop &&on_drop) {
    size_t dropped = 0u;
    for (auto &q : pools_) {
      while (!q.empty()) {
        T v = std::move(q.front());
        q.pop_front();
        on_drop(v);
        ++dropped;
      }
    }
    planner_.clear();
    return dropped;
  }

  size_t drain() {
    const size_t dropped = total_size();
    for (auto &q : pools_) q.clear();
    planner_.clear();
    return dropped;
  }

  /// Drains every pooled view and pauses preallocation until `resume()`.
  template <typename OnDrop>
  size_t on_memory_pressure_with(OnDrop &&on_drop) {
    const size_t dropped = drain_with(std::forward<OnDrop>(on_drop));
    planner_.on_memory_pressure();
    return dropped;
  }

  size_t on_memory_pressure() {
    const size_t dropped = drain();
    planner_.on_memory_pressure();
    return dropped;
  }

  void resume() noexcept { planner_.resume_after_memory_pressure(); }

 private:
  IdlePreallocPlanner planner_;
  std::array<std::deque<T>, kPreallocKindCount> pools_{};
};

}  // namespace nv::host
