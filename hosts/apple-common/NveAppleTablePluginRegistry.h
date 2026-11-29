#pragma once

// The reconciler's opt-in `TablePlugin`s: one per table key, each with a unique non-zero tag id
// (the high half of the view tag, so a node changing plugins recreates its view), ordered by
// descending `priority()` and stable by registration.

#import "NveAppleTablePlugin.h"

#include <algorithm>
#include <cstdint>
#include <memory>
#include <vector>

namespace nve::apple {

struct RegisteredPlugin {
  uint64_t key = 0u;
  uint16_t tag_id = 0u;
  uint64_t order = 0u;
  std::shared_ptr<TablePlugin> plugin;
};

class TablePluginRegistry {
 public:
  /// Registers `plugin`, replacing the one with its `table_key()`; `false` (unchanged) for a null
  /// plugin or when every tag id is taken.
  bool add(std::shared_ptr<TablePlugin> plugin) {
    if (!plugin) return false;
    const uint64_t key = plugin->table_key();
    uint16_t tag_id = 0u;
    for (uint32_t tries = 0u; tries < 0xFFFFu && tag_id == 0u; ++tries) {
      if (next_tag_id_ == 0u) next_tag_id_ = 1u;
      const uint16_t cand = next_tag_id_++;
      const bool in_use =
          std::any_of(entries_.begin(), entries_.end(), [cand](const RegisteredPlugin &e) { return e.tag_id == cand; });
      if (!in_use) tag_id = cand;
    }
    if (tag_id == 0u) return false;
    std::erase_if(entries_, [key](const RegisteredPlugin &e) { return e.key == key; });
    entries_.push_back(RegisteredPlugin{key, tag_id, next_order_++, std::move(plugin)});
    std::stable_sort(entries_.begin(), entries_.end(), [](const RegisteredPlugin &a, const RegisteredPlugin &b) {
      if (a.plugin->priority() != b.plugin->priority()) return a.plugin->priority() > b.plugin->priority();
      return a.order < b.order;
    });
    return true;
  }

  /// The highest-priority plugin claiming `node_index`, if any.
  [[nodiscard]] const RegisteredPlugin *match(uint32_t node_index) const noexcept {
    for (const RegisteredPlugin &e : entries_) {
      if (e.plugin->matches(node_index)) return &e;
    }
    return nullptr;
  }

  [[nodiscard]] const std::vector<RegisteredPlugin> &entries() const noexcept { return entries_; }
  [[nodiscard]] bool empty() const noexcept { return entries_.empty(); }

 private:
  std::vector<RegisteredPlugin> entries_;
  uint16_t next_tag_id_ = 1u;
  uint64_t next_order_ = 1u;
};

}  // namespace nve::apple
