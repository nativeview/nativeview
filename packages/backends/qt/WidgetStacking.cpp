// Host-side CSS `z-index` promotion across non-stacking-context parents for Qt Widgets
// (`NvQtWidget`), reusing shared `nv/host/stacking.hpp` classification and DFS tree ordering.
#include <nv/qt/widget_internal.hpp>

#include <nv/host/stacking.hpp>

#include <algorithm>
#include <span>
#include <vector>

namespace nv::qt {

namespace {

QWidget* container_for_host_id(NvQtWidget::Impl& impl, uint32_t host_id) noexcept {
  if (host_id == 0u || host::node_index(host_id) == host::kRootIndex) return impl.content_root_;
  if (QtNodeView* hp = impl.find(host_id); hp != nullptr && hp->content != nullptr) return hp->content;
  return impl.content_root_;
}

void reparent_view_and_shadow(QtNodeView& v, QWidget* dst) {
  if (v.widget->parentWidget() != dst) v.widget->setParent(dst);
  if (v.shadow != nullptr && v.shadow->parentWidget() != dst) v.shadow->setParent(dst);
  v.widget->setVisible(v.widget_shown());
  if (v.shadow != nullptr) v.shadow->setVisible(v.visible);
}

}  // namespace

const QtNodeView* NvQtWidget::Impl::logical_parent_of(const QtNodeView* v) const noexcept {
  if (v == nullptr || v->top_layer || v->scene_parent_id == 0u ||
      host::node_index(v->scene_parent_id) == host::kRootIndex) {
    return nullptr;
  }
  return const_cast<Impl*>(this)->find(v->scene_parent_id);
}

bool NvQtWidget::Impl::is_subtree_disabled(const QtNodeView* v) const noexcept {
  if (root_sem_.disabled) return true;
  int depth = 0;
  for (const QtNodeView* cur = v; cur != nullptr && depth < 512; cur = logical_parent_of(cur), ++depth) {
    if (cur->sem.disabled) return true;
  }
  return false;
}

void NvQtWidget::Impl::sync_promoted_disabled_states() {
  for (const uint32_t pid : promoted_nodes_) {
    if (QtNodeView* pv = find(pid); pv != nullptr && pv->widget != nullptr) {
      const bool enabled = !is_subtree_disabled(pv);
      if (pv->widget->isEnabled() != enabled) pv->widget->setEnabled(enabled);
    }
  }
}

void NvQtWidget::Impl::set_promoted_host(QtNodeView& v, uint32_t next_host) {
  host::set_promoted_host_in(v.id, v.stacking_host_id, next_host, promoted_nodes_, promoted_by_host_);
}

void NvQtWidget::Impl::forget_stacking_node(uint32_t nid, QtNodeView* v) {
  host::forget_stacking_node_in(
      nid, v != nullptr ? &v->stacking_host_id : nullptr, promoted_nodes_, promoted_by_host_,
      stacking_candidates_, [](uint32_t) {});
  comp_anim_sc_nodes_.erase(nid);
}

void NvQtWidget::Impl::apply_visibility(QtNodeView& v, bool display_none, bool visibility_hidden) {
  const bool next_vis = !display_none && !visibility_hidden;
  const bool changed = v.display_none != display_none || v.visible != next_vis;
  v.display_none = display_none;
  v.visible = next_vis;
  if (v.widget != nullptr && v.widget->parentWidget() != nullptr) {
    v.widget->setVisible(v.widget_shown());
    if (changed) {
      v.widget->update();
      if (v.foreground != nullptr) v.foreground->update();
    }
  }
  if (!v.visible) {
    if (v.widget != nullptr) v.widget->unsetCursor();
    if (v.frame != nullptr) {
      v.frame->setFocusPolicy(Qt::NoFocus);
      if (v.frame->hasFocus()) v.frame->clearFocus();
    }
  } else if (changed && v.frame != nullptr && !v.sem.disabled && v.sem.focusable) {
    v.frame->setFocusPolicy(v.keep_focus_on_press ? Qt::TabFocus : Qt::StrongFocus);
  }
  if (v.shadow != nullptr) v.shadow->setVisible(v.widget != nullptr && v.widget->parentWidget() != nullptr && v.visible);
}

void NvQtWidget::Impl::sync_stacking_rank(QtNodeView& v, uint32_t index) {
  const host::SceneReader* sr = active_scene() != nullptr ? &active_scene()->reader() : nullptr;
  uint8_t extra = v.foreground != nullptr ? 64u : 0u;
  if (sr != nullptr && host::is_display_none(*sr, index)) extra |= 128u;
  if (const NvNodeRow* row = sr != nullptr ? sr->row(index) : nullptr) {
    if (const host::RowRef vr = scene_tables().visual.at(index, *row); vr.present()) {
      extra |= static_cast<uint8_t>((vr.bits(NV_TABLE_VISUAL_VISIBILITY) & 3u) << 4u);
    }
  }
  const bool rank_changed = host::classify_and_track_stacking(
      sr, &scene_tables(), v.id, index, true, extra, v.paint_rank, v.layout_order, v.stacking_barrier_bits,
      v.stacking_host_id, stacking_candidates_, promoted_nodes_, any_stacking_dirty_in_sync_);
  if (rank_changed && v.widget != nullptr && v.widget->parentWidget() != nullptr) {
    restack_.insert(v.widget->parentWidget());
  }
}

void NvQtWidget::Impl::sync_ordered_container(uint32_t idx, bool& flag, bool& known) {
  const host::RuntimeSceneGuard* guard = active_scene();
  if (guard == nullptr) return;
  const host::SceneReader& sr = guard->reader();
  const bool flipped = host::sync_ordered_container_in(
      sr, scene_tables(), idx, flag, known, any_stacking_dirty_in_sync_, [&](uint32_t child_id) {
        if (QtNodeView* cv = find(child_id)) sync_stacking_rank(*cv, host::node_index(child_id));
      });
  if (!flipped) return;
  const uint32_t host_id = idx == host::kRootIndex ? 0u : sr.node_id(idx);
  if (QWidget* dst = container_for_host_id(*this, host_id)) restack_.insert(dst);
}

void NvQtWidget::Impl::reconcile_stacking_promotions(const host::SceneReader& scene) {
  if (host::sync_compositor_anim_sc_nodes(scene, comp_anim_sc_nodes_, [&](uint32_t nid, uint32_t idx) {
        if (QtNodeView* v = find(nid)) sync_stacking_rank(*v, idx);
      })) {
    any_stacking_dirty_in_sync_ = true;
  }
  if (!any_stacking_dirty_in_sync_) return;
  if (promoted_nodes_.empty() && stacking_candidates_.empty()) return;
  const host::SceneTables& tables = scene_tables();
  host::collect_stacking_candidates(stacking_candidates_, promoted_nodes_, stacking_candidates_scratch_);

  for (const uint32_t nid : stacking_candidates_scratch_) {
    QtNodeView* v = find(nid);
    const uint32_t idx = host::node_index(nid);
    const bool valid = v != nullptr && v->widget != nullptr && !v->top_layer &&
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
      if (QWidget* p = v->widget->parentWidget()) restack_.insert(p);
    }
    if (fresh_rank == 0) stacking_candidates_.erase(nid);

    const uint32_t target_host = host::resolve_stacking_host_parent_if(
        scene, tables, idx, [&](uint32_t anc_idx) noexcept {
          const QtNodeView* av = find(scene.node_id(anc_idx));
          if (av == nullptr || av->widget == nullptr || av->content == nullptr ||
              host::is_display_none(scene, anc_idx)) {
            return host::StackingAncestorPolicy::Abort;
          }
          if (av->kind == NativeKind::NativeComponent) {
            return av->native_has_child_container ? host::StackingAncestorPolicy::StopAtHost
                                                  : host::StackingAncestorPolicy::Abort;
          }
          return (av->scroll != nullptr || av->foreground != nullptr)
                     ? host::StackingAncestorPolicy::StopAtHost
                     : host::StackingAncestorPolicy::PassThrough;
        });

    const uint32_t prev_host = v->stacking_host_id;
    const uint32_t parent_idx = host::stacking_box_parent_index(scene, idx);
    const uint32_t parent_id = parent_idx != 0u ? scene.node_id(parent_idx) : 0u;
    v->scene_parent_id = parent_id;
    apply_visibility(*v, host::is_display_none(scene, idx), host::effective_visibility_hidden(scene, tables.visual, idx));
    if (target_host != prev_host) {
      if (QWidget* old_p = v->widget->parentWidget()) {
        restack_.insert(old_p);
        mark_scroll_extent(old_p);
      }
      set_promoted_host(*v, target_host);
      if (target_host != 0u) {
        QWidget* dst = container_for_host_id(*this, target_host);
        v->promoted_local = host::stacking_relative_rect(scene, idx, target_host, v->local);
        reparent_view_and_shadow(*v, dst);
        v->widget->setEnabled(!is_subtree_disabled(v));
        place_node_widget(*v);
        if (v->shadow != nullptr) sync_layer_effect(*v);
        restack_.insert(dst);
        mark_scroll_extent(dst);
      } else {
        QWidget* dst = container_for_host_id(*this, parent_id);
        v->local = host::stacking_relative_rect(scene, idx, parent_id, v->local);
        reparent_view_and_shadow(*v, dst);
        v->widget->setEnabled(!v->sem.disabled);
        place_node_widget(*v);
        if (v->shadow != nullptr) sync_layer_effect(*v);
        restack_.insert(dst);
        mark_scroll_extent(dst);
      }
    } else if (target_host != 0u) {
      QWidget* dst = container_for_host_id(*this, target_host);
      v->promoted_local = host::stacking_relative_rect(scene, idx, target_host, v->local);
      if (v->widget->parentWidget() != dst) {
        reparent_view_and_shadow(*v, dst);
        restack_.insert(dst);
      }
      v->widget->setEnabled(!is_subtree_disabled(v));
      place_node_widget(*v);
      if (v->shadow != nullptr) sync_layer_effect(*v);
    }
  }
}

