// NVE host runtime: reverse index resource id -> retained views that read it.
//
// Each view owns `kCoreSlots` (4) fixed core link slots (image source, box shadows, background
// fill, aria relations) plus an intrusive per-node overflow list backed by a flat recycled pool
// with an explicit `overflow_owner_` vector (supporting arbitrary plugin resource bindings with
// zero per-node heap allocations). Every link sits in an intrusive doubly-linked list per resource
// id; list heads live in an open-addressed (linear probing, backward-shift delete) map holding
// only ids some view references, so memory is O(views + overflow bindings + referenced ids) for
// any id value. Re-pointing a slot and finding a list are O(1) expected; visiting every user of a
// resource whose bytes changed (`NveSceneView::dirty_resources`) is O(users). Storage grows only
// with node capacity, peak overflow bindings, and referenced ids: steady state allocates nothing.
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <span>
#include <vector>

namespace nve::host {

class ResourceUsers {
 public:
  static constexpr uint32_t kCoreSlots = 4u;
  static constexpr uint32_t kSlots = kCoreSlots;
  using Ids = std::array<uint32_t, kCoreSlots>;

  /// Slot tag reported by `for_each_binding` for the 4 fixed core resource slots.
  static constexpr uint16_t kCoreSlot = 0xFFFFu;
  /// Slot tag for legacy single-resource `ModuleResourceAdapter::module_resource`.
  static constexpr uint16_t kLegacyModuleSlot = 0xFFFEu;
  /// Default slot tag for untagged overflow bindings.
  static constexpr uint16_t kExtraSlot = 0xFFFDu;

  /// Makes room for `views` view slots (never shrinks).
  void reserve_views(size_t views) {
    if (overflow_head_.size() >= views) return;
    res_.resize(views * kCoreSlots, 0u);
    next_.resize(views * kCoreSlots, kNone);
    prev_.resize(views * kCoreSlots, kNone);
    overflow_head_.resize(views, kNone);
  }

  /// Points view `view`'s 4 core slots at `ids` (`0` = none), preserving any overflow bindings.
  void set(uint32_t view, const Ids& ids) {
    for (uint32_t k = 0u; k < kCoreSlots; ++k) {
      const uint32_t link = (view << 2u) + k;
      if (res_[link] == ids[k]) continue;
      unlink(link);
      if (ids[k] != 0u) push(link, ids[k]);
    }
  }

  /// Replaces view `view`'s overflow bindings for `slot` with the non-zero ids in `ids`.
  /// Reuses existing pool entries for `slot` in place so steady-state sync allocates nothing and
  /// skips relinking unchanged ids.
  void set_extra(uint32_t view, std::span<const uint32_t> ids, uint16_t slot = kExtraSlot) {
    size_t pos = 0u;
    const auto next_nonzero = [&]() noexcept -> uint32_t {
      while (pos < ids.size() && ids[pos] == 0u) ++pos;
      return pos < ids.size() ? ids[pos++] : 0u;
    };
    uint32_t prev_p = kNone;
    uint32_t p = overflow_head_[view];
    while (p != kNone) {
      const uint32_t next_p = overflow_view_next_[p];
      if (overflow_slot_[p] != slot) {
        prev_p = p;
        p = next_p;
        continue;
      }
      const uint32_t want = next_nonzero();
      if (want != 0u) {
        if (overflow_res_[p] != want) {
          unlink(kOverflowBit | p);
          push(kOverflowBit | p, want);
        }
        prev_p = p;
      } else {
        if (prev_p == kNone) {
          overflow_head_[view] = next_p;
        } else {
          overflow_view_next_[prev_p] = next_p;
        }
        unlink(kOverflowBit | p);
        free_overflow(p);
      }
      p = next_p;
    }
    while (const uint32_t want = next_nonzero()) {
      const uint32_t np = alloc_overflow(view, slot);
      if (prev_p == kNone) {
        overflow_head_[view] = np;
      } else {
        overflow_view_next_[prev_p] = np;
      }
      overflow_view_next_[np] = kNone;
      prev_p = np;
      push(kOverflowBit | np, want);
    }
  }

