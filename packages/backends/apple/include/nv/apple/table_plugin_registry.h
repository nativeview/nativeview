#pragma once

// Slot-indexed 128-slot O(1) registry of Apple component plugins (`PaintComponent` and
// `NativeViewComponent`).
//
// Each registered plugin resolves its `table_key()` -> `slot` (`0..127`) once per
// `(scene_epoch, table_count, revision)` into a dense 128-slot LUT and 128-bit bitmasks,
// eliminating all per-node linear `plugin->matches(node)` loops.

#import <nv/apple/table_plugin.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cstdint>
#include <memory>
#include <unordered_set>
#include <vector>

namespace nv::apple {

struct RegisteredComponent {
  uint64_t key = 0u;
  uint8_t tag_id = 0u;
  int32_t priority = 0;
  uint64_t order = 0u;
  std::shared_ptr<ComponentPlugin> plugin;
  std::shared_ptr<ComponentPlugin> (*factory)(void *) = nullptr;
  void *factory_ctx = nullptr;
};

class TablePluginRegistry {
 public:
  static constexpr size_t kMaxSlots = 128u;
  static constexpr uint8_t kMaxTagId = 0x7Fu;

  bool add(std::shared_ptr<ComponentPlugin> plugin) {
    if (!plugin) return false;
    const uint64_t key = plugin->table_key();
    const int32_t prio = plugin->priority();
    return insert_entry(key, prio, std::move(plugin), nullptr, nullptr);
  }

  bool add_lazy(LazyPluginDescriptor desc) {
    if (desc.table_key == 0u || desc.factory == nullptr) return false;
    return insert_entry(desc.table_key, desc.priority, nullptr, desc.factory, desc.ctx);
  }

  /// The table key of every registered plugin, eager or lazy (what this host realizes).
  [[nodiscard]] std::vector<uint64_t> table_keys() const {
    std::vector<uint64_t> keys;
    keys.reserve(entries_.size());
    for (const RegisteredComponent &entry : entries_) keys.push_back(entry.key);
    return keys;
  }

  void bind(const nv::host::SceneReader &scene) noexcept {
    const bool rebuild = !bound_ || bound_epoch_ != scene.scene_epoch() ||
                         bound_table_count_ != scene.table_count() || bound_revision_ != revision_;
    if (rebuild) {
      by_slot_.fill(nullptr);
      view_mask_.fill(0u);
      priority_count_ = 0u;
    }
    for (RegisteredComponent &entry : entries_) {
      if (!rebuild) {
        if (entry.plugin) entry.plugin->bind(scene);
        continue;
      }
      const auto tbl = scene.find_table(nv::host::Key64{entry.key});
      if (!tbl || tbl->slot() >= kMaxSlots) {
        if (entry.plugin) entry.plugin->bind(scene);
        continue;
      }
      if (!entry.plugin && entry.factory != nullptr) {
        try {
          entry.plugin = entry.factory(entry.factory_ctx);
        } catch (...) {
          entry.plugin.reset();
        }
        entry.factory = nullptr;
        entry.factory_ctx = nullptr;
      }
      if (!entry.plugin) continue;
      entry.plugin->set_reduced_motion(reduced_);
      entry.plugin->bind(scene);
      const uint8_t s = static_cast<uint8_t>(tbl->slot());
      by_slot_[s] = &entry;
      if (entry.plugin->kind() == PluginKind::NativeView) {
        view_mask_[s >> 5u] |= uint32_t{1} << (s & 31u);
        priority_order_[priority_count_++] = s;
      }
    }
    bound_ = true;
    bound_epoch_ = scene.scene_epoch();
    bound_table_count_ = scene.table_count();
    bound_revision_ = revision_;
  }

  [[nodiscard]] size_t registered_count() const noexcept { return entries_.size(); }
  [[nodiscard]] size_t materialized_count() const noexcept {
    size_t n = 0u;
    for (const RegisteredComponent &e : entries_) {
      if (e.plugin != nullptr) ++n;
    }
    return n;
  }

  [[nodiscard]] const RegisteredComponent *at_slot(uint8_t slot) const noexcept {
    return slot < kMaxSlots ? by_slot_[slot] : nullptr;
  }
  [[nodiscard]] bool has_slot(uint8_t slot) const noexcept { return at_slot(slot) != nullptr; }
  [[nodiscard]] PaintComponent *paint_at(uint8_t slot) const noexcept {
    const RegisteredComponent *e = at_slot(slot);
    return e && e->plugin && e->plugin->kind() == PluginKind::Paint
               ? static_cast<PaintComponent *>(e->plugin.get())
               : nullptr;
  }
  [[nodiscard]] NativeViewComponent *native_view_at(uint8_t slot) const noexcept {
    const RegisteredComponent *e = at_slot(slot);
    return e && e->plugin && e->plugin->kind() == PluginKind::NativeView
               ? static_cast<NativeViewComponent *>(e->plugin.get())
               : nullptr;
  }
  [[nodiscard]] bool has_native_views() const noexcept { return priority_count_ != 0u; }

