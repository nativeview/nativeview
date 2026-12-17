// Damage tracking of the retained Windows visual tree: touched views' old and new painted
// bounds, scroll shifts, and repaints that spread beyond a changed view (content-filter spill of
// filtered ancestors, backdrop-filter nodes over changed content). Portable (built on every OS).
#include <nv/windows/visual_tree.hpp>

#include <algorithm>
#include <cmath>

namespace nv::win {

void NvWinVisualTree::apply_scroll_offsets(const host::SceneReader& scene,
                                           const host::PendingScrollQueue* pending_scrolls) {
  bool changed = false;
  const auto apply = [&](WinNodeVisual& v, const NvScrollOffset& s) {
    if (pending_scrolls != nullptr && pending_scrolls->contains(v.id)) return;
    const float x = std::isfinite(s.x) ? s.x : 0.0f, y = std::isfinite(s.y) ? s.y : 0.0f;
    if (v.scroll_x == x && v.scroll_y == y) return;
    v.scroll_x = x;
    v.scroll_y = y;
    damage_ = damage_.unite(v.bounds);  // the scrolled content is clipped to the container
    touch_descendants(v);               // ... and their bounds moved with it
    changed = true;
  };
  for (const uint32_t id : scrolled_) {  // dropped offsets read {0, 0}
    if (WinNodeVisual* v = find_mut(id)) apply(*v, scene.scroll_offset(id));
  }
  scrolled_.clear();
  for (const NvScrollOffset& s : scene.scroll_offsets()) {
    if (WinNodeVisual* v = find_mut(s.node_id)) {
      apply(*v, s);
      scrolled_.push_back(s.node_id);
    }
  }
  if (changed) ++revision_;
}

void NvWinVisualTree::set_scroll_offset(uint32_t id, float x, float y) {
  WinNodeVisual* v = find_mut(id);
  if (v == nullptr || (v->scroll_x == x && v->scroll_y == y)) return;
  v->scroll_x = x;
  v->scroll_y = y;
  if (std::find(scrolled_.begin(), scrolled_.end(), id) == scrolled_.end()) scrolled_.push_back(id);
  damage_ = damage_.unite(v->bounds);
  touch_descendants(*v);
  settle_damage();  // outside a sync: the bounds are refreshed now
  ++revision_;
}

void NvWinVisualTree::touch(WinNodeVisual& v) {
  if (v.touched_pass == touch_pass_) return;
  v.touched_pass = touch_pass_;
  touched_.push_back(v.id);
}

void NvWinVisualTree::touch_descendants(WinNodeVisual& v) {
  if (v.subtree_pass == touch_pass_) return;
  v.subtree_pass = touch_pass_;
  subtree_.assign(v.children.begin(), v.children.end());
  while (!subtree_.empty()) {
    const uint32_t id = subtree_.back();
    subtree_.pop_back();
    WinNodeVisual* c = find_mut(id);
    if (c == nullptr) continue;
    touch(*c);
    if (c->subtree_pass == touch_pass_) continue;  // an ancestor moved too: already queued
    c->subtree_pass = touch_pass_;
    subtree_.insert(subtree_.end(), c->children.begin(), c->children.end());
  }
}

void NvWinVisualTree::settle_damage() {
  for (const uint32_t id : touched_) {
    WinNodeVisual* v = find_mut(id);
    const auto f = v != nullptr ? frame_of(id) : std::nullopt;
    if (!f) continue;
    // A content filter on an ancestor (blur, shadow, dilate) spreads the view's paint further.
    float spill = 0.0f;
    for (const WinNodeVisual* a = parent_in_layer(v); a != nullptr; a = parent_in_layer(a)) spill += a->filter_outset;
    const Rect now = f->painted(f->rect.inflate(v->shadow_reach + spill));
    damage_ = damage_.unite(v->bounds).unite(now);
    v->bounds = now;
  }
  touched_.clear();
  ++touch_pass_;
}

Rect NvWinVisualTree::take_damage() noexcept {
  Rect out = full_damage_ ? root_rect_.unite(damage_) : damage_;
  // A backdrop filter re-samples (and blurs) everything behind it: a change under part of it
  // repaints all of it.
  for (const uint32_t id : backdrops_) {
    if (const WinNodeVisual* v = find(id); v != nullptr && v->bounds.intersects(out)) out = out.unite(v->bounds);
  }
  damage_ = Rect{};
  full_damage_ = false;
  return out;
}

}  // namespace nv::win