  /// Appends one overflow binding `(id, slot)` to `view` (`id == 0` is ignored).
  void add_extra(uint32_t view, uint32_t id, uint16_t slot = kExtraSlot) {
    if (id == 0u) return;
    const uint32_t p = alloc_overflow(view, slot);
    overflow_view_next_[p] = overflow_head_[view];
    overflow_head_[view] = p;
    push(kOverflowBit | p, id);
  }

  /// Drops every overflow binding of `view` belonging to `slot`.
  void clear_slot(uint32_t view, uint16_t slot) {
    if (overflow_head_[view] == kNone) return;
    uint32_t* cur = &overflow_head_[view];
    while (*cur != kNone) {
      const uint32_t p = *cur;
      if (overflow_slot_[p] == slot) {
        *cur = overflow_view_next_[p];
        unlink(kOverflowBit | p);
        free_overflow(p);
      } else {
        cur = &overflow_view_next_[p];
      }
    }
  }

  /// Drops every overflow binding of `view` across all slots.
  void clear_extra(uint32_t view) {
    uint32_t p = overflow_head_[view];
    if (p == kNone) return;
    overflow_head_[view] = kNone;
    while (p != kNone) {
      const uint32_t next_p = overflow_view_next_[p];
      unlink(kOverflowBit | p);
      free_overflow(p);
      p = next_p;
    }
  }

  /// Drops every dependency (core and overflow) of view `view`.
  void clear(uint32_t view) {
    set(view, Ids{});
    clear_extra(view);
  }

  /// Forgets every dependency (a new scene epoch: every id is stale). The head map and overflow
  /// pool shrink back when they are far larger than what the previous epoch referenced.
  void reset() {
    std::fill(res_.begin(), res_.end(), 0u);
    std::fill(next_.begin(), next_.end(), kNone);
    std::fill(prev_.begin(), prev_.end(), kNone);
    std::fill(overflow_head_.begin(), overflow_head_.end(), kNone);
    if (overflow_res_.capacity() > 1024u) {
      std::vector<uint32_t>().swap(overflow_res_);
      std::vector<uint32_t>().swap(overflow_next_);
      std::vector<uint32_t>().swap(overflow_prev_);
      std::vector<uint32_t>().swap(overflow_owner_);
      std::vector<uint16_t>().swap(overflow_slot_);
      std::vector<uint32_t>().swap(overflow_view_next_);
    } else {
      overflow_res_.clear();
      overflow_next_.clear();
      overflow_prev_.clear();
      overflow_owner_.clear();
      overflow_slot_.clear();
      overflow_view_next_.clear();
    }
    free_head_ = kNone;
    overflow_live_ = 0u;
    const size_t want = std::bit_ceil(std::max<size_t>(kMinCapacity, count_ * 2u));
    if (keys_.size() > want * 4u) {
      keys_.assign(want, 0u);
      heads_.assign(want, kNone);
    } else {
      std::fill(keys_.begin(), keys_.end(), 0u);
    }
    count_ = 0u;
  }

  /// Calls `f(view)` for every link (core or overflow) that reads resource `id` (a view reading
  /// `id` through two links is reported twice).
  template <class F>
  void for_each_user(uint32_t id, F&& f) const {
    const size_t at = find(id);
    if (at == kAbsent) return;
    for (uint32_t link = heads_[at]; link != kNone; link = next_of(link)) f(owner_of(link));
  }

  /// Calls `f(view, slot)` for every link reading resource `id` (`kCoreSlot` for the 4 fixed core
  /// slots, `kLegacyModuleSlot` / `kExtraSlot` / table slot for overflow links).
  template <class F>
  void for_each_binding(uint32_t id, F&& f) const {
    const size_t at = find(id);
    if (at == kAbsent) return;
    for (uint32_t link = heads_[at]; link != kNone; link = next_of(link)) {
      f(owner_of(link), slot_of(link));
    }
  }

