// NVE host runtime: batch reconciliation primitives and C++20 adapter concepts for `RetainedTree`.
//
// Keeps `RetainedTree` modular (< 650 LOC) and supports two reconciliation modes:
//   - `TreeSyncMode::RetainedView` (AppKit/UIKit, GTK4, Qt Widgets): `(old_tag != new_tag)`
//     transitions bucket into table-major `unmount_batch` / `mount_batch` without running the
//     13-table `read_node()` path for batch-handled plugin slots.
//   - `TreeSyncMode::SnapshotTree` (Windows Direct2D `NveWinVisualTree`, Qt Quick `NveQtQuickItem`):
//     keeps lightweight snapshot handles across tag changes unless `recreates_on_tag_change`
//     requests a native-view swap, while table-major `prepare_batch` / `sync_batch` drive snapshot
//     updates from ABI v15 `NveTableView::{dirty_owners, detached_owners}` + `dirty_resources`.
#pragma once

#include <algorithm>
#include <array>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <span>
#include <utility>
#include <vector>

#include "resource_users.hpp"
#include "scene_nodes.hpp"

namespace nve::host {

/// Packs `(primary_slot << 16) | subtag` as a retained node tag (`primary_slot` is
/// `NveNodeRow::primary_slot`: `0..127` or `NVE_PRIMARY_SLOT_NONE = 0xFF`).
[[nodiscard]] constexpr uint32_t make_node_tag(uint8_t primary_slot, uint16_t subtag) noexcept {
  return (static_cast<uint32_t>(primary_slot) << 16u) | static_cast<uint32_t>(subtag);
}

/// Extracts `primary_slot` (`0..127` or `NVE_PRIMARY_SLOT_NONE`) from a packed tag.
[[nodiscard]] constexpr uint8_t tag_primary_slot(uint32_t tag) noexcept {
  return static_cast<uint8_t>(tag >> 16u);
}

/// Extracts the adapter-specific 16-bit `subtag` from a packed tag.
[[nodiscard]] constexpr uint16_t tag_subtag(uint32_t tag) noexcept {
  return static_cast<uint16_t>(tag & 0xFFFFu);
}

/// Controls how `RetainedTree` handles `(old_tag != new_tag)` transitions.
enum class TreeSyncMode : uint8_t {
  /// Native retained-view hosts: any tag change unmounts the old view and mounts a new one.
  RetainedView = 0u,
  /// Snapshot/visual-tree hosts: snapshot handles persist across tag changes unless
  /// `TagRecreationAdapter::recreates_on_tag_change` requests recreation.
  SnapshotTree = 1u,
};

/// One node entering a tag in `mount_batch` (the adapter writes the new handle into `*handle`).
template <class Handle>
struct MountItem {
  uint32_t id = 0u;
  uint32_t index = 0u;
  uint32_t tag = 0u;
  Handle* handle = nullptr;
};

/// One node leaving a tag or being removed in `unmount_batch` (owns the moved-out `Handle`).
template <class Handle>
struct UnmountItem {
  uint32_t id = 0u;
  uint32_t index = 0u;
  uint32_t tag = 0u;
  Handle handle{};
};

/// One live node passed to table-major `sync_batch`.
template <class Handle>
struct SyncItem {
  uint32_t id = 0u;
  uint32_t index = 0u;
  uint32_t tag = 0u;
  Handle* handle = nullptr;
};

/// Scoped binder handed to `prepare_batch` so component plugins can bind arbitrary resource ids
/// for a node into `ResourceUsers`'s recycled overflow pool (zero per-node heap allocations).
class ResourceBinder {
 public:
  ResourceBinder(ResourceUsers& users, uint16_t table_slot) noexcept : users_(&users), slot_(table_slot) {}

  /// Replaces all resource bindings of `node_index` for this table slot (`0` ids ignored).
  void set(uint32_t node_index, std::span<const uint32_t> resource_ids) {
    users_->set_extra(node_index, resource_ids, slot_);
  }

  /// Convenience for binding one resource id (`0` clears this table slot's bindings for the node).
  void set_one(uint32_t node_index, uint32_t resource_id) {
    if (resource_id == 0u) {
      users_->clear_slot(node_index, slot_);
    } else {
      users_->set_extra(node_index, std::span<const uint32_t>(&resource_id, 1u), slot_);
    }
  }

  /// Drops all resource bindings of `node_index` for this table slot.
  void clear(uint32_t node_index) { users_->clear_slot(node_index, slot_); }

 private:
  ResourceUsers* users_;
  uint16_t slot_;
};

/// Adapter computes a 16-bit subtag directly from `(scene, tables, index)` without triggering the
/// 13-table `read_node()` path; `RetainedTree` forms `tag = (primary_slot << 16) | subtag`.
template <class Adapter>
concept SlotTagAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables, uint32_t index) {
  { a.subtag(scene, tables, index) } -> std::convertible_to<uint16_t>;
};