void NvQtWidget::Impl::restack_with_scene(QWidget* container, const host::SceneReader* scene) {
  if (container == nullptr) return;
  std::vector<QtNodeView*> kids;
  for (QObject* child : container->children()) {
    auto* w = qobject_cast<QWidget*>(child);
    if (w == nullptr || !w->property(kNodeIdProperty).isValid()) continue;
    if (QtNodeView* v = find(static_cast<uint32_t>(w->property(kNodeIdProperty).toULongLong()))) kids.push_back(v);
  }
  bool any_promoted = false, any_ordered = false;
  for (const QtNodeView* v : kids) {
    if (v->stacking_host_id != 0u) any_promoted = true;
    if (v->layout_order != 0) any_ordered = true;
  }
  const bool use_tree_order = (any_promoted || any_ordered) && scene != nullptr;
  const host::SceneTables& tables = scene_tables();
  std::stable_sort(kids.begin(), kids.end(), [&](const QtNodeView* a, const QtNodeView* b) {
    if (a->paint_rank != b->paint_rank) return a->paint_rank < b->paint_rank;
    if (use_tree_order) {
      return host::compare_scene_tree_order(*scene, tables, a->id, b->id) < 0;
    }
    return a->order < b->order;
  });
  for (QtNodeView* v : kids) {
    if (v->shadow != nullptr) v->shadow->raise();
    v->widget->raise();
  }
  if (const QVariant id = container->property(kNodeIdProperty); id.isValid()) {
    if (QtNodeView* owner = find(static_cast<uint32_t>(id.toULongLong())); owner != nullptr && owner->foreground != nullptr) {
      owner->foreground->raise();
    }
  }
}

void NvQtWidget::Impl::restack(QWidget* container) {
  const host::SceneReader* sr = active_scene() != nullptr ? &active_scene()->reader() : nullptr;
  restack_with_scene(container, sr);
}

}  // namespace nv::qt