  /// Distinct resource ids with at least one user.
  [[nodiscard]] size_t referenced() const noexcept { return count_; }
  /// Head-map slots allocated (O(referenced ids), independent of id values).
  [[nodiscard]] size_t capacity() const noexcept { return keys_.size(); }
  /// Active overflow link count across all views.
  [[nodiscard]] size_t overflow_live() const noexcept { return overflow_live_; }
  /// High-water mark of recycled overflow pool entries.
  [[nodiscard]] size_t overflow_pool_size() const noexcept { return overflow_res_.size(); }

 private:
  static_assert(kCoreSlots == 4u, "owner_of uses a 2-bit shift for core slots");
  static constexpr uint32_t kNone = UINT32_MAX;
  static constexpr uint32_t kOverflowBit = 0x80000000u;
  static constexpr size_t kAbsent = SIZE_MAX;
  static constexpr size_t kMinCapacity = 16u;

  [[nodiscard]] static constexpr bool is_overflow(uint32_t link) noexcept { return (link & kOverflowBit) != 0u; }
  [[nodiscard]] static constexpr uint32_t overflow_idx(uint32_t link) noexcept { return link & ~kOverflowBit; }

  [[nodiscard]] uint32_t owner_of(uint32_t link) const noexcept {
    return is_overflow(link) ? overflow_owner_[overflow_idx(link)] : (link >> 2u);
  }
  [[nodiscard]] uint16_t slot_of(uint32_t link) const noexcept {
    return is_overflow(link) ? overflow_slot_[overflow_idx(link)] : kCoreSlot;
  }
  [[nodiscard]] uint32_t next_of(uint32_t link) const noexcept {
    return is_overflow(link) ? overflow_next_[overflow_idx(link)] : next_[link];
  }
  [[nodiscard]] uint32_t& res_ref(uint32_t link) noexcept {
    return is_overflow(link) ? overflow_res_[overflow_idx(link)] : res_[link];
  }
  [[nodiscard]] uint32_t& next_ref(uint32_t link) noexcept {
    return is_overflow(link) ? overflow_next_[overflow_idx(link)] : next_[link];
  }
  [[nodiscard]] uint32_t& prev_ref(uint32_t link) noexcept {
    return is_overflow(link) ? overflow_prev_[overflow_idx(link)] : prev_[link];
  }

  uint32_t alloc_overflow(uint32_t view, uint16_t slot) {
    uint32_t p = kNone;
    if (free_head_ != kNone) {
      p = free_head_;
      free_head_ = overflow_view_next_[p];
      overflow_res_[p] = 0u;
      overflow_next_[p] = kNone;
      overflow_prev_[p] = kNone;
      overflow_owner_[p] = view;
      overflow_slot_[p] = slot;
      overflow_view_next_[p] = kNone;
    } else {
      p = static_cast<uint32_t>(overflow_res_.size());
      overflow_res_.push_back(0u);
      overflow_next_.push_back(kNone);
      overflow_prev_.push_back(kNone);
      overflow_owner_.push_back(view);
      overflow_slot_.push_back(slot);
      overflow_view_next_.push_back(kNone);
    }
    ++overflow_live_;
    return p;
  }

  void free_overflow(uint32_t p) noexcept {
    overflow_owner_[p] = kNone;
    overflow_slot_[p] = kCoreSlot;
    overflow_view_next_[p] = free_head_;
    free_head_ = p;
    --overflow_live_;
  }

  [[nodiscard]] size_t home(uint32_t id) const noexcept {
    return static_cast<size_t>((uint64_t{id} * 0x9E3779B97F4A7C15ull) >> 32u) & (keys_.size() - 1u);
  }

