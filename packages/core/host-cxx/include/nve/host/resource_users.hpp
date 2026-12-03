// NVE host runtime: reverse index resource id -> retained views that read it.
//
// Each view owns `kCoreSlots` (4) fixed core link slots (image source, box shadows, background
// fill, aria relations) plus an intrusive per-node overflow list backed by a flat AoS recycled
// pool (`OverflowNode`, 24 B) supporting arbitrary plugin resource bindings with zero per-node
// heap allocations. Steady state allocates nothing.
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
  static constexpr uint16_t kCoreSlot = 0xFFFFu;
  static constexpr uint16_t kLegacyModuleSlot = 0xFFFEu;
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
    if (view >= overflow_head_.size()) return;
    for (uint32_t k = 0u; k < kCoreSlots; ++k) {
      const uint32_t link = (view << 2u) + k;
      if (res_[link] == ids[k]) continue;
      unlink(link);
      if (ids[k] != 0u) push(link, ids[k]);
    }
  }

  /// Replaces view `view`'s overflow bindings for `slot` with non-zero ids in `ids` in place.
  void set_extra(uint32_t view, std::span<const uint32_t> ids, uint16_t slot = kExtraSlot) {
    if (view >= overflow_head_.size()) return;
    size_t pos = 0u;
    const auto next_nz = [&]() noexcept -> uint32_t {
      while (pos < ids.size() && ids[pos] == 0u) ++pos;
      return pos < ids.size() ? ids[pos++] : 0u;
    };
    uint32_t prev_p = kNone;
    for (uint32_t p = overflow_head_[view]; p != kNone;) {
      const uint32_t next_p = overflow_[p].view_next;
      if (overflow_[p].slot != slot) { prev_p = p; p = next_p; continue; }
      if (const uint32_t want = next_nz(); want != 0u) {
        if (overflow_[p].res != want) { unlink(kOverflowBit | p); push(kOverflowBit | p, want); }
        prev_p = p;
      } else {
        (prev_p == kNone ? overflow_head_[view] : overflow_[prev_p].view_next) = next_p;
        unlink(kOverflowBit | p);
        free_overflow(p);
      }
      p = next_p;
    }
    while (const uint32_t want = next_nz()) {
      const uint32_t np = alloc_overflow(view, slot);
      (prev_p == kNone ? overflow_head_[view] : overflow_[prev_p].view_next) = np;
      overflow_[np].view_next = kNone;
      prev_p = np;
      push(kOverflowBit | np, want);
    }
  }

  /// Appends one overflow binding `(id, slot)` to `view` (`id == 0` is ignored).
  void add_extra(uint32_t view, uint32_t id, uint16_t slot = kExtraSlot) {
    if (id == 0u || view >= overflow_head_.size()) return;
    const uint32_t p = alloc_overflow(view, slot);
    overflow_[p].view_next = overflow_head_[view];
    overflow_head_[view] = p;
    push(kOverflowBit | p, id);
  }

  /// Drops every overflow binding of `view` belonging to `slot`.
  void clear_slot(uint32_t view, uint16_t slot) {
    if (view >= overflow_head_.size() || overflow_head_[view] == kNone) return;
    for (uint32_t* cur = &overflow_head_[view]; *cur != kNone;) {
      const uint32_t p = *cur;
      if (overflow_[p].slot == slot) {
        *cur = overflow_[p].view_next;
        unlink(kOverflowBit | p);
        free_overflow(p);
      } else {
        cur = &overflow_[p].view_next;
      }
    }
  }

  /// Drops every overflow binding of `view` across all slots.
  void clear_extra(uint32_t view) {
    if (view >= overflow_head_.size() || overflow_head_[view] == kNone) return;
    uint32_t p = overflow_head_[view];
    overflow_head_[view] = kNone;
    while (p != kNone) {
      const uint32_t next_p = overflow_[p].view_next;
      unlink(kOverflowBit | p);
      free_overflow(p);
      p = next_p;
    }
  }

  /// Drops every dependency (core and overflow) of view `view`.
  void clear(uint32_t view) {
    if (view >= overflow_head_.size()) return;
    set(view, Ids{});
    clear_extra(view);
  }

  /// Forgets every dependency (new scene epoch). Shrinks head map and overflow pool only when
  /// far larger than the previous epoch's live count.
  void reset() {
    std::fill(res_.begin(), res_.end(), 0u);
    std::fill(next_.begin(), next_.end(), kNone);
    std::fill(prev_.begin(), prev_.end(), kNone);
    std::fill(overflow_head_.begin(), overflow_head_.end(), kNone);
    const size_t want_ov = std::max<size_t>(1024u, overflow_live_ * 2u);
    if (overflow_.capacity() > want_ov * 4u) {
      std::vector<OverflowNode> shrunk;
      if (overflow_live_ > 0u) shrunk.reserve(want_ov);
      overflow_.swap(shrunk);
    } else {
      overflow_.clear();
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

  template <class F>
  void for_each_user(uint32_t id, F&& f) const {
    const size_t at = find(id);
    if (at == kAbsent) return;
    for (uint32_t link = heads_[at]; link != kNone; link = next_of(link)) f(owner_of(link));
  }

  template <class F>
  void for_each_binding(uint32_t id, F&& f) const {
    const size_t at = find(id);
    if (at == kAbsent) return;
    for (uint32_t link = heads_[at]; link != kNone; link = next_of(link)) f(owner_of(link), slot_of(link));
  }

  [[nodiscard]] size_t referenced() const noexcept { return count_; }
  [[nodiscard]] size_t capacity() const noexcept { return keys_.size(); }
  [[nodiscard]] size_t overflow_live() const noexcept { return overflow_live_; }
  [[nodiscard]] size_t overflow_pool_size() const noexcept { return overflow_.size(); }
  [[nodiscard]] size_t overflow_pool_capacity() const noexcept { return overflow_.capacity(); }

 private:
  static_assert(kCoreSlots == 4u, "owner_of uses a 2-bit shift for core slots");
  static constexpr uint32_t kNone = UINT32_MAX;
  static constexpr uint32_t kOverflowBit = 0x80000000u;
  static constexpr size_t kAbsent = SIZE_MAX;
  static constexpr size_t kMinCapacity = 16u;

  struct OverflowNode {
    uint32_t res = 0u, next = kNone, prev = kNone, owner = kNone, view_next = kNone;
    uint16_t slot = kCoreSlot;
  };
  static_assert(sizeof(OverflowNode) == 24u, "OverflowNode stays 24 B (1 cache line per hop)");

  [[nodiscard]] static constexpr bool is_ov(uint32_t link) noexcept { return (link & kOverflowBit) != 0u; }
  [[nodiscard]] static constexpr uint32_t ov_idx(uint32_t link) noexcept { return link & ~kOverflowBit; }
  [[nodiscard]] uint32_t owner_of(uint32_t l) const noexcept { return is_ov(l) ? overflow_[ov_idx(l)].owner : (l >> 2u); }
  [[nodiscard]] uint16_t slot_of(uint32_t l) const noexcept { return is_ov(l) ? overflow_[ov_idx(l)].slot : kCoreSlot; }
  [[nodiscard]] uint32_t next_of(uint32_t l) const noexcept { return is_ov(l) ? overflow_[ov_idx(l)].next : next_[l]; }
  [[nodiscard]] uint32_t& res_ref(uint32_t l) noexcept { return is_ov(l) ? overflow_[ov_idx(l)].res : res_[l]; }
  [[nodiscard]] uint32_t& next_ref(uint32_t l) noexcept { return is_ov(l) ? overflow_[ov_idx(l)].next : next_[l]; }
  [[nodiscard]] uint32_t& prev_ref(uint32_t l) noexcept { return is_ov(l) ? overflow_[ov_idx(l)].prev : prev_[l]; }

  uint32_t alloc_overflow(uint32_t view, uint16_t slot) {
    uint32_t p = free_head_;
    if (p != kNone) {
      free_head_ = overflow_[p].view_next;
      overflow_[p] = OverflowNode{0u, kNone, kNone, view, kNone, slot};
    } else {
      p = static_cast<uint32_t>(overflow_.size());
      overflow_.push_back(OverflowNode{0u, kNone, kNone, view, kNone, slot});
    }
    ++overflow_live_;
    return p;
  }

  void free_overflow(uint32_t p) noexcept {
    overflow_[p].owner = kNone;
    overflow_[p].slot = kCoreSlot;
    overflow_[p].view_next = free_head_;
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

  void erase_at(size_t i) {
    const size_t mask = keys_.size() - 1u;
    for (size_t j = (i + 1u) & mask; keys_[j] != 0u; j = (j + 1u) & mask) {
      const size_t k = home(keys_[j]);
      if (((j - k) & mask) >= ((j - i) & mask)) { keys_[i] = keys_[j]; heads_[i] = heads_[j]; i = j; }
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

  std::vector<uint32_t> keys_, heads_;
  size_t count_ = 0u;
  std::vector<uint32_t> res_, next_, prev_, overflow_head_;
  std::vector<OverflowNode> overflow_;
  uint32_t free_head_ = kNone;
  size_t overflow_live_ = 0u;
};

}  // namespace nve::host
