// Top layer of `NveQtQuickItem` over the shared `host::TopLayerPolicy` (no host-side copy of it):
// open overlays are mounted back to front (`top_layers_`, painted unclipped by the scene-graph
// builder above the item's content, each behind its item-colored scrim); a closed overlay's record
// stays alive, unmounted (`RetainedTree` keep-alive). Modal inertness: content under the topmost
// modal is hidden from accessibility (`is_inert`), unpickable (`pick` stops at the barrier) and
// skipped by Tab; focus moves into the modal and back to its opener on close
// (`host::OverlayFocusRestore`).
#include "NveQtQuickInternal.hpp"

#include <nve/host/top_layer_scene.hpp>

#include <algorithm>
#include <cstdint>
#include <utility>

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
  return !tree_.top_layer().in_active_layer(v.id, ViewTree{*this});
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
  // Allocation-free after warm-up: children are sorted in paint order on the reusable
  // `tab_kids_` stack (one [begin, end) frame per recursion level), stops go to `tab_stops_`.
  tab_kids_.clear();
  tab_stops_.clear();
  const auto push_children = [this](const QuickNodeView& cur) {
    const size_t begin = tab_kids_.size();
    tab_kids_.insert(tab_kids_.end(), cur.children.begin(), cur.children.end());
    std::sort(tab_kids_.begin() + static_cast<ptrdiff_t>(begin), tab_kids_.end(),
              [](const QuickNodeView* a, const QuickNodeView* b) { return a->order < b->order; });
    return std::pair{begin, tab_kids_.size()};
  };
  const auto skipped = [](const QuickNodeView& v) { return !v.visible || v.disabled || v.sem.hidden; };
  QuickNodeView* modal = nullptr;  // `nve.accessibility.modal` scope when no top-layer modal is open
  const auto find_modal = [&](auto&& self, const QuickNodeView& cur) -> void {
    const auto [begin, end] = push_children(cur);
    for (size_t i = begin; i < end; ++i) {
      QuickNodeView* c = tab_kids_[i];
      if (skipped(*c)) continue;
      if (c->sem.modal) modal = c;
      self(self, *c);
    }
    tab_kids_.resize(begin);
  };
  const auto collect_tab = [&](auto&& self, QuickNodeView& cur, bool include_self) -> void {
    if (include_self) {
      if (skipped(cur)) return;
      if (cur.focusable && !(cur.tab_index.has_value() && *cur.tab_index < 0)) {
        // Positive `tab_index` first (ascending), then scene order: one key, ties by visit order.
        const int32_t key = cur.tab_index.has_value() && *cur.tab_index > 0 ? *cur.tab_index : INT32_MAX;
        tab_stops_.push_back(TabStop{key, static_cast<uint32_t>(tab_stops_.size()), &cur});
      }
    }
    const auto [begin, end] = push_children(cur);
    for (size_t i = begin; i < end; ++i) self(self, *tab_kids_[i], true);
    tab_kids_.resize(begin);
  };
  const bool top_layer_modal = first_active < top_layers_.size();
  if (top_layer_modal) {
    for (size_t i = first_active; i < top_layers_.size(); ++i) collect_tab(collect_tab, *top_layers_[i].view, true);
  } else {
    for (const TopLayerMount& m : top_layers_) {
      if (!skipped(*m.view)) {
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
  if (tab_stops_.empty()) return top_layer_modal || modal != nullptr;
  std::sort(tab_stops_.begin(), tab_stops_.end(),
            [](const TabStop& a, const TabStop& b) { return a.key != b.key ? a.key < b.key : a.seq < b.seq; });
  const QuickNodeView* f = find(focused_);
  const auto at = std::find_if(tab_stops_.begin(), tab_stops_.end(), [f](const TabStop& s) { return s.view == f; });
  const ptrdiff_t n = static_cast<ptrdiff_t>(tab_stops_.size());
  const ptrdiff_t i = at == tab_stops_.end() ? (forward ? -1 : 0) : at - tab_stops_.begin();
  set_focus(tab_stops_[static_cast<size_t>(((i + (forward ? 1 : -1)) % n + n) % n)].view->id);
  return true;
}

void NveQtQuickItem::Impl::settle_overlay_focus() {
  // Moving focus may dispatch blur / focus and sync again: settle once, at the outermost sync.
  if (settling_focus_ || tearing_down_) return;
  settling_focus_ = true;
  const auto alive = alive_token();
  const auto live = [&] { return alive->load(std::memory_order_acquire); };
  host::settle_overlay_focus(
      session().runtime(), modal_focus_, [&] { return focused_; },
      [&](uint32_t node) {
        set_focus(node);
        return live();
      },
      [&] {
        (void)step_tab(true);
        return live();
      });
  if (live()) settling_focus_ = false;
}

}  // namespace nve::qt
