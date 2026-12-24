// Per-node `nv.context_menu` resource decoder cache (`ContextMenuCache`), resolved state, and
// row resolver shared across C++20 desktop leaves (Apple, GTK4, Qt 6, Windows).
#pragma once

#include <nv/context_menu/state.hpp>

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <unordered_map>
#include <vector>

namespace nv::context_menu {

/// Fully resolved state for one `nv.context_menu` node.
struct ContextMenuResolvedState {
  MenuSpec spec;
  DeferredPayload deferred;
  bool disabled = false;
  bool core_disabled = false;
  bool rtl = false;
  std::string label;
  uint32_t dismiss_revision = 0u;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  friend bool operator==(const ContextMenuResolvedState&, const ContextMenuResolvedState&) = default;
};

/// Per-node resource decoder and `ResourceBinder` subscription cache shared across desktop leaves.
class ContextMenuCache {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      entries_.erase(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    const auto sync_owner = [&](uint32_t nid, bool force) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t spec_res = table.resource(*row, NV_TABLE_CONTEXT_MENU_SPEC).value_or(0u);
      const uint32_t def_res = table.resource(*row, NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION).value_or(0u);
      const uint32_t res_ids[2] = {spec_res, def_res};
      binder.set(nid, std::span<const uint32_t>(res_ids, 2u));

      auto [it, inserted] = entries_.try_emplace(nid);
      Cached& c = it->second;
      if (inserted || c.spec_res != spec_res || force) {
        c.spec_res = spec_res;
        const auto bytes = resources.get(spec_res, kSpecResourceKind);
        if (inserted || !std::ranges::equal(bytes, c.spec_bytes)) {
          c.spec_bytes.assign(bytes.begin(), bytes.end());
          (void)decode_spec(c.spec_bytes, c.spec);
        }
      }
      if (inserted || c.def_res != def_res || force) {
        c.def_res = def_res;
        const auto bytes = resources.get(def_res, kDeferredResourceKind);
        if (inserted || !std::ranges::equal(bytes, c.def_bytes)) {
          c.def_bytes.assign(bytes.begin(), bytes.end());
          (void)decode_deferred(c.def_bytes, c.deferred);
        }
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  struct Cached {
    uint32_t spec_res = 0u;
    uint32_t def_res = 0u;
    std::vector<uint8_t> spec_bytes;
    std::vector<uint8_t> def_bytes;
    MenuSpec spec;
    DeferredPayload deferred;
  };

  [[nodiscard]] const Cached* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  void erase(uint32_t node_id) { entries_.erase(node_id); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Cached> entries_;
};

/// Resolves one `nv.context_menu` node row + cached resources into `out`.
[[nodiscard]] inline bool resolve_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                        const host::TableReader& table, uint32_t node_index,
                                        const ContextMenuCache::Cached* cached, ContextMenuResolvedState& out) {
  const auto row_idx = table.row_of_node(node_index);
  if (!row_idx) return false;
  const host::RowRef r(&table, *row_idx, &NV_TABLE_CONTEXT_MENU_DESC);
  out = ContextMenuResolvedState{};
  if (cached != nullptr) {
    out.spec = cached->spec;
    out.deferred = cached->deferred;
  }
  out.disabled = r.boolean(NV_TABLE_CONTEXT_MENU_DISABLED);
  out.label.assign(r.str(NV_TABLE_CONTEXT_MENU_LABEL, scene));
  out.dismiss_revision = r.opt_u32(NV_TABLE_CONTEXT_MENU_DISMISS_REVISION).value_or(0u);
  out.rtl = scene.is_rtl(node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  return true;
}

}  // namespace nv::context_menu