  [[nodiscard]] const RegisteredComponent *match_view_bitset(const uint32_t (&ts)[4]) const noexcept {
    const uint32_t m[4]{ts[0] & view_mask_[0], ts[1] & view_mask_[1], ts[2] & view_mask_[2], ts[3] & view_mask_[3]};
    if ((m[0] | m[1] | m[2] | m[3]) == 0u) return nullptr;
    if (std::popcount(m[0]) + std::popcount(m[1]) + std::popcount(m[2]) + std::popcount(m[3]) == 1) {
      const uint32_t slot = m[0] ? std::countr_zero(m[0])
                          : m[1] ? 32u + std::countr_zero(m[1])
                          : m[2] ? 64u + std::countr_zero(m[2])
                                 : 96u + std::countr_zero(m[3]);
      return by_slot_[slot];
    }
    for (uint8_t i = 0u; i < priority_count_; ++i) {
      const uint8_t s = priority_order_[i];
      if ((m[s >> 5u] & (uint32_t{1} << (s & 31u))) != 0u) return by_slot_[s];
    }
    return nullptr;
  }

  void clear_paint_state() noexcept {
    for (const RegisteredComponent &e : entries_)
      if (e.plugin && e.plugin->kind() == PluginKind::Paint)
        static_cast<PaintComponent *>(e.plugin.get())->clear();
  }
  void clear_all_plugins() noexcept {
    for (const RegisteredComponent &e : entries_)
      if (e.plugin) e.plugin->clear();
  }
  void set_reduced_motion(bool reduced) noexcept {
    if (reduced_ == reduced) return;
    reduced_ = reduced;
    for (const auto &entry : entries_) if (entry.plugin) entry.plugin->set_reduced_motion(reduced);
  }
  void notify_memory_pressure(NvMemoryPressureLevel level) noexcept {
    for (const RegisteredComponent &e : entries_)
      if (e.plugin) e.plugin->on_memory_pressure(level);
  }
  void prune_paint_state(const nv::host::SceneReader &scene) noexcept {
    for (const RegisteredComponent &e : entries_)
      if (e.plugin && e.plugin->kind() == PluginKind::Paint)
        static_cast<PaintComponent *>(e.plugin.get())->prune_inactive(scene);
  }
  void resync_paint_nodes(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                          std::vector<uint32_t> &extra, const std::unordered_set<uint32_t> &prepared,
                          nv::host::ResourceUsers &res_users, NvAppleResourceProvider resources,
                          NvAppleInvalidateNode invalidate_node) {
    if (extra.empty()) return;
    std::sort(extra.begin(), extra.end());
    extra.erase(std::unique(extra.begin(), extra.end()), extra.end());
    res_users.reserve_views(scene.node_capacity());
    for (const uint32_t nid : extra) {
      if (prepared.contains(nid)) continue;
      const uint32_t idx = nv::host::node_index(nid);
      const NvNodeRow *row = scene.is_live(idx) && scene.node_id(idx) == nid ? scene.row(idx) : nullptr;
      PaintComponent *pc = row != nullptr ? paint_at(row->primary_slot) : nullptr;
      if (pc == nullptr) continue;
      if (const auto tbl = scene.find_table(nv::host::Key64{pc->table_key()})) {
        nv::host::ResourceBinder binder(res_users, row->primary_slot);
        pc->prepare_batch(scene, tables, *tbl, std::span<const uint32_t>(&nid, 1u), {}, {},
                          binder, resources, invalidate_node, false);
      }
    }
  }

 private:
  bool reduced_ = false;
  bool insert_entry(uint64_t key, int32_t priority, std::shared_ptr<ComponentPlugin> plugin,
                    std::shared_ptr<ComponentPlugin> (*factory)(void *), void *factory_ctx) {
    uint8_t tag_id = 0u;
    for (uint32_t tries = 0u; tries < kMaxTagId && tag_id == 0u; ++tries) {
      if (next_tag_id_ == 0u || next_tag_id_ > kMaxTagId) next_tag_id_ = 1u;
      const uint8_t cand = next_tag_id_++;
      if (std::none_of(entries_.begin(), entries_.end(),
                       [cand](const RegisteredComponent &e) { return e.tag_id == cand; })) {
        tag_id = cand;
      }
    }
    if (tag_id == 0u) return false;
    std::erase_if(entries_, [key](const RegisteredComponent &e) { return e.key == key; });
    entries_.push_back(RegisteredComponent{key, tag_id, priority, next_order_++, std::move(plugin),
                                           factory, factory_ctx});
    std::stable_sort(entries_.begin(), entries_.end(),
                     [](const RegisteredComponent &a, const RegisteredComponent &b) {
                       return a.priority != b.priority ? a.priority > b.priority : a.order < b.order;
                     });
    ++revision_;
    return true;
  }

  std::vector<RegisteredComponent> entries_;
  std::array<const RegisteredComponent *, kMaxSlots> by_slot_{};
  std::array<uint32_t, 4> view_mask_{};
  std::array<uint8_t, kMaxSlots> priority_order_{};
  uint8_t priority_count_ = 0u;
  uint8_t next_tag_id_ = 1u;
  uint64_t next_order_ = 1u, revision_ = 0u, bound_revision_ = 0u;
  uint32_t bound_epoch_ = 0u, bound_table_count_ = 0u;
  bool bound_ = false;
};

}  // namespace nv::apple
