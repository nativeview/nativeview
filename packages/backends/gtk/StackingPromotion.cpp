// Host-side CSS `z-index` promotion across non-stacking-context parents for GTK4 (`NvGtkHost`),
// reusing shared `nv/host/stacking.hpp` classification and DFS tree ordering.
#include <nv/gtk/internal.hpp>

#include <nv/host/stacking.hpp>

#include <algorithm>
#include <span>
#include <unordered_set>
#include <vector>

namespace nv::gtk {

namespace {

void place_or_alloc_child(GtkWidget* p, GtkNodeView& n) {
  const NvLayoutRect& loc = n.effective_local();
  if (GTK_IS_FIXED(p)) place_in_fixed(p, n, loc.x + n.sticky_dx, loc.y + n.sticky_dy);
  else gtk_widget_queue_allocate(p);
}

GtkWidget* container_for_host_id(host::RetainedTree<NvGtkHost::Adapter>& tree,
                                 GtkWidget* root_widget, uint32_t host_id) noexcept {
  if (host_id == 0u || host::node_index(host_id) == host::kRootIndex) return root_widget;
  if (auto* hp = tree.find(host_id); hp != nullptr && *hp != nullptr && (*hp)->content != nullptr) {
    return (*hp)->content;
  }
  return root_widget;
}

}  // namespace

const GtkNodeView* NvGtkHost::logical_parent_of(const GtkNodeView* v) const noexcept {
  if (v == nullptr || v->scene_parent_id == 0u || host::node_index(v->scene_parent_id) == host::kRootIndex) {
    return nullptr;
  }
  auto& tree = const_cast<host::RetainedTree<Adapter>&>(tree_);
  if (GtkNodeView* const* found = tree.find(v->scene_parent_id); found != nullptr && *found != nullptr) {
    return *found;
  }
  return nullptr;
}

void NvGtkHost::set_promoted_host(GtkNodeView& v, uint32_t next_host) {
  host::set_promoted_host_in(v.id, v.stacking_host_id, next_host, promoted_nodes_, promoted_by_host_);
}

void NvGtkHost::forget_stacking_node(uint32_t nid, GtkNodeView* v) {
  host::forget_stacking_node_in(
      nid, v != nullptr ? &v->stacking_host_id : nullptr, promoted_nodes_, promoted_by_host_,
      stacking_candidates_, [](uint32_t) {});
  comp_anim_sc_nodes_.erase(nid);
}

void NvGtkHost::schedule_restack(GtkWidget* p) {
  if (p != nullptr) pending_restack_.insert(p);
}

void NvGtkHost::sync_stacking_rank(GtkNodeView& v, uint32_t index) {
  const host::SceneReader* sr = scene_ != nullptr ? &scene_->reader() : nullptr;
  const uint8_t extra = (v.active_paint & components_.paint_foreground_mask()).any() ? 64u : 0u;
  const bool rank_changed = host::classify_and_track_stacking(
      sr, &tables_, v.id, index, true, extra, v.paint_rank, v.layout_order, v.stacking_barrier_bits,
      v.stacking_host_id, stacking_candidates_, promoted_nodes_, any_stacking_dirty_in_sync_);
  if (v.synced && rank_changed && v.widget != nullptr) schedule_restack(gtk_widget_get_parent(v.widget));
}

void NvGtkHost::sync_ordered_container(uint32_t idx, bool& flag, bool& known) {
  if (scene_ == nullptr) return;
  const host::SceneReader& sr = scene_->reader();
  const bool flipped = host::sync_ordered_container_in(
      sr, tables_, idx, flag, known, any_stacking_dirty_in_sync_, [&](uint32_t child_id) {
        if (auto* cf = tree_.find(child_id); cf != nullptr && *cf != nullptr) {
          sync_stacking_rank(**cf, host::node_index(child_id));
        }
      });
  if (!flipped) return;
  const uint32_t host_id = idx == host::kRootIndex ? 0u : sr.node_id(idx);
  schedule_restack(container_for_host_id(tree_, root_widget_, host_id));
}

void NvGtkHost::sort_stacked_views(std::vector<GtkNodeView*>& kids, const host::SceneReader* scene) const {
  if (kids.size() < 2u) return;
  bool any_promoted = false, any_ordered = false;
  for (const GtkNodeView* v : kids) {
    if (v->stacking_host_id != 0u) any_promoted = true;
    if (v->layout_order != 0) any_ordered = true;
  }
  const bool use_tree_order = (any_promoted || any_ordered) && scene != nullptr;
  std::stable_sort(kids.begin(), kids.end(), [&](const GtkNodeView* a, const GtkNodeView* b) {
    if (a->paint_rank != b->paint_rank) return a->paint_rank < b->paint_rank;
    if (use_tree_order) return host::compare_scene_tree_order(*scene, tables_, a->id, b->id) < 0;
    return a->sibling_order < b->sibling_order;
  });
}

void NvGtkHost::restack_parent_with_scene(GtkWidget* p, const host::SceneReader* scene) {
  if (p == nullptr) return;
  GtkWidget* own_lbl = nullptr;
  if (auto* pv = gtk_internal::view_at_or_above(p); pv != nullptr && pv->content == p) own_lbl = pv->own_label;
  std::vector<GtkNodeView*> kids;
  for (GtkWidget* c = gtk_widget_get_first_child(p); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    if (auto* v = gtk_internal::view_at_or_above(c); v != nullptr && v->widget == c) kids.push_back(v);
  }
  sort_stacked_views(kids, scene);
  bool placed_label = (own_lbl == nullptr);
  GtkWidget* prev = nullptr;
  for (GtkNodeView* k : kids) {
    if (!placed_label && k->paint_rank > 0) {
      if (gtk_widget_get_prev_sibling(own_lbl) != prev) gtk_widget_insert_after(own_lbl, p, prev);
      prev = own_lbl;
      placed_label = true;
    }
    if (gtk_widget_get_prev_sibling(k->widget) != prev) gtk_widget_insert_after(k->widget, p, prev);
    place_or_alloc_child(p, *k);
    prev = k->widget;
  }
  if (!placed_label && gtk_widget_get_prev_sibling(own_lbl) != prev) gtk_widget_insert_after(own_lbl, p, prev);
  gtk_internal::sync_blend_host_class(p);
}

void NvGtkHost::restack_parent(GtkWidget* p) {
  restack_parent_with_scene(p, scene_ != nullptr ? &scene_->reader() : nullptr);
}

void NvGtkHost::reconcile_stacking_promotions(const host::SceneReader& scene) {
  if (host::sync_compositor_anim_sc_nodes(scene, comp_anim_sc_nodes_, [&](uint32_t nid, uint32_t idx) {
        if (auto* f = tree_.find(nid); f != nullptr && *f != nullptr) sync_stacking_rank(**f, idx);
      })) {
    any_stacking_dirty_in_sync_ = true;
  }
  if (any_stacking_dirty_in_sync_ && (!promoted_nodes_.empty() || !stacking_candidates_.empty())) {
    host::collect_stacking_candidates(stacking_candidates_, promoted_nodes_, stacking_candidates_scratch_);

    for (const uint32_t nid : stacking_candidates_scratch_) {
      GtkNodeView* const* found = tree_.find(nid);
      GtkNodeView* v = found != nullptr ? *found : nullptr;
      const uint32_t idx = host::node_index(nid);
      const bool valid = v != nullptr && v->widget != nullptr && scene.is_live(idx) &&
                         scene.node_id(idx) == nid &&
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
        schedule_restack(gtk_widget_get_parent(v->widget));
      }
      if (fresh_rank == 0) stacking_candidates_.erase(nid);

      const uint32_t target_host = host::resolve_stacking_host_parent_if(
          scene, tables_, idx, [&](uint32_t anc_idx) noexcept {
            GtkNodeView* const* af = tree_.find(scene.node_id(anc_idx));
            const GtkNodeView* av = af != nullptr ? *af : nullptr;
            if (av == nullptr || av->widget == nullptr || av->content == nullptr ||
                host::is_display_none(scene, anc_idx)) {
              return host::StackingAncestorPolicy::Abort;
            }
            if (av->kind == WidgetKind::NativeComponent || av->kind == WidgetKind::Scrolled ||
                (av->active_paint & components_.paint_foreground_mask()).any()) {
              return host::StackingAncestorPolicy::StopAtHost;
            }
            return host::StackingAncestorPolicy::PassThrough;
          });

      const uint32_t prev_host = v->stacking_host_id;
      const uint32_t parent_idx = host::stacking_box_parent_index(scene, idx);
      const uint32_t parent_id = parent_idx != 0u ? scene.node_id(parent_idx) : 0u;
      v->scene_parent_id = parent_id;
      if (target_host != prev_host) {
        if (GtkWidget* old_p = gtk_widget_get_parent(v->widget)) {
          mark_scroll_extents(old_p);
          schedule_restack(old_p);
        }
        set_promoted_host(*v, target_host);
        if (target_host != 0u) {
          GtkWidget* dst = container_for_host_id(tree_, root_widget_, target_host);
          v->promoted_local = host::stacking_relative_rect(scene, idx, target_host, v->local);
          if (gtk_widget_get_parent(v->widget) != dst) {
            gtk_internal::detach_from_parent(v->widget);
            gtk_widget_insert_after(v->widget, dst, nullptr);
          }
          place_or_alloc_child(dst, *v);
          mark_scroll_extents(dst);
          schedule_restack(dst);
        } else {
          GtkWidget* dst = container_for_host_id(tree_, root_widget_, parent_id);
          v->local = host::stacking_relative_rect(scene, idx, parent_id, v->local);
          if (gtk_widget_get_parent(v->widget) != dst) {
            gtk_internal::detach_from_parent(v->widget);
            gtk_widget_insert_after(v->widget, dst, nullptr);
          }
          place_or_alloc_child(dst, *v);
          mark_scroll_extents(dst);
          schedule_restack(dst);
        }
      } else if (target_host != 0u) {
        GtkWidget* dst = container_for_host_id(tree_, root_widget_, target_host);
        v->promoted_local = host::stacking_relative_rect(scene, idx, target_host, v->local);
        if (gtk_widget_get_parent(v->widget) != dst) {
          gtk_internal::detach_from_parent(v->widget);
          gtk_widget_insert_after(v->widget, dst, nullptr);
          schedule_restack(dst);
        }
        place_or_alloc_child(dst, *v);
      }
    }
  }

  for (GtkWidget* c : pending_restack_) restack_parent_with_scene(c, &scene);
  pending_restack_.clear();
}

}  // namespace nv::gtk
