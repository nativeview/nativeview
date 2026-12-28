// NV host runtime: batch reconciliation primitives and C++20 adapter concepts for `RetainedTree`.
//
// Supports `TreeSyncMode::RetainedView` (recreate on tag change via bucketed `unmount_batch` /
// `mount_batch`, skipping eager 13-table `read_node()`) and `TreeSyncMode::SnapshotTree` (keep
// snapshot handles across intra-batch tag changes unless `recreates_on_tag_change` requests a
// swap, while always recreating when crossing a `handles_slot_batch` boundary).
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <span>
#include <unordered_set>
#include <utility>
#include <vector>

#include "param_overrides.hpp"
#include "resource_users.hpp"
#include "../scene_nodes.hpp"

namespace nv::host {

inline constexpr size_t kMaxBatchTableSlots = 128u;

/// Packs `(primary_slot << 16) | subtag` as a retained node tag.
[[nodiscard]] constexpr uint32_t make_node_tag(uint8_t primary_slot, uint16_t subtag) noexcept {
  return (static_cast<uint32_t>(primary_slot) << 16u) | static_cast<uint32_t>(subtag);
}
[[nodiscard]] constexpr uint8_t tag_primary_slot(uint32_t tag) noexcept { return static_cast<uint8_t>(tag >> 16u); }
[[nodiscard]] constexpr uint16_t tag_subtag(uint32_t tag) noexcept { return static_cast<uint16_t>(tag & 0xFFFFu); }

enum class TreeSyncMode : uint8_t { RetainedView = 0u, SnapshotTree = 1u };

template <class Handle>
struct MountItem { uint32_t id = 0u, index = 0u, tag = 0u; Handle* handle = nullptr; };

template <class Handle>
struct UnmountItem { uint32_t id = 0u, index = 0u, tag = 0u; Handle handle{}; };

template <class Handle>
struct SyncItem { uint32_t id = 0u, index = 0u, tag = 0u; Handle* handle = nullptr; };

/// Visits each owner in `resource_dirty_owners ∪ dirty_owners` at most once (calling
/// `fn(node_id, force_fetch)` with `force_fetch = true` for resource-dirty or `full` syncs).
template <class Fn>
inline void for_each_unique_owner(std::span<const uint32_t> dirty_owners,
                                  std::span<const uint32_t> resource_dirty_owners, bool full, Fn&& fn) {
  for (const uint32_t nid : resource_dirty_owners) fn(nid, true);
  if (dirty_owners.empty()) return;
  if (resource_dirty_owners.empty()) { for (const uint32_t nid : dirty_owners) fn(nid, full); return; }
  if (resource_dirty_owners.size() <= 16u) {
    for (const uint32_t nid : dirty_owners)
      if (std::find(resource_dirty_owners.begin(), resource_dirty_owners.end(), nid) == resource_dirty_owners.end()) fn(nid, full);
    return;
  }
  std::unordered_set<uint32_t> seen(resource_dirty_owners.begin(), resource_dirty_owners.end());
  for (const uint32_t nid : dirty_owners) if (!seen.contains(nid)) fn(nid, full);
}

/// Scoped binder handed to `prepare_batch` for plugin overflow resources (accepts packed
/// `NvNodeId` or raw node index; bounds-checked inside `ResourceUsers`).
class ResourceBinder {
 public:
  ResourceBinder(ResourceUsers& users, uint16_t table_slot) noexcept : users_(&users), slot_(table_slot) {}
  void set(uint32_t node_id_or_index, std::span<const uint32_t> resource_ids) {
    users_->set_extra(node_index(node_id_or_index), resource_ids, slot_);
  }
  void set_one(uint32_t node_id_or_index, uint32_t resource_id) {
    const uint32_t idx = node_index(node_id_or_index);
    if (resource_id == 0u) users_->clear_slot(idx, slot_);
    else users_->set_extra(idx, std::span<const uint32_t>(&resource_id, 1u), slot_);
  }
  void clear(uint32_t node_id_or_index) { users_->clear_slot(node_index(node_id_or_index), slot_); }

 private:
  ResourceUsers* users_;
  uint16_t slot_;
};

template <class Adapter>
concept SlotTagAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables, uint32_t index) {
  { a.subtag(scene, tables, index) } -> std::convertible_to<uint16_t>;
};

