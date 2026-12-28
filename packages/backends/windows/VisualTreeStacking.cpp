// Host-side CSS 2.1 Appendix E cross-parent stacking promotion & paint-order sorting for Windows
// (`NvWinVisualTree`), reusing shared `nv/host/stacking.hpp`. Portable (built on every OS).
#include <nv/windows/visual_tree.hpp>

#include <algorithm>
#include <span>
#include <vector>

namespace nv::win {

void NvWinVisualTree::clear_stacking_state() {
  root_paint_order_.clear();
  root_ordered_ = false;
  root_ordered_known_ = false;
  pending_resort_.clear();
  promoted_nodes_.clear();
  promoted_by_host_.clear();
  stacking_candidates_.clear();
  stacking_candidates_scratch_.clear();
  comp_anim_sc_nodes_.clear();
  any_stacking_dirty_in_sync_ = false;
}

void NvWinVisualTree::begin_stacking_sync(const host::SceneReader& scene) {
  const bool has_stacking = !promoted_nodes_.empty() || !stacking_candidates_.empty();
  any_stacking_dirty_in_sync_ = has_stacking && (!scene.moved_indices().empty() || !scene.removed_ids().empty());
}

void NvWinVisualTree::set_promoted_host(WinNodeVisual& v, uint32_t next_host) {
  host::set_promoted_host_in(v.id, v.stacking_host_id, next_host, promoted_nodes_, promoted_by_host_);
}

void NvWinVisualTree::forget_stacking_node(uint32_t nid, WinNodeVisual* v) {
  host::forget_stacking_node_in(
      nid, v != nullptr ? &v->stacking_host_id : nullptr, promoted_nodes_, promoted_by_host_,
      stacking_candidates_, [&](uint32_t hid) { schedule_resort(hid); });
  comp_anim_sc_nodes_.erase(nid);
}

void NvWinVisualTree::schedule_resort(uint32_t host_id) {
  pending_resort_.insert(host_id == 0u ? root_id_ : host_id);
}

void NvWinVisualTree::sync_container_ordered(uint32_t node_id, uint32_t index, bool& known, bool& ordered) {
  if (scene_ == nullptr) return;
  const bool flipped = host::sync_ordered_container_in(
      scene_->reader(), tables_, index, ordered, known, any_stacking_dirty_in_sync_, [&](uint32_t child_id) {
        if (WinNodeVisual* cv = find_mut(child_id)) {
          sync_node_stacking(*cv, host::node_index(child_id), cv->parent);
        }
      });
  if (flipped) schedule_resort(node_id);
}

void NvWinVisualTree::sync_node_stacking(WinNodeVisual& v, uint32_t index, uint32_t parent_id) {
  if (scene_ == nullptr) return;
  const uint8_t extra = static_cast<uint8_t>(((v.visual.visibility & 3u) << 4u) |
                                             ((v.active_paint & components_.paint_foreground_mask()).any() ? 64u : 0u));
  const bool rank_changed = host::classify_and_track_stacking(
      &scene_->reader(), &tables_, v.id, index, true, extra, v.paint_rank, v.layout_order,
      v.stacking_barrier_bits, v.stacking_host_id, stacking_candidates_, promoted_nodes_,
      any_stacking_dirty_in_sync_);
  if (v.synced && rank_changed) schedule_resort(v.stacking_host_id != 0u ? v.stacking_host_id : parent_id);
  sync_container_ordered(v.id, index, v.ordered_container_known, v.ordered_container);
}

void NvWinVisualTree::rebuild_paint_order(uint32_t host_id, const host::SceneReader* scene) {
  const bool is_root = host_id == 0u || host_id == root_id_;
  WinNodeVisual* host_node = is_root ? nullptr : find_mut(host_id);
  if (!is_root && host_node == nullptr) return;
  const uint32_t canonical_host = is_root ? root_id_ : host_id;
  const std::vector<uint32_t>& logical = is_root ? root_children_ : host_node->children;
  std::vector<uint32_t>& out = is_root ? root_paint_order_ : host_node->paint_order;

  out.clear();
  out.reserve(logical.size());
  for (const uint32_t cid : logical) {
    const WinNodeVisual* cv = find(cid);
    if (cv != nullptr && !cv->is_top_layer && cv->stacking_host_id == 0u) out.push_back(cid);
  }
  if (const auto pit = promoted_by_host_.find(canonical_host); pit != promoted_by_host_.end()) {
    for (const uint32_t pid : pit->second) {
      const WinNodeVisual* pv = find(pid);
      if (pv != nullptr && !pv->is_top_layer && pv->stacking_host_id == canonical_host) out.push_back(pid);
    }
  }
  if (out.size() >= 2u) {
    bool any_promoted = false;
    bool any_ordered = false;
    for (const uint32_t id : out) {
      if (const WinNodeVisual* c = find(id)) {
        if (c->stacking_host_id != 0u) any_promoted = true;
        if (c->layout_order != 0) any_ordered = true;
      }
    }
    const bool use_tree_order = (any_promoted || any_ordered) && scene != nullptr;
    const auto by_z = [this, scene, use_tree_order](uint32_t a, uint32_t b) {
      const WinNodeVisual *va = find(a), *vb = find(b);
      const int64_t ra = va != nullptr ? va->paint_rank : 0;
      const int64_t rb = vb != nullptr ? vb->paint_rank : 0;
      if (ra != rb) return ra < rb;
      if (use_tree_order) return host::compare_scene_tree_order(*scene, tables_, a, b) < 0;
      return (va != nullptr ? va->scene_order : 0u) < (vb != nullptr ? vb->scene_order : 0u);
    };
    if (!std::is_sorted(out.begin(), out.end(), by_z)) std::stable_sort(out.begin(), out.end(), by_z);
  }
  if (is_root) full_damage_ = true;
  else touch(*host_node);
}

void NvWinVisualTree::reconcile_stacking_promotions(const host::SceneReader& scene) {
  if (host::sync_compositor_anim_sc_nodes(scene, comp_anim_sc_nodes_, [&](uint32_t nid, uint32_t idx) {
        if (WinNodeVisual* v = find_mut(nid)) sync_node_stacking(*v, idx, v->parent);
      })) {
    any_stacking_dirty_in_sync_ = true;
  }
  if (any_stacking_dirty_in_sync_ && (!promoted_nodes_.empty() || !stacking_candidates_.empty())) {
    host::collect_stacking_candidates(stacking_candidates_, promoted_nodes_, stacking_candidates_scratch_);

    for (const uint32_t nid : stacking_candidates_scratch_) {
      WinNodeVisual* v = find_mut(nid);
      const uint32_t idx = host::node_index(nid);
      const bool valid = v != nullptr && !v->is_top_layer && scene.is_live(idx) && scene.node_id(idx) == nid &&
                         scene.top_layer_state(nid) != NV_TOP_LAYER_STATE_HOISTED;
      if (!valid) {
        forget_stacking_node(nid, v);
        continue;
      }

      const int64_t fresh_rank = host::classify_stacking_node(scene, tables_, idx).paint_rank();
      const int32_t fresh_order = host::node_layout_order(scene, tables_, idx);
      if (v->paint_rank != fresh_rank || v->layout_order != fresh_order) {
        v->paint_rank = fresh_rank;
        v->layout_order = fresh_order;
        schedule_resort(v->stacking_host_id != 0u ? v->stacking_host_id : v->parent);
      }
      if (fresh_rank == 0) stacking_candidates_.erase(nid);

      const uint32_t target_host = host::resolve_stacking_host_parent_if(
          scene, tables_, idx, [&](uint32_t anc_idx) noexcept {
            if (anc_idx == host::kRootIndex) return host::StackingAncestorPolicy::StopAtHost;
            const WinNodeVisual* av = find(scene.node_id(anc_idx));
            if (av == nullptr || av->display_none) return host::StackingAncestorPolicy::Abort;
            if (av->scrollable() || av->clips() || (av->active_paint & components_.paint_foreground_mask()).any()) {
              return host::StackingAncestorPolicy::StopAtHost;
            }
            return host::StackingAncestorPolicy::PassThrough;
          });

      const uint32_t prev_host = v->stacking_host_id;
      const uint32_t parent_idx = host::stacking_box_parent_index(scene, idx);
      const uint32_t parent_id = parent_idx != 0u ? scene.node_id(parent_idx) : root_id_;
      if (target_host != prev_host) {
        schedule_resort(prev_host != 0u ? prev_host : v->parent);
        set_promoted_host(*v, target_host);
        if (target_host != 0u) {
          v->promoted_local = Rect::of(host::stacking_relative_rect(scene, idx, target_host, v->local.layout(), root_id_));
          schedule_resort(target_host);
        } else {
          v->promoted_local = Rect{};
          v->promoted_parent_visibility = NV_VISIBILITY_INHERIT;
          v->local = Rect::of(host::stacking_relative_rect(scene, idx, parent_id, v->local.layout(), root_id_));
          schedule_resort(v->parent);
        }
        touch(*v);
        touch_descendants(*v);
        ++revision_;
      } else if (target_host != 0u) {
        const Rect next_local = Rect::of(host::stacking_relative_rect(scene, idx, target_host, v->local.layout(), root_id_));
        if (!(next_local == v->promoted_local)) {
          v->promoted_local = next_local;
          touch(*v);
          touch_descendants(*v);
          ++revision_;
        }
      }

      if (v->stacking_host_id != 0u) {
        uint8_t anc_vis = NV_VISIBILITY_INHERIT;
        for (const WinNodeVisual* a = find(v->parent); a != nullptr && a->id != v->stacking_host_id;
             a = parent_in_layer(a)) {
          if (a->visual.visibility == NV_VISIBILITY_HIDDEN || a->visual.visibility == NV_VISIBILITY_VISIBLE) {
            anc_vis = a->visual.visibility;
            break;
          }
        }
        if (v->promoted_parent_visibility != anc_vis) {
          v->promoted_parent_visibility = anc_vis;
          touch(*v);
          touch_descendants(*v);
          ++revision_;
        }
      }
    }
  }

  for (const uint32_t host_id : pending_resort_) rebuild_paint_order(host_id, &scene);
  pending_resort_.clear();
}

}  // namespace nv::win
