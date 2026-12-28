// NV host runtime: zero-allocation `NvParamOverride` validation, O(log N) lookup, and per-frame
// node-change tracker driving `PaintComponent::prepare_batch` / `NativeViewComponent::sync_batch`.
#pragma once

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <span>
#include <vector>

#include "../../generated/nv_runtime_abi.generated.h"

namespace nv::host {

[[nodiscard]] inline bool param_overrides_valid(std::span<const NvParamOverride> ovs) noexcept {
  for (size_t i = 0u; i < ovs.size(); ++i) {
    if (ovs[i].kind > NV_PARAM_OVERRIDE_KIND_MAX) return false;
    if (i > 0u) {
      const NvParamOverride& prev = ovs[i - 1u];
      const NvParamOverride& cur = ovs[i];
      if (prev.node_id > cur.node_id || (prev.node_id == cur.node_id && prev.key >= cur.key)) return false;
    }
  }
  return true;
}

[[nodiscard]] inline std::span<const NvParamOverride> param_overrides_range(
    std::span<const NvParamOverride> ovs, uint32_t node_id) noexcept {
  struct Cmp {
    bool operator()(const NvParamOverride& o, uint32_t id) const noexcept { return o.node_id < id; }
    bool operator()(uint32_t id, const NvParamOverride& o) const noexcept { return id < o.node_id; }
  };
  const auto [first, last] = std::equal_range(ovs.begin(), ovs.end(), node_id, Cmp{});
  return first == last ? std::span<const NvParamOverride>{}
                       : std::span<const NvParamOverride>(&*first, static_cast<size_t>(last - first));
}

/// Steady-state zero-alloc diff tracker reporting every `NodeId` whose `param_overrides` appeared,
/// changed (kind or bit-exact values), or cleared since the previous frame of the same epoch.
class ParamOverrideTracker {
 public:
  void clear() noexcept {
    prev_.clear();
    has_epoch_ = false;
    last_epoch_ = 0u;
  }

  template <class Fn>
  void diff_changed_nodes(uint32_t scene_epoch, std::span<const NvParamOverride> cur, bool full, Fn&& on_node) {
    if (full || !has_epoch_ || last_epoch_ != scene_epoch) {
      prev_.assign(cur.begin(), cur.end());
      last_epoch_ = scene_epoch;
      has_epoch_ = true;
      return;
    }
    if (prev_.empty() && cur.empty()) return;
    size_t i = 0u, j = 0u;
    uint32_t last_nid = 0u;
    const auto notify = [&](uint32_t nid) {
      if (nid != 0u && nid != last_nid) {
        last_nid = nid;
        on_node(nid);
      }
    };
    while (i < prev_.size() && j < cur.size()) {
      const NvParamOverride& a = prev_[i];
      const NvParamOverride& b = cur[j];
      if (a.node_id < b.node_id || (a.node_id == b.node_id && a.key < b.key)) {
        notify(a.node_id);
        ++i;
      } else if (b.node_id < a.node_id || (b.node_id == a.node_id && b.key < a.key)) {
        notify(b.node_id);
        ++j;
      } else {
        if (a.kind != b.kind || std::memcmp(a.values, b.values, sizeof(a.values)) != 0) notify(a.node_id);
        ++i;
        ++j;
      }
    }
    while (i < prev_.size()) notify(prev_[i++].node_id);
    while (j < cur.size()) notify(cur[j++].node_id);
    prev_.assign(cur.begin(), cur.end());
  }

 private:
  std::vector<NvParamOverride> prev_;
  uint32_t last_epoch_ = 0u;
  bool has_epoch_ = false;
};

}  // namespace nv::host