/// Adapter handles view mounting/unmounting in table-major batches for selected `primary_slot`s
/// (skipping eager 13-table `read_node()` for those slots).
template <class Adapter>
concept BatchMountAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                     uint8_t primary_slot, std::span<MountItem<typename Adapter::Handle>> mounts,
                                     std::span<UnmountItem<typename Adapter::Handle>> unmounts) {
  { a.handles_slot_batch(primary_slot) } -> std::convertible_to<bool>;
  a.mount_batch(scene, tables, primary_slot, mounts);
  a.unmount_batch(scene, tables, primary_slot, unmounts);
};

/// Optional hook for batch-handled nodes whose core box chrome needs updating on dirty frames
/// without invoking full 13-table `read_node()`.
template <class Adapter>
concept BatchChromeAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                      typename Adapter::Handle& handle, uint32_t index) {
  a.sync_node_chrome(scene, tables, handle, index);
};

/// Optional override deciding whether `(old_tag != new_tag)` recreates the node's handle (useful
/// in `TreeSyncMode::SnapshotTree` when only native-view subtags require recreation).
template <class Adapter>
concept TagRecreationAdapter = requires(Adapter& a, uint32_t old_tag, uint32_t new_tag) {
  { a.recreates_on_tag_change(old_tag, new_tag) } -> std::convertible_to<bool>;
};

/// Table-major preparation driven by ABI v15 `NveTableView::{dirty_owners, detached_owners}` and
/// `dirty_resources` hits on plugin-bound overflow resources.
template <class Adapter>
concept TablePrepareAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                       const TableReader& table, std::span<const uint32_t> dirty_owners,
                                       std::span<const uint32_t> detached_owners,
                                       std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder) {
  { a.wants_table_prepare(static_cast<uint8_t>(table.slot())) } -> std::convertible_to<bool>;
  a.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder);
};

/// Table-major handle synchronization driven by ABI v15 `NveTableView::{dirty_owners, detached_owners}`
/// plus `dirty_resources` hits and freshly mounted nodes.
template <class Adapter>
concept TableSyncAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                    const TableReader& table,
                                    std::span<const SyncItem<typename Adapter::Handle>> items,
                                    std::span<const uint32_t> detached_owners) {
  { a.wants_table_sync(static_cast<uint8_t>(table.slot())) } -> std::convertible_to<bool>;
  a.sync_batch(scene, tables, table, items, detached_owners);
};

/// Notified when a `dirty_resources` hit affects a live node bound via overflow `ResourceUsers`
/// (e.g. `bump_paint` or `NveWinVisualTree` damage rects).
template <class Adapter>
concept PaintInvalidationAdapter = requires(Adapter& a, uint32_t id, typename Adapter::Handle& handle,
                                            uint16_t table_slot) {
  a.invalidate_paint(id, handle, table_slot);
};

/// Zero-alloc steady-state flat counting-sort bucketer keyed by `primary_slot` (`0..127` or
/// `NVE_PRIMARY_SLOT_NONE = 0xFF`).
template <class T>
class SlotBuckets {
 public:
  static constexpr size_t kBucketCount = 129u;  // 0..127 + NONE (128)

  void clear() noexcept {
    items_.clear();
    sorted_.clear();
  }

  [[nodiscard]] bool empty() const noexcept { return items_.empty(); }

  void push(uint8_t primary_slot, T item) { items_.push_back(Entry{primary_slot, std::move(item)}); }

  /// Sorts pushed entries into contiguous per-slot slices and invokes `fn(primary_slot, span)`
  /// in deterministic ascending bucket order (`0..127`, then `NVE_PRIMARY_SLOT_NONE`).
  template <class Fn>
  void flush(Fn&& fn) {
    if (items_.empty()) return;
    std::array<uint32_t, kBucketCount> counts{};
    for (const Entry& e : items_) ++counts[bucket_of(e.primary_slot)];

    std::array<uint32_t, kBucketCount> offsets{};
    uint32_t total = 0u;
    for (size_t b = 0u; b < kBucketCount; ++b) {
      offsets[b] = total;
      total += counts[b];
    }

    sorted_.resize(total);
    std::array<uint32_t, kBucketCount> cursor = offsets;
    for (Entry& e : items_) {
      const size_t b = bucket_of(e.primary_slot);
      sorted_[cursor[b]++] = std::move(e.item);
    }
    items_.clear();

    for (size_t b = 0u; b < kBucketCount; ++b) {
      if (counts[b] == 0u) continue;
      const uint8_t key = b < 128u ? static_cast<uint8_t>(b) : static_cast<uint8_t>(NVE_PRIMARY_SLOT_NONE);
      fn(key, std::span<T>(sorted_.data() + offsets[b], counts[b]));
    }
    sorted_.clear();
  }

