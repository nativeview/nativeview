#pragma once

#import <nv/apple/scene_reconciler.h>
#if TARGET_OS_OSX
#import <nv/apple/mac_label_field.h>
#endif

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/clock.hpp>
#include <nv/host/view_prealloc.hpp>

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nv::apple {

/// Thin Apple bridge over `nv::host::ViewPool<NvPlatformView *>`: preallocates pristine views
/// through `NvAppleComponentViewAdapter`, hands them out FIFO on mount, and notifies
/// `nvWillDestroyNativeView:forNodeId:` when draining so scroll observers/delegates never leak.
struct PreallocPoolHost {
  static constexpr nv::host::PreallocBudget kRecycleBudget{
      128u, 128u, 0u, NV_PREALLOC_MIN_IDLE_SLACK_NS, 0u,
  };
  nv::host::ViewPool<NvPlatformView *> pool;
  nv::host::ViewPool<NvPlatformView *> recycle_pool{kRecycleBudget};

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

  struct SliceResult {
    uint32_t allocated = 0u;
    bool factory_failed = false;
  };

  NvPlatformView * _Nullable acquire_for_node(const NodeView &v) {
    NSCAssert(NSThread.isMainThread, @"PreallocPoolHost::acquire_for_node must run on main thread");
#if !TARGET_OS_OSX
    // On iOS/tvOS, selectable text nodes realize `NvIosSelectableTextView` instead of pooled `NvIosLabelView`.
    if (v.kind == NodeKind::Text &&
        (v.style.user_select == NV_USER_SELECT_TEXT || v.style.user_select == NV_USER_SELECT_ALL)) {
      return nil;
    }
#endif
    const auto pk = to_prealloc_kind(v.kind);
    if (auto hit = recycle_pool.acquire(pk)) return *hit;
    auto hit = pool.acquire(pk);
    return hit ? *hit : nil;
  }

  bool recycle_view(NodeKind kind, NvPlatformView *_Nullable view) {
    NSCAssert(NSThread.isMainThread, @"PreallocPoolHost::recycle_view must run on main thread");
    if (view == nil || (kind != NodeKind::Container && kind != NodeKind::Text)) return false;
    return recycle_pool.recycle(to_prealloc_kind(kind), view);
  }

  SliceResult run_idle_slice(id<NvAppleComponentViewAdapter> _Nullable adapter,
                             uint64_t frame_budget_ns,
                             uint64_t last_frame_start_ns = 0u,
                             uint64_t last_frame_end_ns = 0u) {
    NSCAssert(NSThread.isMainThread, @"PreallocPoolHost::run_idle_slice must run on main thread");
    if (!NSThread.isMainThread) return {0u, false};
    if (adapter == nil) return {0u, true};
    const uint64_t now = nv::host::steady_now_ns();
    if (nv::host::IdlePreallocPlanner::is_in_overrun_cooldown(
            now, last_frame_start_ns, last_frame_end_ns, frame_budget_ns)) {
      return {0u, false};
    }
    const uint64_t origin = (last_frame_start_ns != 0u && now >= last_frame_start_ns &&
                             (now - last_frame_start_ns) < frame_budget_ns)
                                ? last_frame_start_ns
                                : now;
    bool factory_nil = false;
    const uint32_t allocated = pool.run_idle_slice(
        frame_budget_ns, &nv::host::steady_now_ns,
        [&](nv::host::PreallocKind pk) -> NvPlatformView * {
          NodeView proto{};
          proto.kind = to_node_kind(pk);
          NvPlatformView *v = [adapter nvCreateNativeViewForNode:proto];
          if (v == nil) factory_nil = true;
          return v;
        },
        origin);
    return {allocated, factory_nil};
  }

  size_t drain(id<NvAppleComponentViewAdapter> _Nullable adapter, bool pause) {
    if (pool.empty() && recycle_pool.empty()) {
      if (pause) {
        pool.on_memory_pressure();
        recycle_pool.on_memory_pressure();
      }
      return 0u;
    }
    NSCAssert(NSThread.isMainThread, @"PreallocPoolHost::drain must run on main thread");
    const BOOL notify = adapter != nil && [adapter respondsToSelector:@selector(nvWillDestroyNativeView:forNodeId:)];
    auto on_drop = [&](NvPlatformView *v) {
      if (notify && v != nil) [adapter nvWillDestroyNativeView:v forNodeId:0u];
    };
    const size_t n1 = pause ? pool.on_memory_pressure_with(on_drop) : pool.drain_with(on_drop);
    const size_t n2 = pause ? recycle_pool.on_memory_pressure_with(on_drop) : recycle_pool.drain_with(on_drop);
    return n1 + n2;
  }

  void resume() noexcept {
    pool.resume();
    recycle_pool.resume();
  }
  [[nodiscard]] bool needs_prealloc() const noexcept { return pool.needs_prealloc(); }
  [[nodiscard]] size_t count() const noexcept {
    return pool.total_size() + recycle_pool.total_size();
  }
};

}  // namespace nv::apple
