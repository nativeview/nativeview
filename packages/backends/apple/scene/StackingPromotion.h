#pragma once

// Host-side CSS 2.1 Appendix E stacking promotion & ordering for Apple (`UIKit` / `AppKit`).
//
// Managed node views stay at `CALayer.zPosition == 0.0` and paint/hit-test strictly in `subviews`
// order. When a descendant has non-zero CSS `paint_rank()` (explicit `effective_z != 0` or Step 8
// positioned/stacking-context box) inside non-barrier ancestors, promoting its view directly into
// its resolved `nv::host::resolve_stacking_host_parent_if` container restores exact CSS 2.1
// Appendix E painting and hit-test order with zero overhead when no promoted nodes exist.

#import <nv/apple/paint_host_view.h>
#import <nv/apple/top_layer.h>

#include <nv/host/retained_tree.hpp>
#include <nv/host/stacking.hpp>
#include <nv/host/sticky.hpp>

#include <algorithm>
#include <cstdint>
#include <span>
#include <unordered_set>
#include <vector>

namespace nv::apple::detail {

template <class Adapter>
[[nodiscard]] NvPlatformView *stacking_container_for_host_id(Adapter &a, uint32_t host_id) {
  if (host_id == 0u || nv::host::node_index(host_id) == nv::host::kRootIndex) {
    return a.top_layer.content ?: [a.views nvHostRootView];
  }
  if (auto *hp = a.tree->find(host_id); hp != nullptr && !hp->culled && hp->view != nil) {
    return a.container_of(*hp);
  }
  return a.top_layer.content ?: [a.views nvHostRootView];
}

template <class Adapter>
void attach_subview_for_stacking(Adapter &a, NvPlatformView *dst, NvPlatformView *view) {
  if (dst == nil || view == nil || view.superview == dst) return;
#if !TARGET_OS_OSX
  if ([dst isKindOfClass:[UIScrollView class]]) {
    for (NvPlatformView *sv in dst.subviews) {
      if (a.ids.count((__bridge const void *)sv) == 0u) {
        [dst insertSubview:view belowSubview:sv];
        return;
      }
    }
  }
#else
  (void)a;
#endif
  [dst addSubview:view];
}

template <class Adapter>
void set_promoted_host(Adapter &a, typename Adapter::Handle &h, uint32_t next_host) {
  nv::host::set_promoted_host_in(h.node_id, h.stacking_host_id, next_host, a.promoted_nodes, a.promoted_by_host);
}

template <class Adapter>
void forget_stacking_node(Adapter &a, uint32_t nid, typename Adapter::Handle *h) {
  if (h != nullptr && h->view != nil) nv::apple::set_logical_parent_view(h->view, nil);
  nv::host::forget_stacking_node_in(
      nid, h != nullptr ? &h->stacking_host_id : nullptr, a.promoted_nodes, a.promoted_by_host,
      a.stacking_candidates, [](uint32_t) {});
  a.prev_anim_sc_nodes.erase(nid);
}

template <class Adapter>
[[nodiscard]] CGRect compute_relative_base_frame(const Adapter &a, uint32_t idx, uint32_t ref_id,
                                                 CGRect fallback) noexcept {
  if (a.scene == nullptr) return fallback;
  const NvLayoutRect fb{static_cast<float>(fallback.origin.x), static_cast<float>(fallback.origin.y),
                        static_cast<float>(fallback.size.width), static_cast<float>(fallback.size.height)};
  const NvLayoutRect rel = nv::host::stacking_relative_rect(*a.scene, idx, ref_id, fb);
  float rtl_shift = 0.0f;
  if (ref_id != 0u && nv::host::node_index(ref_id) != nv::host::kRootIndex) {
    if (const auto *hp = a.tree->find(ref_id); hp != nullptr && hp->kind == nv::apple::NodeKind::Scroll) {
      rtl_shift = hp->rtl_origin_shift;
    }
  }
  return CGRectMake(static_cast<CGFloat>(rel.x + rtl_shift), static_cast<CGFloat>(rel.y),
                    static_cast<CGFloat>(rel.width), static_cast<CGFloat>(rel.height));
}

template <class Adapter>
void apply_promoted_frame(Adapter &a, typename Adapter::Handle &h, uint32_t idx, uint32_t host_id) {
  if (a.scene == nullptr || h.view == nil || a.is_externally_hosted(h.node_id)) return;
  h.promoted_base_frame = compute_relative_base_frame(a, idx, host_id, h.base_frame);
  const CGRect next = h.sticky.active()
                          ? CGRectOffset(h.promoted_base_frame, h.sticky_dx, h.sticky_dy)
                          : h.promoted_base_frame;
  const bool moved = nv::apple::set_view_frame(h.view, next);
  if (moved) {
    nv::apple::apply_corner_radius(h.view.layer, h.border_radius, next.size);
    nv::apple::sync_clip_path_mask(h.view.layer, next.size);
    nv::apple::sync_box_paint(h.view.layer, next.size);
  }
  nv::apple::sync_outline_layer_host(h.view.layer);
}

template <class Adapter>
void sync_node_stacking_rank(Adapter &a, typename Adapter::Handle &h, uint32_t idx) {
  const bool rank_changed = nv::host::classify_and_track_stacking(
      a.scene, a.tables, h.node_id, idx, true, 0u, h.paint_rank, h.layout_order, h.stacking_barrier_bits,
      h.stacking_host_id, a.stacking_candidates, a.promoted_nodes, a.any_stacking_dirty_in_sync);
  if (rank_changed && h.view != nil && h.view.superview != nil) [a.restack addObject:h.view.superview];
}

template <class Adapter>
void sync_ordered_container(Adapter &a, uint32_t idx, bool &ordered_flag, bool &ordered_known) {
  if (a.scene == nullptr || a.tables == nullptr || a.tree == nullptr) return;
  const bool flipped = nv::host::sync_ordered_container_in(
      *a.scene, *a.tables, idx, ordered_flag, ordered_known, a.any_stacking_dirty_in_sync, [&](uint32_t child_id) {
        if (auto *ch = a.tree->find(child_id); ch != nullptr && !ch->culled && ch->view != nil) {
          sync_node_stacking_rank(a, *ch, nv::host::node_index(child_id));
        }
      });
  if (!flipped) return;
  const uint32_t host_id = idx == nv::host::kRootIndex ? 0u : a.scene->node_id(idx);
  if (NvPlatformView *dst = stacking_container_for_host_id(a, host_id); dst != nil) [a.restack addObject:dst];
}

template <class Adapter>
void sync_compositor_anim_sc_nodes(Adapter &a) {
  if (a.scene == nullptr || a.tables == nullptr || a.tree == nullptr) return;
  if (nv::host::sync_compositor_anim_sc_nodes(*a.scene, a.prev_anim_sc_nodes, [&](uint32_t nid, uint32_t idx) {
        if (auto *h = a.tree->find(nid); h != nullptr && !h->culled && h->view != nil) {
          sync_node_stacking_rank(a, *h, idx);
        }
      })) {
    a.any_stacking_dirty_in_sync = true;
  }
}

template <class Adapter>
void reconcile_stacking_promotions(Adapter &a) {
  if (a.scene == nullptr || a.tables == nullptr || a.tree == nullptr) return;
  sync_compositor_anim_sc_nodes(a);
  if (!a.any_stacking_dirty_in_sync) return;
  if (a.promoted_nodes.empty() && a.stacking_candidates.empty()) return;

  auto &candidates = a.stacking_candidates_scratch;
  nv::host::collect_stacking_candidates(a.stacking_candidates, a.promoted_nodes, candidates);

  for (const uint32_t nid : candidates) {
    auto *h = a.tree->find(nid);
    const uint32_t idx = nv::host::node_index(nid);
    const bool valid = h != nullptr && !h->culled && h->view != nil &&
                       !a.is_externally_hosted(nid) && a.scene->is_live(idx) &&
                       a.scene->node_id(idx) == nid &&
                       a.scene->top_layer_state(nid) != NV_TOP_LAYER_STATE_HOISTED;
    if (!valid) {
      forget_stacking_node(a, nid, h);
      continue;
    }

    const int64_t fresh_rank = nv::host::classify_stacking_node(*a.scene, *a.tables, idx).paint_rank();
    const int32_t fresh_order = nv::host::node_layout_order(*a.scene, *a.tables, idx);
    if (h->paint_rank != fresh_rank || h->layout_order != fresh_order) {
      h->paint_rank = fresh_rank;
      h->layout_order = fresh_order;
      if (h->view.superview != nil) [a.restack addObject:h->view.superview];
    }
    if (fresh_rank == 0) a.stacking_candidates.erase(nid);

    const uint32_t target_host = nv::host::resolve_stacking_host_parent_if(
        *a.scene, *a.tables, idx, [&](uint32_t anc_idx) noexcept {
          const uint32_t anc_id = a.scene->node_id(anc_idx);
          const auto *ah = a.tree->find(anc_id);
          if (ah == nullptr || ah->culled || ah->view == nil || a.is_externally_hosted(anc_id) ||
              nv::host::is_display_none(*a.scene, anc_idx)) {
            return nv::host::StackingAncestorPolicy::Abort;
          }
          if (ah->native_plugin != nullptr) {
            return ah->native_plugin->child_container(ah->view) != nil
                       ? nv::host::StackingAncestorPolicy::StopAtHost
                       : nv::host::StackingAncestorPolicy::Abort;
          }
          if (ah->paint_plugin != nullptr) {
            return ah->paint_plugin->phase() == nv::apple::PaintPhase::Foreground
                       ? nv::host::StackingAncestorPolicy::StopAtHost
                       : nv::host::StackingAncestorPolicy::PassThrough;
          }
          return ah->kind == nv::apple::NodeKind::Scroll ? nv::host::StackingAncestorPolicy::StopAtHost
                                                         : nv::host::StackingAncestorPolicy::PassThrough;
        });

    const uint32_t prev_host = h->stacking_host_id;
    const uint32_t parent_idx = nv::host::stacking_box_parent_index(*a.scene, idx);
    const uint32_t parent_id = parent_idx != 0u ? a.scene->node_id(parent_idx) : 0u;
    h->scene_parent_id = parent_id;
    if (target_host != prev_host) {
      if (h->view.superview != nil) [a.restack addObject:h->view.superview];
      set_promoted_host(a, *h, target_host);
      if (target_host != 0u) {
        NvPlatformView *dst = stacking_container_for_host_id(a, target_host);
        if (h->view.superview != dst) {
          attach_subview_for_stacking(a, dst, h->view);
          nv::apple::sync_sublayer_transform_on_attach(h->view);
          nv::apple::sync_outline_layer_host(h->view.layer);
        }
        [a.restack addObject:dst];
      } else {
        h->promoted_base_frame = CGRectZero;
        nv::apple::set_logical_parent_view(h->view, nil);
        NvPlatformView *dst = stacking_container_for_host_id(a, parent_id);
        if (h->view.superview != dst) {
          attach_subview_for_stacking(a, dst, h->view);
          nv::apple::sync_sublayer_transform_on_attach(h->view);
          nv::apple::sync_outline_layer_host(h->view.layer);
        }
        h->base_frame = compute_relative_base_frame(a, idx, parent_id, h->base_frame);
        const CGRect restored = h->sticky.active() ? CGRectOffset(h->base_frame, h->sticky_dx, h->sticky_dy) : h->base_frame;
        if (nv::apple::set_view_frame(h->view, restored)) {
          nv::apple::apply_corner_radius(h->view.layer, h->border_radius, restored.size);
          nv::apple::sync_clip_path_mask(h->view.layer, restored.size);
          nv::apple::sync_box_paint(h->view.layer, restored.size);
        }
        nv::apple::sync_outline_layer_host(h->view.layer);
        [a.restack addObject:dst];
      }
    }

    if (h->stacking_host_id != 0u) {
      NvPlatformView *logical_parent = stacking_container_for_host_id(a, parent_id);
      nv::apple::set_logical_parent_view(h->view, logical_parent);
      NvPlatformView *dst = stacking_container_for_host_id(a, h->stacking_host_id);
      if (h->view.superview != dst) {
        attach_subview_for_stacking(a, dst, h->view);
        nv::apple::sync_sublayer_transform_on_attach(h->view);
        [a.restack addObject:dst];
      }
      apply_promoted_frame(a, *h, idx, h->stacking_host_id);
    }
  }
}

template <class AppleView>
void sort_stacked_views(std::vector<const AppleView *> &sorted, const nv::host::SceneReader *scene,
                        const nv::host::SceneTables *tables) {
  if (sorted.size() < 2u) return;
  bool any_promoted = false, any_ordered = false;
  for (const AppleView *v : sorted) {
    if (v->stacking_host_id != 0u) any_promoted = true;
    if (v->layout_order != 0) any_ordered = true;
  }
  const bool use_tree_order = (any_promoted || any_ordered) && scene != nullptr && tables != nullptr;
  std::stable_sort(sorted.begin(), sorted.end(), [&](const AppleView *a, const AppleView *b) {
    if (a->paint_rank != b->paint_rank) return a->paint_rank < b->paint_rank;
    if (use_tree_order) {
      return nv::host::compare_scene_tree_order(*scene, *tables, a->node_id, b->node_id) < 0;
    }
    return a->sibling_order < b->sibling_order;
  });
}

template <class Adapter, class AppleView>
void order_stacked_views(Adapter &a, NvPlatformView *container, const std::vector<const AppleView *> &sorted) {
  a.stack.clear();
  for (const AppleView *h : sorted) a.stack.push_back(h->view);
  nv::apple::stack_views(container, a.stack, [&a](NvPlatformView *v) {
    return a.ids.count((__bridge const void *)v) != 0u;
  });
  if ([container isKindOfClass:[NvApplePaintHostView class]]) {
    [(NvApplePaintHostView *)container nvPromoteForegroundOverlay];
  }
}

template <class Adapter>
void restack_managed_container(Adapter &a, NvPlatformView *container) {
  std::vector<const typename Adapter::Handle *> sorted;
  for (NvPlatformView *kv in container.subviews) {
    const auto it = a.ids.find((__bridge const void *)kv);
    if (it == a.ids.end()) continue;
    if (const auto *h = a.tree->find(it->second)) sorted.push_back(h);
  }
  sort_stacked_views(sorted, a.scene, a.tables);
  order_stacked_views(a, container, sorted);
}

template <class Adapter>
void relink_box_parent_views(Adapter &a, const nv::host::SceneReader &s, const nv::host::SceneTables &t,
                             uint32_t p_idx) {
  if (a.tree == nullptr || !s.is_live(p_idx) || s.is_inline(p_idx)) return;
  const auto g = nv::host::read_geometry(s, t, p_idx);
  if (!g) return;
  auto *parent = (p_idx == nv::host::kRootIndex) ? nullptr : a.tree->find(g->id);
  if (p_idx != nv::host::kRootIndex && (parent == nullptr || parent->culled || parent->view == nil)) return;
  std::vector<std::span<const uint32_t>> flat;
  std::vector<typename Adapter::Handle *> kids;
  nv::host::detail::for_each_box_child(s, p_idx, s.node_capacity(), flat, [&](uint32_t child) {
    if (s.top_layer_state(child) == NV_TOP_LAYER_STATE_HOISTED) return;
    if (auto *kh = a.tree->find(child); kh != nullptr && !kh->culled && kh->view != nil) kids.push_back(kh);
  });
  a.set_children(*g, parent, std::span<typename Adapter::Handle *const>(kids));
}

}  // namespace nv::apple::detail