template <class Adapter>
concept BatchMountAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                     uint8_t primary_slot, std::span<MountItem<typename Adapter::Handle>> mounts,
                                     std::span<UnmountItem<typename Adapter::Handle>> unmounts) {
  { a.handles_slot_batch(primary_slot) } -> std::convertible_to<bool>;
  a.mount_batch(scene, tables, primary_slot, mounts);
  a.unmount_batch(primary_slot, unmounts);
};

template <class Adapter>
concept BatchChromeAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                      typename Adapter::Handle& handle, uint32_t index) {
  a.sync_node_chrome(scene, tables, handle, index);
};

template <class Adapter>
concept TagRecreationAdapter = requires(Adapter& a, uint32_t old_tag, uint32_t new_tag) {
  { a.recreates_on_tag_change(old_tag, new_tag) } -> std::convertible_to<bool>;
};

template <class Adapter>
concept TablePrepareAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                       const TableReader& table, std::span<const uint32_t> dirty_owners,
                                       std::span<const uint32_t> detached_owners,
                                       std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder) {
  { a.wants_table_prepare(static_cast<uint8_t>(table.slot())) } -> std::convertible_to<bool>;
  a.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder);
};

template <class Adapter>
concept TableSyncAdapter = requires(Adapter& a, const SceneReader& scene, const SceneTables& tables,
                                    const TableReader& table,
                                    std::span<const SyncItem<typename Adapter::Handle>> items,
                                    std::span<const uint32_t> detached_owners) {
  { a.wants_table_sync(static_cast<uint8_t>(table.slot())) } -> std::convertible_to<bool>;
  a.sync_batch(scene, tables, table, items, detached_owners);
};

template <class Adapter>
concept PaintInvalidationAdapter = requires(Adapter& a, uint32_t id, typename Adapter::Handle& handle,
                                            uint16_t table_slot) {
  a.invalidate_paint(id, handle, table_slot);
};

template <class Adapter>
concept TableWatchAdapter = requires(const Adapter& a, const NvNodeRow& row) {
  { a.has_children_watchers() } -> std::convertible_to<bool>;
  { a.has_typography_watchers() } -> std::convertible_to<bool>;
  a.for_each_children_watcher(row, [](uint8_t) {});
  a.for_each_typography_watcher(row, [](uint8_t) {});
};

template <class Adapter>
concept ExtraTableWatchAdapter = requires(const Adapter& a, const NvNodeRow& row) {
  { a.has_visual_watchers() } -> std::convertible_to<bool>;
  { a.has_interaction_watchers() } -> std::convertible_to<bool>;
  a.for_each_visual_watcher(row, [](uint8_t) {});
  a.for_each_interaction_watcher(row, [](uint8_t) {});
};

/// Zero-alloc steady-state flat counting-sort bucketer keyed by `primary_slot` (`0..127` or NONE).
template <class T>
class SlotBuckets {
 public:
  static constexpr size_t kBucketCount = kMaxBatchTableSlots + 1u;

  void clear() noexcept { items_.clear(); sorted_.clear(); }
  [[nodiscard]] bool empty() const noexcept { return items_.empty(); }
  void push(uint8_t primary_slot, T item) { items_.push_back(Entry{primary_slot, std::move(item)}); }

  template <class Fn>
  void flush(Fn&& fn) {
    if (items_.empty()) return;
    std::array<uint32_t, kBucketCount> counts{}, offsets{};
    for (const Entry& e : items_) ++counts[bucket_of(e.primary_slot)];
    uint32_t total = 0u;
    for (size_t b = 0u; b < kBucketCount; ++b) { offsets[b] = total; total += counts[b]; }
    sorted_.resize(total);
    std::array<uint32_t, kBucketCount> cursor = offsets;
    for (Entry& e : items_) sorted_[cursor[bucket_of(e.primary_slot)]++] = std::move(e.item);
    items_.clear();
    for (size_t b = 0u; b < kBucketCount; ++b) {
      if (counts[b] == 0u) continue;
      const uint8_t slot = b < kMaxBatchTableSlots ? static_cast<uint8_t>(b) : static_cast<uint8_t>(NV_PRIMARY_SLOT_NONE);
      fn(slot, std::span<T>(sorted_.data() + offsets[b], counts[b]));
    }
    sorted_.clear();
  }

