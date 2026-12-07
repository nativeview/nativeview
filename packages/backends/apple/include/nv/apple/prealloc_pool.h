#pragma once

#import <nv/apple/scene_reconciler.h>

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/clock.hpp>
#include <nv/host/view_prealloc.hpp>

#include <cstddef>
#include <cstdint>

namespace nv::apple {

/// Thin Apple bridge over `nv::host::ViewPool<NvPlatformView *>`: preallocates pristine views
/// through `NvAppleComponentViewAdapter`, hands them out FIFO on mount, and notifies
/// `nvWillDestroyNativeView:forNodeId:` when draining so scroll observers/delegates never leak.
struct PreallocPoolHost {
  nv::host::ViewPool<NvPlatformView *> pool;

  static constexpr nv::host::PreallocKind to_prealloc_kind(NodeKind kind) noexcept {
    switch (kind) {
      case NodeKind::Text: return nv::host::PreallocKind::Text;
      case NodeKind::Scroll: return nv::host::PreallocKind::Scroll;
      case NodeKind::Container: return nv::host::PreallocKind::Container;
    }
    return nv::host::PreallocKind::Container;
  }

  static constexpr NodeKind to_node_kind(nv::host::PreallocKind kind) noexcept {
    switch (kind) {
      case nv::host::PreallocKind::Text: return NodeKind::Text;
      case nv::host::PreallocKind::Scroll: return NodeKind::Scroll;
      case nv::host::PreallocKind::Container: return NodeKind::Container;
    }
    return NodeKind::Container;
  }

  NvPlatformView * _Nullable acquire_for_node(const NodeView &v) {
    // Selectable iOS text nodes realize `NvIosSelectableTextView` instead of `NvIosLabelView`.
    if (v.kind == NodeKind::Text &&
        (v.style.user_select == NV_USER_SELECT_TEXT || v.style.user_select == NV_USER_SELECT_ALL)) {
      return nil;
    }
    auto hit = pool.acquire(to_prealloc_kind(v.kind));
    return hit ? *hit : nil;
  }

  uint32_t run_idle_slice(id<NvAppleComponentViewAdapter> _Nullable adapter, uint64_t frame_budget_ns) {
    if (adapter == nil) return 0u;
    return pool.run_idle_slice(frame_budget_ns, &nv::host::steady_now_ns, [&](nv::host::PreallocKind pk) {
      NodeView proto{};
      proto.kind = to_node_kind(pk);
      return [adapter nvCreateNativeViewForNode:proto];
    });
  }

  size_t drain(id<NvAppleComponentViewAdapter> _Nullable adapter, bool pause) {
    const BOOL notify = adapter != nil && [adapter respondsToSelector:@selector(nvWillDestroyNativeView:forNodeId:)];
    auto on_drop = [&](NvPlatformView *v) {
      if (notify && v != nil) [adapter nvWillDestroyNativeView:v forNodeId:0u];
    };
    return pause ? pool.on_memory_pressure_with(on_drop) : pool.drain_with(on_drop);
  }

  void resume() noexcept { pool.resume(); }
  [[nodiscard]] bool needs_prealloc() const noexcept { return pool.needs_prealloc(); }
  [[nodiscard]] size_t count() const noexcept { return pool.total_size(); }
};

}  // namespace nv::apple