 private:
  struct Entry {
    uint8_t primary_slot = NVE_PRIMARY_SLOT_NONE;
    T item{};
  };

  [[nodiscard]] static constexpr size_t bucket_of(uint8_t primary_slot) noexcept {
    return primary_slot < 128u ? static_cast<size_t>(primary_slot) : 128u;
  }

  std::vector<Entry> items_;
  std::vector<T> sorted_;
};

/// Flat per-table-slot (`0..127`) `uint32_t` index/id bucketer supporting O(1) lookup by slot
/// after `finalize()` (zero steady-state allocations).
class TableSlotIds {
 public:
  static constexpr size_t kTableCount = 128u;

  void clear() noexcept {
    raw_.clear();
    sorted_.clear();
    offsets_.fill(0u);
    counts_.fill(0u);
    finalized_ = false;
  }

  [[nodiscard]] bool empty() const noexcept { return raw_.empty() && sorted_.empty(); }

  void push(uint8_t table_slot, uint32_t value) {
    if (table_slot >= kTableCount) return;
    raw_.push_back(Pair{table_slot, value});
  }

  void finalize() {
    offsets_.fill(0u);
    counts_.fill(0u);
    if (raw_.empty()) {
      sorted_.clear();
      finalized_ = true;
      return;
    }
    for (const Pair& p : raw_) ++counts_[p.slot];
    uint32_t total = 0u;
    for (size_t s = 0u; s < kTableCount; ++s) {
      offsets_[s] = total;
      total += counts_[s];
    }
    sorted_.resize(total);
    std::array<uint32_t, kTableCount> cursor = offsets_;
    for (const Pair& p : raw_) sorted_[cursor[p.slot]++] = p.value;
    raw_.clear();
    finalized_ = true;
  }

  [[nodiscard]] std::span<const uint32_t> of(uint8_t table_slot) const noexcept {
    if (!finalized_ || table_slot >= kTableCount || counts_[table_slot] == 0u) return {};
    return std::span<const uint32_t>(sorted_.data() + offsets_[table_slot], counts_[table_slot]);
  }

 private:
  struct Pair {
    uint8_t slot = 0u;
    uint32_t value = 0u;
  };

  std::vector<Pair> raw_;
  std::vector<uint32_t> sorted_;
  std::array<uint32_t, kTableCount> offsets_{};
  std::array<uint32_t, kTableCount> counts_{};
  bool finalized_ = false;
};

/// Owns the reusable batch scratch buffers and executes table-major `unmount_batch`, `mount_batch`,
/// `invalidate_paint`, `prepare_batch`, and `sync_batch` passes for `RetainedTree`.
template <class Handle>
struct BatchSyncState {
  SlotBuckets<UnmountItem<Handle>> unmounts;
  SlotBuckets<MountItem<Handle>> mounts;
  TableSlotIds res_dirty;
  TableSlotIds mounted_by_slot;
  std::vector<uint32_t> table_dirty;
  std::vector<uint32_t> slot_res_dirty;
  std::vector<SyncItem<Handle>> table_sync;
  uint32_t batch_epoch = 0u;

  void clear() noexcept {
    unmounts.clear();
    mounts.clear();
    res_dirty.clear();
    mounted_by_slot.clear();
    table_dirty.clear();
    slot_res_dirty.clear();
    table_sync.clear();
  }

  template <class Entry>
  uint32_t next_epoch(std::vector<Entry>& entries) noexcept {
    if (++batch_epoch == 0u) {
      for (Entry& e : entries) e.batch_stamp = 0u;
      batch_epoch = 1u;
    }
    return batch_epoch;
  }

  template <class Adapter>
  void flush_mounts(const SceneReader& scene, const SceneTables& tables, Adapter& adapter) {
    if constexpr (BatchMountAdapter<Adapter>) {
      unmounts.flush([&](uint8_t slot, std::span<UnmountItem<Handle>> items) {
        adapter.unmount_batch(scene, tables, slot, items);
      });
      mounts.flush([&](uint8_t slot, std::span<MountItem<Handle>> items) {
        adapter.mount_batch(scene, tables, slot, items);
      });
    }
  }