 private:
  struct Entry { uint8_t primary_slot = NV_PRIMARY_SLOT_NONE; T item{}; };
  [[nodiscard]] static constexpr size_t bucket_of(uint8_t s) noexcept {
    return s < kMaxBatchTableSlots ? static_cast<size_t>(s) : kMaxBatchTableSlots;
  }
  std::vector<Entry> items_;
  std::vector<T> sorted_;
};

/// Flat per-table-slot (`0..127`) `uint32_t` bucketer with O(1) lookup and zero memset when empty.
class TableSlotIds {
 public:
  static constexpr size_t kTableCount = kMaxBatchTableSlots;

  void clear() noexcept {
    if (!dirty_ && !finalized_) return;
    raw_.clear();
    sorted_.clear();
    if (dirty_) { offsets_.fill(0u); counts_.fill(0u); dirty_ = false; }
    finalized_ = false;
  }

  [[nodiscard]] bool empty() const noexcept { return !dirty_; }
  void push(uint8_t slot, uint32_t value) {
    if (slot < kTableCount) { raw_.push_back(Pair{slot, value}); dirty_ = true; }
  }

  void finalize() {
    if (finalized_ && raw_.empty()) return;
    if (!dirty_) { finalized_ = true; return; }
    offsets_.fill(0u);
    counts_.fill(0u);
    if (raw_.empty()) { sorted_.clear(); dirty_ = false; finalized_ = true; return; }
    for (const Pair& p : raw_) ++counts_[p.slot];
    uint32_t total = 0u;
    for (size_t s = 0u; s < kTableCount; ++s) { offsets_[s] = total; total += counts_[s]; }
    sorted_.resize(total);
    std::array<uint32_t, kTableCount> cursor = offsets_;
    for (const Pair& p : raw_) sorted_[cursor[p.slot]++] = p.value;
    raw_.clear();
    finalized_ = true;
  }

  [[nodiscard]] std::span<const uint32_t> of(uint8_t slot) const noexcept {
    if (!dirty_ || !finalized_ || slot >= kTableCount || counts_[slot] == 0u) return {};
    return std::span<const uint32_t>(sorted_.data() + offsets_[slot], counts_[slot]);
  }

 private:
  struct Pair { uint8_t slot = 0u; uint32_t value = 0u; };
  std::vector<Pair> raw_;
  std::vector<uint32_t> sorted_;
  std::array<uint32_t, kTableCount> offsets_{}, counts_{};
  bool dirty_ = false, finalized_ = false;
};

/// Binds the core extra resources (`font_family`, `font_variations`, `font_features`, `border_shape`,
/// `box_borders`, plus any non-zero paragraph run `font_family` / `font_variations` / `font_features`)
/// sharing `kCoreSlot`; both per-node and batch paths go through here so neither clobbers the other's ids.
inline void bind_core_extras(ResourceUsers& users, uint32_t index, uint32_t font_family, uint32_t font_variations,
                             uint32_t font_features, uint32_t border_shape, uint32_t box_borders = 0u,
                             uint32_t mask_image = 0u, const NvTextParagraphView* para = nullptr) {
  std::array<uint32_t, 16u> stack_ids{};
  size_t count = 0u;
  std::vector<uint32_t> heap_ids;
  const auto push_unique = [&](uint32_t id) {
    if (id == 0u) return;
    if (heap_ids.empty()) {
      for (size_t k = 0u; k < count; ++k) if (stack_ids[k] == id) return;
      if (count < stack_ids.size()) { stack_ids[count++] = id; return; }
      heap_ids.assign(stack_ids.begin(), stack_ids.end());
    } else if (std::find(heap_ids.begin(), heap_ids.end(), id) != heap_ids.end()) {
      return;
    }
    heap_ids.push_back(id);
  };
  push_unique(font_family);
  push_unique(font_variations);
  push_unique(font_features);
  push_unique(border_shape);
  push_unique(box_borders);
  push_unique(mask_image);
  if (para != nullptr && para->runs != nullptr) {
    for (uint32_t r = 0u; r < para->run_count; ++r) {
      push_unique(para->runs[r].font_family);
      push_unique(para->runs[r].font_variations);
      push_unique(para->runs[r].font_features);
    }
  }
  if (!heap_ids.empty()) {
    users.set_extra(index, heap_ids, ResourceUsers::kCoreSlot);
  } else if (count > 0u) {
    users.set_extra(index, std::span<const uint32_t>(stack_ids.data(), count), ResourceUsers::kCoreSlot);
  } else {
    users.clear_slot(index, ResourceUsers::kCoreSlot);
  }
}

