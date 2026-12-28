// Host-side CSS 2.1 Appendix E cross-parent stacking promotion & paint-order sorting for Qt Quick
// (`NvQtQuickItem`), reusing shared `nv/host/stacking.hpp`.
#include <nv/qt/quick_internal.hpp>

#include <nv/host/stacking.hpp>

#include <algorithm>
#include <span>
#include <vector>

namespace nv::qt {

namespace {

QRectF quick_relative_rect(const host::SceneReader& scene, uint32_t idx, uint32_t ref_id,
                           const QRectF& fallback) noexcept {
  const NvLayoutRect fb{static_cast<float>(fallback.x()), static_cast<float>(fallback.y()),
                        static_cast<float>(fallback.width()), static_cast<float>(fallback.height())};
  const NvLayoutRect r = host::stacking_relative_rect(scene, idx, ref_id, fb);
  return QRectF(r.x, r.y, r.width, r.height);
}

}  // namespace

void NvQtQuickItem::Impl::set_promoted_host(QuickNodeView& v, uint32_t next_host) {
  host::set_promoted_host_in(v.id, v.stacking_host_id, next_host, promoted_nodes_, promoted_by_host_);
}

void NvQtQuickItem::Impl::forget_stacking_node(uint32_t nid, QuickNodeView* v) {
  if (v != nullptr) {
    if (QuickNodeView* host_v = v->paint_host; host_v != nullptr) {
      std::erase(host_v->paint_order, v);
      schedule_paint_order(*host_v);
    }
    v->paint_host = nullptr;
    for (QuickNodeView* c : v->paint_order) {
      if (c != nullptr && c->paint_host == v) c->paint_host = nullptr;
    }
    v->paint_order.clear();
    if (const auto hit = promoted_by_host_.find(nid); hit != promoted_by_host_.end()) {
      for (const uint32_t pid : hit->second) {
        if (QuickNodeView* pv = find(pid); pv != nullptr && pv->paint_host == v) pv->paint_host = nullptr;
      }
      promoted_by_host_.erase(hit);
    }
  }
  host::forget_stacking_node_in(
      nid, v != nullptr ? &v->stacking_host_id : nullptr, promoted_nodes_, promoted_by_host_,
      stacking_candidates_, [](uint32_t) {});
  comp_anim_sc_nodes_.erase(nid);
}

void NvQtQuickItem::Impl::clear_stacking_state() {
  root_.paint_order.clear();
  root_.ordered_container = false;
  root_.ordered_container_known = false;
  sticky_index_.clear();
  promoted_nodes_.clear();
  promoted_by_host_.clear();
  stacking_candidates_.clear();
  comp_anim_sc_nodes_.clear();
  pending_paint_order_.clear();
  any_stacking_dirty_in_sync_ = false;
}

void NvQtQuickItem::Impl::begin_stacking_sync(const host::SceneReader& scene) {
  const bool has_stacking = !promoted_nodes_.empty() || !stacking_candidates_.empty();
  any_stacking_dirty_in_sync_ =
      has_stacking && (!scene.moved_indices().empty() || !scene.removed_ids().empty());
}

void NvQtQuickItem::Impl::schedule_paint_order(QuickNodeView& v) {
  pending_paint_order_.insert(&v);
}

void NvQtQuickItem::Impl::sync_stacking(QuickNodeView& v, uint32_t idx) {
  const host::SceneReader* sr = active_scene() != nullptr ? &active_scene()->reader() : nullptr;
  uint8_t extra = (v.paint.active_paint & paint_components().paint_foreground_mask()).any() ? 64u : 0u;
  if (sr != nullptr && host::is_display_none(*sr, idx)) extra |= 128u;
  if (const NvNodeRow* row = sr != nullptr ? sr->row(idx) : nullptr) {
    if (const host::RowRef vr = scene_tables().visual.at(idx, *row); vr.present()) {
      extra |= static_cast<uint8_t>((vr.bits(NV_TABLE_VISUAL_VISIBILITY) & 3u) << 4u);
    }
  }
  const bool rank_changed = host::classify_and_track_stacking(
      sr, &scene_tables(), v.id, idx, &v != &root_, extra, v.paint_rank, v.layout_order, v.stacking_barrier_bits,
      v.stacking_host_id, stacking_candidates_, promoted_nodes_, any_stacking_dirty_in_sync_);
  if (v.synced && rank_changed) {
    if (QuickNodeView* holder = v.paint_host != nullptr ? v.paint_host : v.parent) schedule_paint_order(*holder);
  }
  sync_ordered_container(v, idx);
}

void NvQtQuickItem::Impl::sync_ordered_container(QuickNodeView& v, uint32_t idx) {
  const host::RuntimeSceneGuard* guard = active_scene();
  if (guard == nullptr) return;
  const bool flipped = host::sync_ordered_container_in(
      guard->reader(), scene_tables(), idx, v.ordered_container, v.ordered_container_known,
      any_stacking_dirty_in_sync_, [&](uint32_t child_id) {
        if (QuickNodeView* cv = find(child_id); cv != nullptr && cv != &root_) {
          sync_stacking(*cv, host::node_index(child_id));
        }
      });
  if (flipped) schedule_paint_order(v);
}

void NvQtQuickItem::Impl::rebuild_paint_order(QuickNodeView& host_view, const host::SceneReader* scene) {
  host_view.paint_order.clear();
  host_view.paint_order.reserve(host_view.children.size());
  for (QuickNodeView* c : host_view.children) {
    if (c != nullptr && !c->top_layer && c->stacking_host_id == 0u) host_view.paint_order.push_back(c);
  }
  const uint32_t host_id = &host_view == &root_
      ? (scene != nullptr ? scene->node_id(host::kRootIndex) : host::kRootIndex)
      : host_view.id;
  if (const auto pit = promoted_by_host_.find(host_id); pit != promoted_by_host_.end()) {
    for (const uint32_t pid : pit->second) {
      if (QuickNodeView* pv = find(pid); pv != nullptr && !pv->top_layer && pv->stacking_host_id == host_id) {
        host_view.paint_order.push_back(pv);
      }
    }
  }
  if (host_view.paint_order.size() >= 2u) {
    bool any_promoted = false, any_ordered = false;
    for (const QuickNodeView* c : host_view.paint_order) {
      if (c->stacking_host_id != 0u) any_promoted = true;
      if (c->layout_order != 0) any_ordered = true;
    }
    const bool use_tree_order = (any_promoted || any_ordered) && scene != nullptr;
    const host::SceneTables& tables = scene_tables();
    std::stable_sort(host_view.paint_order.begin(), host_view.paint_order.end(),
                     [&](const QuickNodeView* a, const QuickNodeView* b) {
                       if (a->paint_rank != b->paint_rank) return a->paint_rank < b->paint_rank;
                       if (use_tree_order) return host::compare_scene_tree_order(*scene, tables, a->id, b->id) < 0;
                       return a->order < b->order;
                     });
  }
  mark_children_dirty(host_view);
  if (host_view.raster.captures_subtree || quick_captures_subtree(host_view)) bump_paint(host_view);
  else mark_dirty(host_view);
}

void NvQtQuickItem::Impl::reconcile_stacking_promotions(const host::SceneReader& scene) {
  if (host::sync_compositor_anim_sc_nodes(scene, comp_anim_sc_nodes_, [&](uint32_t nid, uint32_t idx) {
        if (QuickNodeView* v = find(nid); v != nullptr && v != &root_) sync_stacking(*v, idx);
      })) {
    any_stacking_dirty_in_sync_ = true;
  }
  const host::SceneTables& tables = scene_tables();
  if (any_stacking_dirty_in_sync_ && (!promoted_nodes_.empty() || !stacking_candidates_.empty())) {
    host::collect_stacking_candidates(stacking_candidates_, promoted_nodes_, stacking_candidates_scratch_);

    for (const uint32_t nid : stacking_candidates_scratch_) {
      QuickNodeView* v = find(nid);
      const uint32_t idx = host::node_index(nid);
      const bool valid = v != nullptr && v != &root_ && !v->top_layer &&
                         scene.is_live(idx) && scene.node_id(idx) == nid &&
                         scene.top_layer_state(nid) != NV_TOP_LAYER_STATE_HOISTED;
      if (!valid) {
        forget_stacking_node(nid, v);
        continue;
      }

      const int64_t fresh_rank = host::classify_stacking_node(scene, tables, idx).paint_rank();
      const int32_t fresh_order = host::node_layout_order(scene, tables, idx);
      if (v->paint_rank != fresh_rank || v->layout_order != fresh_order) {
        v->paint_rank = fresh_rank;
        v->layout_order = fresh_order;
        if (QuickNodeView* holder = v->paint_host != nullptr ? v->paint_host : v->parent) schedule_paint_order(*holder);
      }
      if (fresh_rank == 0) stacking_candidates_.erase(nid);

      const uint32_t target_host = host::resolve_stacking_host_parent_if(
          scene, tables, idx, [&](uint32_t anc_idx) noexcept {
            const QuickNodeView* av = find(scene.node_id(anc_idx));
            if (av == nullptr || host::is_display_none(scene, anc_idx)) {
              return host::StackingAncestorPolicy::Abort;
            }
            if (av->scrollable || av->clips || av->raster.captures_subtree || quick_captures_subtree(*av) ||
                (av->paint.active_paint & paint_components().paint_foreground_mask()).any()) {
              return host::StackingAncestorPolicy::StopAtHost;
            }
            return host::StackingAncestorPolicy::PassThrough;
          });

      const uint32_t prev_host = v->stacking_host_id;
      const uint32_t parent_idx = host::stacking_box_parent_index(scene, idx);
      const uint32_t parent_id = parent_idx != 0u ? scene.node_id(parent_idx) : 0u;
      const bool next_dn = host::is_display_none(scene, idx);
      const bool next_vis = !next_dn && !host::effective_visibility_hidden(scene, tables.visual, idx);
      bool vis_changed = false;
      if (v->display_none != next_dn || v->visible != next_vis) {
        v->display_none = next_dn;
        v->visible = next_vis;
        v->focusable = v->visible && !v->disabled &&
                       (v->sem.focusable || v->wants_press || (v->tab_index.has_value() && *v->tab_index >= 0) ||
                        (idx < focusable_facts_.size() && focusable_facts_[idx] != 0u));
        if (!v->visible && focused_ == v->id) focused_ = 0u;
        vis_changed = true;
      }
      if (target_host != prev_host) {
        if (QuickNodeView* old_holder = v->paint_host != nullptr ? v->paint_host : v->parent) {
          schedule_paint_order(*old_holder);
        }
        set_promoted_host(*v, target_host);
        if (target_host != 0u) {
          v->paint_host = find(target_host);
          v->promoted_base_local = quick_relative_rect(scene, idx, target_host, v->base_local);
          v->promoted_local = v->sticky.active() ? v->promoted_base_local.translated(v->sticky_offset) : v->promoted_base_local;
          if (v->paint_host != nullptr) schedule_paint_order(*v->paint_host);
        } else {
          v->paint_host = nullptr;
          v->promoted_base_local = QRectF();
          v->promoted_local = QRectF();
          v->base_local = quick_relative_rect(scene, idx, parent_id, v->base_local);
          v->local = v->sticky.active() ? v->base_local.translated(v->sticky_offset) : v->base_local;
          if (v->parent != nullptr) schedule_paint_order(*v->parent);
        }
        sync_subtree_native_items(*v);
        bump_paint(*v);
      } else if (target_host != 0u) {
        QuickNodeView* dst = find(target_host);
        if (v->paint_host != dst) {
          if (v->paint_host != nullptr) schedule_paint_order(*v->paint_host);
          v->paint_host = dst;
          if (dst != nullptr) schedule_paint_order(*dst);
        }
        const QRectF next_base = quick_relative_rect(scene, idx, target_host, v->base_local);
        const QRectF next_loc = v->sticky.active() ? next_base.translated(v->sticky_offset) : next_base;
        if (vis_changed || next_base != v->promoted_base_local || next_loc != v->promoted_local) {
          v->promoted_base_local = next_base;
          v->promoted_local = next_loc;
          sync_subtree_native_items(*v);
          bump_paint(*v);
        }
      } else if (vis_changed) {
        sync_subtree_native_items(*v);
        bump_paint(*v);
      }
    }
  }

  for (QuickNodeView* c : pending_paint_order_) {
    if (c != nullptr) rebuild_paint_order(*c, &scene);
  }
  pending_paint_order_.clear();
}

void NvQtQuickItem::Impl::refresh_sticky(QuickNodeView& v, uint32_t index) {
  float dx = static_cast<float>(v.sticky_offset.x()), dy = static_cast<float>(v.sticky_offset.y());
  bool toggled = false;
  const host::SceneReader* sr = active_scene() != nullptr ? &active_scene()->reader() : nullptr;
  (void)host::refresh_node_sticky(sr, sticky_index_, v.id, index, v.sticky, dx, dy, toggled, [&](uint32_t sc_id) {
    if (const QuickNodeView* sc = find(sc_id)) {
      return std::pair<float, float>{static_cast<float>(sc->scroll.x()), static_cast<float>(sc->scroll.y())};
    }
    const NvScrollOffset off = sr != nullptr ? sr->scroll_offset(sc_id) : NvScrollOffset{};
    return std::pair<float, float>{off.x, off.y};
  });
  v.sticky_offset = QPointF(dx, dy);
  v.local = v.sticky.active() ? v.base_local.translated(v.sticky_offset) : v.base_local;
  if (v.stacking_host_id != 0u) {
    v.promoted_local = v.sticky.active() ? v.promoted_base_local.translated(v.sticky_offset) : v.promoted_base_local;
  }
  if (toggled) {
    if (QuickNodeView* holder = v.paint_host != nullptr ? v.paint_host : v.parent) schedule_paint_order(*holder);
  }
}

void NvQtQuickItem::Impl::refresh_all_sticky(const host::SceneReader& scene) {
  if (sticky_index_.empty()) return;
  sticky_index_.refresh_all(
      scene,
      [&](uint32_t sc_id) -> std::pair<float, float> {
        if (const QuickNodeView* sc = find(sc_id)) {
          return {static_cast<float>(sc->scroll.x()), static_cast<float>(sc->scroll.y())};
        }
        const NvScrollOffset off = scene.scroll_offset(sc_id);
        return {off.x, off.y};
      },
      [&](uint32_t nid, const host::StickyConstraint& c, float dx, float dy) {
        if (QuickNodeView* n = find(nid)) {
          n->sticky = c;
          n->sticky_offset = QPointF(dx, dy);
          n->local = n->base_local.translated(n->sticky_offset);
          if (n->stacking_host_id != 0u) n->promoted_local = n->promoted_base_local.translated(n->sticky_offset);
          sync_subtree_native_items(*n);
          bump_paint(*n);
        }
      });
}

void NvQtQuickItem::Impl::update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy) {
  if (sticky_index_.empty()) return;
  sticky_index_.update_scroller(scroller_id, sx, sy, [&](uint32_t nid, float dx, float dy) {
    if (QuickNodeView* n = find(nid)) {
      n->sticky_offset = QPointF(dx, dy);
      n->local = n->base_local.translated(n->sticky_offset);
      if (n->stacking_host_id != 0u) n->promoted_local = n->promoted_base_local.translated(n->sticky_offset);
      sync_subtree_native_items(*n);
      bump_paint(*n);
    }
  });
}

}  // namespace nv::qt