  [[nodiscard]] size_t find(uint32_t id) const noexcept {
    if (id == 0u || keys_.empty()) return kAbsent;
    for (size_t i = home(id);; i = (i + 1u) & (keys_.size() - 1u)) {
      if (keys_[i] == id) return i;
      if (keys_[i] == 0u) return kAbsent;
    }
  }

  /// Slot of `id`, inserting an empty list (load factor <= 3/4).
  size_t find_or_insert(uint32_t id) {
    if ((count_ + 1u) * 4u > keys_.size() * 3u) grow();
    size_t i = home(id);
    for (; keys_[i] != 0u; i = (i + 1u) & (keys_.size() - 1u)) {
      if (keys_[i] == id) return i;
    }
    keys_[i] = id;
    heads_[i] = kNone;
    ++count_;
    return i;
  }

  void grow() {
    std::vector<uint32_t> keys(std::max(kMinCapacity, keys_.size() * 2u), 0u);
    std::vector<uint32_t> heads(keys.size(), kNone);
    keys.swap(keys_);
    heads.swap(heads_);
    for (size_t j = 0u; j < keys.size(); ++j) {
      if (keys[j] == 0u) continue;
      size_t i = home(keys[j]);
      while (keys_[i] != 0u) i = (i + 1u) & (keys_.size() - 1u);
      keys_[i] = keys[j];
      heads_[i] = heads[j];
    }
  }

  /// Removes slot `i` and shifts back the probe chain behind it (no tombstones).
  void erase_at(size_t i) {
    const size_t mask = keys_.size() - 1u;
    for (size_t j = (i + 1u) & mask; keys_[j] != 0u; j = (j + 1u) & mask) {
      const size_t k = home(keys_[j]);
      // `j`'s entry may fill hole `i` when its home is not cyclically within `(i, j]`.
      if (((j - k) & mask) >= ((j - i) & mask)) {
        keys_[i] = keys_[j];
        heads_[i] = heads_[j];
        i = j;
      }
    }
    keys_[i] = 0u;
    --count_;
  }

  void push(uint32_t link, uint32_t id) {
    const size_t at = find_or_insert(id);
    res_ref(link) = id;
    prev_ref(link) = kNone;
    next_ref(link) = heads_[at];
    if (heads_[at] != kNone) prev_ref(heads_[at]) = link;
    heads_[at] = link;
  }

  void unlink(uint32_t link) {
    uint32_t& r = res_ref(link);
    const uint32_t id = r;
    if (id == 0u) return;
    const uint32_t prev = prev_ref(link);
    const uint32_t next = next_ref(link);
    if (prev != kNone) {
      next_ref(prev) = next;
    } else if (const size_t at = find(id); at != kAbsent) {
      heads_[at] = next;
      if (heads_[at] == kNone) erase_at(at);
    }
    if (next != kNone) prev_ref(next) = prev;
    r = 0u;
    next_ref(link) = prev_ref(link) = kNone;
  }

  std::vector<uint32_t> keys_;   // resource id (0 = empty slot)
  std::vector<uint32_t> heads_;  // first link of that id's list (MSB=1 -> overflow pool)
  size_t count_ = 0u;
  // Core fixed 4-slot links (indexed by `(view << 2) + k`).
  std::vector<uint32_t> res_;
  std::vector<uint32_t> next_;
  std::vector<uint32_t> prev_;
  // Per-view intrusive overflow list head (`kNone` = no overflow links).
  std::vector<uint32_t> overflow_head_;
  // Flat recycled pool for arbitrary plugin resource bindings.
  std::vector<uint32_t> overflow_res_;
  std::vector<uint32_t> overflow_next_;
  std::vector<uint32_t> overflow_prev_;
  std::vector<uint32_t> overflow_owner_;
  std::vector<uint16_t> overflow_slot_;
  std::vector<uint32_t> overflow_view_next_;
  uint32_t free_head_ = kNone;
  size_t overflow_live_ = 0u;
};

}  // namespace nve::host