inline void bind_chrome_resources(const SceneReader& scene, const SceneTables& tables, uint32_t index,
                                  const NvNodeRow& row, ResourceUsers& users) {
  const RowRef v = tables.visual.at(index, row);
  const RowRef a = tables.accessibility.at(index, row);
  users.set(index, ResourceUsers::Ids{v.bits(NV_TABLE_VISUAL_BOX_SHADOWS), v.bits(NV_TABLE_VISUAL_BACKGROUND_FILL),
                                      a.bits(NV_TABLE_ACCESSIBILITY_RELATIONS), v.bits(NV_TABLE_VISUAL_CLIP_PATH)});
  const RowRef t = tables.typography.at(index, row);
  const auto para = scene.paragraph_view(index);
  bind_core_extras(users, index, t.bits(NV_TABLE_TYPOGRAPHY_FONT_FAMILY), t.bits(NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS),
                   t.bits(NV_TABLE_TYPOGRAPHY_FONT_FEATURES), v.bits(NV_TABLE_VISUAL_BORDER_SHAPE),
                   v.bits(NV_TABLE_VISUAL_BOX_BORDERS), v.bits(NV_TABLE_VISUAL_MASK_IMAGE), para ? &*para : nullptr);
}

template <class Adapter, class Entry>
[[nodiscard]] bool should_recreate_node(Adapter& adapter, TreeSyncMode mode, const Entry& e, uint32_t new_tag,
                                        bool new_is_batch) noexcept {
  if constexpr (BatchMountAdapter<Adapter>) {
    if (e.batch_mounted != new_is_batch) return true;
  }
  if (e.tag == new_tag) return false;
  if constexpr (TagRecreationAdapter<Adapter>) return adapter.recreates_on_tag_change(e.tag, new_tag);
  else return mode == TreeSyncMode::RetainedView;
}

template <class Adapter, class Entry>
inline void copy_entry_table_set(Entry& e, const NvNodeRow* row) noexcept {
  if constexpr (TablePrepareAdapter<Adapter> || TableSyncAdapter<Adapter>) {
    if (row != nullptr) {
      for (size_t w = 0u; w < 4u; ++w) e.table_set[w] = row->table_set[w];
    }
  }
}

template <class Adapter>
[[nodiscard]] inline bool adapter_wants_prep(Adapter& a, uint8_t slot) noexcept {
  if constexpr (TablePrepareAdapter<Adapter>) return a.wants_table_prepare(slot);
  else return false;
}

template <class Adapter>
[[nodiscard]] inline bool adapter_wants_sync(Adapter& a, uint8_t slot) noexcept {
  if constexpr (TableSyncAdapter<Adapter>) return a.wants_table_sync(slot);
  else return false;
}

/// Reusable batch scratch buffers and table-major passes for `RetainedTree`.
template <class Handle>
struct BatchSyncState {
  SlotBuckets<UnmountItem<Handle>> unmounts;
  SlotBuckets<MountItem<Handle>> mounts;
  TableSlotIds res_dirty, removed_by_slot, extra_dirty;
  std::vector<uint32_t> mounted_nodes, moved_nodes, table_dirty, table_detached, slot_res_dirty;
  std::vector<SyncItem<Handle>> table_sync;
  ParamOverrideTracker param_tracker;
  uint32_t batch_epoch = 0u;

  void reset_param_overrides() noexcept { param_tracker.clear(); }