  template <class Entry, class Adapter>
  void notify_paint_invalidations(const SceneReader& scene, std::vector<Entry>& entries, Adapter& adapter) {
    if constexpr (PaintInvalidationAdapter<Adapter>) {
      if (res_dirty.empty()) return;
      for (uint8_t slot = 0u; slot < 128u; ++slot) {
        const auto views = res_dirty.of(slot);
        if (views.empty()) continue;
        const uint32_t mark = next_epoch(entries);
        for (const uint32_t idx : views) {
          if (idx >= entries.size() || !entries[idx].live || idx == kRootIndex || entries[idx].batch_stamp == mark) {
            continue;
          }
          if (!scene.is_live(idx) || scene.is_inline(idx) || scene.node_id(idx) != entries[idx].id) continue;
          entries[idx].batch_stamp = mark;
          adapter.invalidate_paint(entries[idx].id, entries[idx].handle, slot);
        }
      }
    }
  }

  template <class Entry, class Adapter>
  void sync_tables(const SceneReader& scene, const SceneTables& tables, std::vector<Entry>& entries,
                   ResourceUsers& users, Adapter& adapter, bool full) {
    if constexpr (TablePrepareAdapter<Adapter> || TableSyncAdapter<Adapter>) {
      const uint32_t count = scene.table_count();
      for (uint32_t ti = 0u; ti < count; ++ti) {
        const std::optional<TableReader> opt = scene.table(ti);
        if (!opt) continue;
        const TableReader& t = *opt;
        const uint8_t slot = static_cast<uint8_t>(t.slot());
        bool want_prep = false;
        bool want_sync = false;
        if constexpr (TablePrepareAdapter<Adapter>) want_prep = adapter.wants_table_prepare(slot);
        if constexpr (TableSyncAdapter<Adapter>) want_sync = adapter.wants_table_sync(slot);
        if (!want_prep && !want_sync) continue;

        const std::span<const uint32_t> detached = full ? std::span<const uint32_t>() : t.detached_owners();
        for (const uint32_t nid : detached) {
          const uint32_t idx = node_index(nid);
          if (idx < entries.size()) users.clear_slot(idx, slot);
        }

        slot_res_dirty.clear();
        if (const auto res_views = res_dirty.of(slot); !res_views.empty()) {
          const uint32_t mark = next_epoch(entries);
          for (const uint32_t idx : res_views) {
            if (idx >= entries.size() || !entries[idx].live || entries[idx].batch_stamp == mark) continue;
            if (!scene.is_live(idx) || scene.is_inline(idx) || is_display_contents(scene, idx)) continue;
            if (scene.node_id(idx) != entries[idx].id) continue;
            entries[idx].batch_stamp = mark;
            slot_res_dirty.push_back(entries[idx].id);
          }
        }

        table_dirty.clear();
        const uint32_t dmark = next_epoch(entries);
        const auto add_dirty = [&](uint32_t nid) {
          const uint32_t idx = node_index(nid);
          if (idx >= entries.size() || entries[idx].batch_stamp == dmark) return;
          if (!scene.is_live(idx) || scene.is_inline(idx) || is_display_contents(scene, idx)) return;
          if (scene.node_id(idx) != nid) return;
          entries[idx].batch_stamp = dmark;
          table_dirty.push_back(nid);
        };
        if (full) {
          const uint32_t rc = t.row_count();
          for (uint32_t r = 0u; r < rc; ++r) {
            const uint32_t raw = t.owner(r).value_or(0u);
            if (!t.is_sparse()) {
              if (scene.has_table(raw, slot)) add_dirty(scene.node_id(raw));
            } else {
              add_dirty(raw);
            }
          }
        } else {
          for (const uint32_t nid : t.dirty_owners()) add_dirty(nid);
          for (const uint32_t nid : mounted_by_slot.of(slot)) add_dirty(nid);
        }

        if (table_dirty.empty() && detached.empty() && slot_res_dirty.empty()) continue;

        if constexpr (TablePrepareAdapter<Adapter>) {
          if (want_prep) {
            ResourceBinder binder(users, slot);
            adapter.prepare_batch(scene, tables, t, table_dirty, detached, slot_res_dirty, binder);
          }
        }
        if constexpr (TableSyncAdapter<Adapter>) {
          if (want_sync) {
            table_sync.clear();
            const uint32_t smark = next_epoch(entries);
            const auto add_sync = [&](uint32_t nid) {
              const uint32_t idx = node_index(nid);
              if (idx >= entries.size() || idx == kRootIndex || entries[idx].batch_stamp == smark) return;
              Entry& e = entries[idx];
              if (!e.live || e.id != nid) return;
              e.batch_stamp = smark;
              table_sync.push_back(SyncItem<Handle>{e.id, idx, e.tag, &e.handle});
            };
            for (const uint32_t nid : table_dirty) add_sync(nid);
            for (const uint32_t nid : slot_res_dirty) add_sync(nid);
            if (!table_sync.empty() || !detached.empty()) {
              adapter.sync_batch(scene, tables, t, table_sync, detached);
            }
          }
        }
      }
    }
  }
};

}  // namespace nve::host
