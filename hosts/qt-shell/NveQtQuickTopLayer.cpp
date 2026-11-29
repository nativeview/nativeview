// Top layer of `NveQtQuickItem` over the shared `host::TopLayerPolicy` (no host-side copy of it):
// open overlays are mounted back to front (`top_layers_`, painted unclipped by the scene-graph
// builder above the item's content, each behind its item-colored scrim); a closed overlay's record
// stays alive, unmounted (`RetainedTree` keep-alive). Modal inertness: content under the topmost
// modal is hidden from accessibility (`is_inert`), unpickable (`pick` stops at the barrier) and
// skipped by Tab; focus moves into the modal and back to its opener on close
// (`host::ModalFocusRestore`).
#include "NveQtQuickInternal.hpp"

#include <algorithm>

namespace nve::qt {

void NveQtQuickItem::Impl::Adapter::set_top_layers(std::span<const host::TopLayerEntry<QuickNodeView*>> entries) {
  for (const TopLayerMount& m : host->top_layers_) m.view->top_layer = false;
  host->top_layers_.clear();
  for (const auto& e : entries) {
    QuickNodeView* v = e.handle != nullptr ? *e.handle : nullptr;
    if (v == nullptr) continue;
    v->top_layer = true;
    const QPointF pos(e.item.x, e.item.y);
    if (v->top_layer_pos != pos) {
      v->top_layer_pos = pos;
      host->mark_dirty(*v);
    }
    host->top_layers_.push_back(TopLayerMount{v, e.item});
  }
  // `RetainedTree` hands the list over only when it changed.
  host->top_layers_dirty_ = true;
  host->scene_changed_ = true;
  if (!host->tearing_down_) host->schedule_frame();
}

bool NveQtQuickItem::Impl::is_inert(const QuickNodeView& v) const noexcept {
  const host::TopLayerPolicy policy = tree_.top_layer();
  const size_t modal = policy.topmost_modal_index();
  if (modal == policy.overlays().size()) return false;
  const QuickNodeView* top = &v;
  while (!top->top_layer && top->parent != nullptr) top = top->parent;
  if (!top->top_layer) return true;  // content (or a detached record)
  for (size_t i = modal; i < top_layers_.size(); ++i) {
    if (top_layers_[i].view == top) return false;
  }
  return true;
}

size_t NveQtQuickItem::Impl::a11y_child_count(const QuickNodeView& v) const noexcept {
  return v.children.size() + (&v == &root_ ? top_layers_.size() : 0u);
}

QuickNodeView* NveQtQuickItem::Impl::a11y_child(const QuickNodeView& v, size_t index) const noexcept {
  return index < v.children.size() ? v.children[index] : top_layers_[index - v.children.size()].view;
}

bool NveQtQuickItem::Impl::step_tab(bool forward) {
  const host::TopLayerPolicy policy = tree_.top_layer();
  const size_t first_active = policy.topmost_modal_index();
  const auto by_order = [](const QuickNodeView* a, const QuickNodeView* b) { return a->order < b->order; };
  QuickNodeView* modal = nullptr;  // `nve.accessibility.modal` scope when no top-layer modal is open
  const auto find_modal = [&](auto&& self, QuickNodeView& cur) -> void {
    std::vector<QuickNodeView*> kids = cur.children;
    std::sort(kids.begin(), kids.end(), by_order);
    for (QuickNodeView* c : kids) {
      if (!c->visible || c->disabled || c->sem.hidden) continue;
      if (c->sem.modal) modal = c;
      self(self, *c);
    }
  };
  std::vector<QuickNodeView*> order;
  const auto collect_tab = [&](auto&& self, QuickNodeView& cur, bool include_self) -> void {
    if (include_self) {
      if (!cur.visible || cur.disabled || cur.sem.hidden) return;
      if (cur.focusable && !(cur.tab_index.has_value() && *cur.tab_index < 0)) order.push_back(&cur);
    }
    std::vector<QuickNodeView*> kids = cur.children;
    std::sort(kids.begin(), kids.end(), by_order);
    for (QuickNodeView* c : kids) self(self, *c, true);
  };
  const bool top_layer_modal = first_active < top_layers_.size();
  if (top_layer_modal) {
    for (size_t i = first_active; i < top_layers_.size(); ++i) collect_tab(collect_tab, *top_layers_[i].view, true);
  } else {
    for (const TopLayerMount& m : top_layers_) {
      if (m.view->visible && !m.view->disabled && !m.view->sem.hidden) {
        if (m.view->sem.modal) modal = m.view;
        find_modal(find_modal, *m.view);
      }
    }
    if (modal == nullptr) find_modal(find_modal, root_);
    if (modal != nullptr) {
      collect_tab(collect_tab, *modal, true);
    } else {
      collect_tab(collect_tab, root_, false);
      for (const TopLayerMount& m : top_layers_) collect_tab(collect_tab, *m.view, true);
    }
  }
  if (order.empty()) return top_layer_modal || modal != nullptr;
  std::stable_sort(order.begin(), order.end(), [](const QuickNodeView* a, const QuickNodeView* b) {
    const bool a_pos = a->tab_index.has_value() && *a->tab_index > 0;
    const bool b_pos = b->tab_index.has_value() && *b->tab_index > 0;
    if (a_pos != b_pos) return a_pos;
    if (a_pos && *a->tab_index != *b->tab_index) return *a->tab_index < *b->tab_index;
    return false;
  });
  const QuickNodeView* f = find(focused_);
  const auto at = std::find(order.begin(), order.end(), f);
  const ptrdiff_t n = static_cast<ptrdiff_t>(order.size());
  const ptrdiff_t i = at == order.end() ? (forward ? -1 : 0) : at - order.begin();
  set_focus(order[static_cast<size_t>(((i + (forward ? 1 : -1)) % n + n) % n)]->id);
  return true;
}

void NveQtQuickItem::Impl::settle_modal_focus(uint32_t restore) {
  // Moving focus may dispatch blur / focus and sync again: settle once, at the outermost sync.
  if (settling_focus_ || tearing_down_) return;
  settling_focus_ = true;
  const auto alive = alive_token();
  if (restore != 0u && find(restore) != nullptr) {
    set_focus(restore);
  } else if (tree_.top_layer().topmost_modal() != 0u) {
    const QuickNodeView* f = focused_ != 0u ? find(focused_) : nullptr;
    if (f == nullptr || is_inert(*f)) {
      (void)step_tab(true);
      if (alive->load(std::memory_order_acquire)) {
        if (const QuickNodeView* now = find(focused_); focused_ != 0u && (now == nullptr || is_inert(*now))) {
          set_focus(0u);
        }
      }
    }
  }
  if (alive->load(std::memory_order_acquire)) settling_focus_ = false;
}

}  // namespace nve::qt