  void clear() noexcept {
    unmounts.clear(); mounts.clear(); res_dirty.clear(); removed_by_slot.clear(); extra_dirty.clear();
    mounted_nodes.clear(); moved_nodes.clear(); table_dirty.clear();
    table_detached.clear(); slot_res_dirty.clear(); table_sync.clear();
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
  void record_removed_tables(Adapter& adapter, const uint32_t (&table_set)[4], uint32_t id) {
    if constexpr (TablePrepareAdapter<Adapter> || TableSyncAdapter<Adapter>) {
      if ((table_set[0] | table_set[1] | table_set[2] | table_set[3]) == 0u) return;
      for (uint32_t w = 0u; w < 4u; ++w) {
        for (uint32_t bits = table_set[w]; bits != 0u; bits &= bits - 1u) {
          const uint8_t s = static_cast<uint8_t>((w << 5u) | static_cast<uint32_t>(std::countr_zero(bits)));
          if (adapter_wants_prep(adapter, s) || adapter_wants_sync(adapter, s)) removed_by_slot.push(s, id);
        }
      }
    }
  }

  template <class Entry, class Adapter>
  bool try_queue_unmount(Entry& e, uint32_t i, Adapter& adapter, ResourceUsers& users, bool incremental) {
    if constexpr (BatchMountAdapter<Adapter>) {
      if (e.live && e.batch_mounted && i != kRootIndex) {
        if (incremental) record_removed_tables(adapter, e.table_set, e.id);
        unmounts.push(tag_primary_slot(e.tag), UnmountItem<Handle>{e.id, i, e.tag, std::move(e.handle)});
        users.clear(i);
        e.live = e.contents = e.batch_mounted = false;
        e.table_set[0] = e.table_set[1] = e.table_set[2] = e.table_set[3] = 0u;
        e.handle = Handle{};
        return true;
      }
    }
    return false;
  }

  template <class Entry, class Adapter, class DestroyFn, class StyleFn>
  bool try_visit_batch(const SceneReader& scene, const SceneTables& tables, Adapter& adapter, TreeSyncMode mode,
                       Entry& e, uint32_t i, bool from_move, ResourceUsers& users, std::vector<uint32_t>& relink,
                       bool& top_layers_dirty, DestroyFn&& on_destroy, StyleFn&& on_style) {
    if constexpr (SlotTagAdapter<Adapter> && BatchMountAdapter<Adapter>) {
      if (i == kRootIndex) return false;
      const NvNodeRow& row = *scene.row(i);
      if (!adapter.handles_slot_batch(row.primary_slot)) return false;
      const uint32_t id = make_node_id(i, row.generation);
      const uint32_t new_tag = make_node_tag(row.primary_slot, static_cast<uint16_t>(adapter.subtag(scene, tables, i)));
      e.contents = false;
      if (e.live && (e.id != id || should_recreate_node(adapter, mode, e, new_tag, true))) on_destroy();
      const bool was_live = e.live;
      if (!e.live) {
        e.id = id; e.tag = new_tag; e.live = e.batch_mounted = true;
        mounts.push(row.primary_slot, MountItem<Handle>{id, i, new_tag, &e.handle});
        mounted_nodes.push_back(id);
        relink.push_back(i);
        if (const uint32_t parent = box_parent(scene, i, row); parent != 0u) relink.push_back(node_index(parent));
        top_layers_dirty = top_layers_dirty || scene.top_layer_state(id) == NV_TOP_LAYER_STATE_HOISTED;
      } else {
        e.tag = new_tag;
        if constexpr (BatchChromeAdapter<Adapter>) {
          adapter.sync_node_chrome(scene, tables, e.handle, i);
          if (adapter_wants_sync(adapter, row.primary_slot) || adapter_wants_prep(adapter, row.primary_slot)) extra_dirty.push(row.primary_slot, id);
        }
        if (from_move) moved_nodes.push_back(id);
      }
      if constexpr (BatchChromeAdapter<Adapter>) bind_chrome_resources(scene, tables, i, row, users);
      copy_entry_table_set<Adapter>(e, &row);
      bool watch_typo = false;
      if constexpr (TableWatchAdapter<Adapter>) watch_typo = adapter.has_typography_watchers();
      if (row.child_len != 0u || tables.typography.has(i) || watch_typo) on_style(was_live);
      return true;
    } else return false;
  }

  template <class Adapter>
  void flush_unmounts(Adapter& adapter) {
    if constexpr (BatchMountAdapter<Adapter>) {
      unmounts.flush([&](uint8_t slot, std::span<UnmountItem<Handle>> items) { adapter.unmount_batch(slot, items); });
    }
  }

  template <class Adapter>
  void flush_mounts(const SceneReader& scene, const SceneTables& tables, Adapter& adapter) {
    if constexpr (BatchMountAdapter<Adapter>) {
      flush_unmounts(adapter);
      mounts.flush([&](uint8_t slot, std::span<MountItem<Handle>> items) {
        adapter.mount_batch(scene, tables, slot, items);
      });
    }
  }

  template <class Entry, class Adapter>
  void notify_paint_invalidations(const SceneReader& scene, std::vector<Entry>& entries, Adapter& adapter) {
    if constexpr (PaintInvalidationAdapter<Adapter>) {
      if (res_dirty.empty()) return;
      for (uint8_t slot = 0u; slot < kMaxBatchTableSlots; ++slot) {
        const auto views = res_dirty.of(slot);
        if (views.empty()) continue;
        const uint32_t mark = next_epoch(entries);
        for (const uint32_t idx : views) {
          if (idx >= entries.size() || !entries[idx].live || idx == kRootIndex || entries[idx].batch_stamp == mark) continue;
          if (!scene.is_live(idx) || scene.is_inline(idx) || is_display_contents(scene, idx) ||
              !scene.has_table(idx, slot) || scene.node_id(idx) != entries[idx].id) continue;
          entries[idx].batch_stamp = mark;
          adapter.invalidate_paint(entries[idx].id, entries[idx].handle, slot);
        }
      }
    }
  }

  template <class Adapter>
  void propagate_extra_watchers(const SceneReader& scene, const SceneTables& tables, const Adapter& adapter) {
    if constexpr (ExtraTableWatchAdapter<Adapter>) {
      if (adapter.has_visual_watchers()) {
        const auto mark_vis = [&](std::span<const uint32_t> owners) {
          for (const uint32_t nid : owners) {
            const uint32_t idx = node_index(nid);
            if (!scene.is_live(idx) || scene.node_id(idx) != nid) continue;
            if (const NvNodeRow* r = scene.row(idx)) {
              adapter.for_each_visual_watcher(*r, [&](uint8_t s) { extra_dirty.push(s, nid); });
            }
          }
        };
        mark_vis(tables.visual.dirty_owners());
        mark_vis(tables.visual.detached_owners());
      }
      if (adapter.has_interaction_watchers()) {
        std::vector<uint32_t> stack;
        const auto push_owners = [&](std::span<const uint32_t> owners) {
          for (const uint32_t nid : owners) {
            const uint32_t idx = node_index(nid);
            if (scene.is_live(idx) && scene.node_id(idx) == nid) stack.push_back(idx);
          }
        };
        push_owners(tables.interaction.dirty_owners());
        push_owners(tables.interaction.detached_owners());
        const uint32_t cap = scene.node_capacity();
        uint32_t visited = 0u;
        while (!stack.empty() && visited < cap) {
          const uint32_t cur = stack.back();
          stack.pop_back();
          ++visited;
          const NvNodeRow* r = scene.is_live(cur) ? scene.row(cur) : nullptr;
          if (r == nullptr) continue;
          const uint32_t cid = make_node_id(cur, r->generation);
          adapter.for_each_interaction_watcher(*r, [&](uint8_t s) { extra_dirty.push(s, cid); });
          if (const auto kids = scene.node_children(cur)) {
            for (const uint32_t child : *kids) {
              const uint32_t cidx = node_index(child);
              if (scene.is_live(cidx) && scene.node_id(cidx) == child) stack.push_back(cidx);
            }
          }
        }
      }
    }
  }

  template <class Adapter>
  void collect_param_override_dirty(const SceneReader& scene, Adapter& adapter, bool full) {
    if constexpr (TablePrepareAdapter<Adapter> || TableSyncAdapter<Adapter>) {
      param_tracker.diff_changed_nodes(scene.scene_epoch(), scene.param_overrides(), full, [&](uint32_t nid) {
        const uint32_t idx = node_index(nid);
        if (!scene.is_live(idx) || scene.node_id(idx) != nid) return;
        if (const NvNodeRow* r = scene.row(idx)) {
          for (uint32_t w = 0u; w < 4u; ++w) {
            for (uint32_t bits = r->table_set[w]; bits != 0u; bits &= bits - 1u) {
              const uint8_t s = static_cast<uint8_t>((w << 5u) | static_cast<uint32_t>(std::countr_zero(bits)));
              if (adapter_wants_prep(adapter, s) || adapter_wants_sync(adapter, s)) extra_dirty.push(s, nid);
            }
          }
        }
      });
    }
  }

  template <class Entry, class Adapter>
  void sync_tables(const SceneReader& scene, const SceneTables& tables, std::vector<Entry>& entries,
                   ResourceUsers& users, Adapter& adapter, bool full) {
    if constexpr (TablePrepareAdapter<Adapter> || TableSyncAdapter<Adapter>) {
      for (uint32_t ti = 0u, count = scene.table_count(); ti < count; ++ti) {
        const std::optional<TableReader> opt = scene.table(ti);
        if (!opt) continue;
        const TableReader& t = *opt;
        const uint8_t slot = static_cast<uint8_t>(t.slot());
        const bool want_prep = adapter_wants_prep(adapter, slot);
        const bool want_sync = adapter_wants_sync(adapter, slot);
        if (!want_prep && !want_sync) continue;

        std::span<const uint32_t> detached;
        if (!full) {
          const auto raw_det = t.detached_owners();
          const auto rem_det = removed_by_slot.of(slot);
          if (rem_det.empty()) {
            detached = raw_det;
          } else {
            table_detached.assign(raw_det.begin(), raw_det.end());
            for (const uint32_t nid : rem_det) {
              const uint32_t idx = node_index(nid);
              if (scene.is_live(idx) && !scene.is_inline(idx) && !is_display_contents(scene, idx) &&
                  scene.has_table(idx, slot) && scene.node_id(idx) == nid) continue;
              if (raw_det.empty() || std::find(raw_det.begin(), raw_det.end(), nid) == raw_det.end()) {
                table_detached.push_back(nid);
              }
            }
            detached = table_detached;
          }
        }
        for (const uint32_t nid : detached) {
          if (const uint32_t idx = node_index(nid); idx < entries.size()) users.clear_slot(idx, slot);
        }

        slot_res_dirty.clear();
        if (const auto res_views = res_dirty.of(slot); !res_views.empty()) {
          const uint32_t mark = next_epoch(entries);
          for (const uint32_t idx : res_views) {
            if (idx >= entries.size() || !entries[idx].live || entries[idx].batch_stamp == mark) continue;
            if (!scene.is_live(idx) || scene.is_inline(idx) || is_display_contents(scene, idx) ||
                !scene.has_table(idx, slot) || scene.node_id(idx) != entries[idx].id) continue;
            entries[idx].batch_stamp = mark;
            slot_res_dirty.push_back(entries[idx].id);
          }
        }

        table_dirty.clear();
        const uint32_t dmark = next_epoch(entries);
        const auto add_dirty = [&](uint32_t nid) {
          const uint32_t idx = node_index(nid);
          if (idx >= entries.size() || entries[idx].batch_stamp == dmark) return;
          if (!scene.is_live(idx) || scene.is_inline(idx) || is_display_contents(scene, idx) ||
              scene.node_id(idx) != nid) return;
          entries[idx].batch_stamp = dmark;
          entries[idx].table_set[slot >> 5u] |= (uint32_t{1} << (slot & 31u));
          table_dirty.push_back(nid);
        };
        if (full) {
          for (uint32_t r = 0u, rc = t.row_count(); r < rc; ++r) {
            const uint32_t raw = t.owner(r).value_or(0u);
            if (!t.is_sparse()) { if (scene.has_table(raw, slot)) add_dirty(scene.node_id(raw)); }
            else add_dirty(raw);
          }
        } else {
          for (const uint32_t nid : t.dirty_owners()) add_dirty(nid);
          for (const uint32_t nid : extra_dirty.of(slot)) add_dirty(nid);
          for (const uint32_t nid : mounted_nodes) {
            if (scene.has_table(node_index(nid), slot)) add_dirty(nid);
          }
        }

        const bool prep_work = !table_dirty.empty() || !detached.empty() || !slot_res_dirty.empty();
        if constexpr (TablePrepareAdapter<Adapter>) {
          if (want_prep && (prep_work || full)) {
            ResourceBinder binder(users, slot);
            adapter.prepare_batch(scene, tables, t, table_dirty, detached, slot_res_dirty, binder);
          }
        }
        if constexpr (TableSyncAdapter<Adapter>) {
          if (want_sync && (prep_work || !moved_nodes.empty())) {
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
            if (!full) {
              for (const uint32_t nid : moved_nodes) {
                if (scene.has_table(node_index(nid), slot)) add_sync(nid);
              }
            }
            if (!table_sync.empty() || !detached.empty()) adapter.sync_batch(scene, tables, t, table_sync, detached);
          }
        }
      }
    }
  }
};

}  // namespace nv::host
