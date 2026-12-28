// Top layer of `NvQtQuickItem` over the shared `host::TopLayerPolicy` (no host-side copy of it):
// open overlays are mounted back to front (`top_layers_`, painted unclipped by the scene-graph
// builder above the item's content, each behind its item-colored scrim); a closed overlay's record
// stays alive, unmounted (`RetainedTree` keep-alive). Modal inertness: content under the topmost
// modal is hidden from accessibility (`is_inert`), unpickable (`pick` stops at the barrier) and
// skipped by Tab; focus moves into the modal and back to its opener on close
// (`host::OverlayFocusRestore`).
#include <nv/qt/quick_internal.hpp>

#include <nv/host/top_layer_scene.hpp>

#include <QBuffer>
#include <QClipboard>
#include <QGuiApplication>
#include <QImage>
#include <QMimeData>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <utility>

namespace nv::qt {

void NvQtQuickItem::Impl::Adapter::set_top_layers(std::span<const host::TopLayerEntry<QuickNodeView*>> entries) {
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
    host->sync_subtree_native_items(*v);
    host->top_layers_.push_back(TopLayerMount{v, e.item});
  }
  // `RetainedTree` hands the list over only when it changed.
  host->top_layers_dirty_ = true;
  host->scene_changed_ = true;
  if (!host->tearing_down_) host->schedule_frame();
}

bool NvQtQuickItem::Impl::is_inert(const QuickNodeView& v) const noexcept {
  return !tree_.top_layer().in_active_layer(v.id, ViewTree{*this});
}

size_t NvQtQuickItem::Impl::a11y_child_count(const QuickNodeView& v) const noexcept {
  return v.children.size() + (&v == &root_ ? top_layers_.size() : 0u);
}

QuickNodeView* NvQtQuickItem::Impl::a11y_child(const QuickNodeView& v, size_t index) const noexcept {
  return index < v.children.size() ? v.children[index] : top_layers_[index - v.children.size()].view;
}

bool NvQtQuickItem::Impl::step_tab(bool forward) {
  uint32_t target = 0u;
  uint32_t out_flags = 0u;
  const uint8_t dir = forward ? NV_FOCUS_DIR_NEXT : NV_FOCUS_DIR_PREV;
  if (session().runtime().focus_traverse(focused_, dir, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW, &target,
                                         &out_flags) != NV_RUNTIME_OK) {
    return false;
  }
  if ((out_flags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) {
    const auto alive = alive_token();
    (void)pump();
    if (!alive->load(std::memory_order_acquire)) return true;
  }
  if (target == 0u) return (out_flags & NV_FOCUS_TRAVERSE_OUT_TRAPPED) != 0u;
  set_focus(target);
  return true;
}

void NvQtQuickItem::Impl::settle_overlay_focus() {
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

bool NvQtQuickItem::Impl::handle_paste_shortcut(const QuickNodeView* focused, uint32_t flags) {
  const uint32_t modal_id = tree_.top_layer().topmost_modal();
  const QuickNodeView* start = focused;
  if (start == nullptr) {
    if (modal_id != 0u) {
      QuickNodeView* const* found = tree_.find(modal_id);
      if (found == nullptr || *found == nullptr) return false;
      start = *found;
    } else {
      start = &root_;
    }
  } else if (modal_id != 0u && is_inert(*start)) {
    return false;
  }
  const QuickNodeView* listener = nullptr;
  for (const QuickNodeView* v = start; v != nullptr; v = v->parent) {
    if (v->disabled) return false;
    if (listener == nullptr && v->wants(NV_INTERACTION_EVENT_PASTE)) listener = v;
    if (v->top_layer || (modal_id != 0u && v->id == modal_id)) break;
  }
  const uint32_t target = listener != nullptr ? listener->id : start->id;
  if (target == 0u) return false;
  QClipboard* cb = QGuiApplication::clipboard();
  const QMimeData* mime = cb != nullptr ? cb->mimeData() : nullptr;
  std::optional<QByteArray> text_utf8, html_utf8;
  QByteArray png_bytes;
  if (mime != nullptr) {
    if (mime->hasText()) text_utf8 = mime->text().toUtf8();
    if (mime->hasHtml()) html_utf8 = mime->html().toUtf8();
    if (mime->hasImage()) {
      const QImage img = qvariant_cast<QImage>(mime->imageData());
      if (!img.isNull()) { QBuffer buf(&png_bytes); buf.open(QIODevice::WriteOnly); (void)img.save(&buf, "PNG"); }
    }
  }
  std::optional<std::string_view> opt_text, opt_html;
  if (text_utf8) opt_text = std::string_view(text_utf8->constData(), static_cast<size_t>(text_utf8->size()));
  if (html_utf8) opt_html = std::string_view(html_utf8->constData(), static_cast<size_t>(html_utf8->size()));
  std::array<host::PasteFileSpan, 1> files{};
  size_t file_count = 0u;
  if (!png_bytes.isEmpty()) {
    files[0] = host::PasteFileSpan{"clipboard.png", "image/png",
                                   std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(png_bytes.constData()),
                                                            static_cast<size_t>(png_bytes.size()))};
    file_count = 1u;
  }
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  (void)dispatch_paste_ex(target, opt_text, opt_html, std::span<const host::PasteFileSpan>(files.data(), file_count),
                          false, flags, &disp);
  return host::key_default_prevented(disp);
}

void NvQtQuickItem::Impl::on_keyboard_reveal_restore() {
  const auto alive = alive_token();
  if (!saved_keyboard_scrolls_.empty()) {
    const auto saved = std::exchange(saved_keyboard_scrolls_, {});
    for (const auto& rec : saved) {
      if (!alive->load(std::memory_order_acquire)) return;
      QuickNodeView* sc = find(rec.scroller_id);
      if (sc == nullptr || !sc->scrollable) continue;
      const QSizeF cs = quick_scroll_content_size_of(*sc);
      const float cur_y = static_cast<float>(sc->scroll.y());
      const float max_y = std::max(0.0f, static_cast<float>(cs.height() - sc->local.height()));
      const float target_y = (std::abs(cur_y - rec.last_revealed_y) <= 1.0f)
                                 ? std::clamp(rec.saved_y, 0.0f, max_y)
                                 : std::clamp(cur_y, 0.0f, max_y);
      if (std::abs(target_y - cur_y) <= 0.5f) continue;
      if (const auto now = set_scroll_offset(sc->id, static_cast<float>(sc->scroll.x()), target_y)) {
        sc->scroll = *now;
        update_sticky_for_scroller(sc->id, static_cast<float>(now->x()), static_cast<float>(now->y()));
        sync_subtree_native_items(*sc);
        if (sc->fading_edge_length > 0.0f) bump_paint(*sc); else mark_dirty(*sc);
        (void)dispatch_scroll(sc->id, static_cast<float>(now->x()), static_cast<float>(now->y()),
                              static_cast<float>(cs.width()), static_cast<float>(cs.height()));
      }
    }
  }
  if (!saved_flickable_scrolls_.empty()) {
    const auto saved = std::exchange(saved_flickable_scrolls_, {});
    for (const auto& rec : saved) {
      if (rec.item.isNull()) continue;
      const double origin_y = rec.item->property("originY").toDouble();
      const double max_y = origin_y + std::max(0.0, rec.item->property("contentHeight").toDouble() - rec.item->height());
      const double cur_y = rec.item->property("contentY").toDouble();
      const double target_y = (std::abs(cur_y - rec.last_revealed_y) <= 1.0)
                                  ? std::clamp(rec.saved_y, origin_y, max_y)
                                  : std::clamp(cur_y, origin_y, max_y);
      if (std::abs(target_y - cur_y) > 0.5) rec.item->setProperty("contentY", target_y);
    }
  }
}

bool NvQtQuickItem::Impl::on_keyboard_reveal_requested(float keyboard_height_dp, bool os_adjusts_resize) {
  if (owner_ == nullptr || focused_ == 0u) return false;
  const float surface_h = owner_->height() > 0.0 ? static_cast<float>(owner_->height()) : config().height;
  const float limit_y = keyboard_reveal_limit(surface_h, keyboard_height_dp, true, os_adjusts_resize);
  QuickNodeView* f = std::isfinite(limit_y) ? find(focused_) : nullptr;
  if (f == nullptr || f == &root_) return false;

  const QPointF f_origin = origin_of(*f);
  float target_top = static_cast<float>(f_origin.y());
  float target_bottom = target_top + static_cast<float>(f->local.height());
  bool scrolled_any = false;
  const auto alive = alive_token();

  std::vector<uint32_t> active_scrollers;
  bool crossed_top_layer = false;
  for (QuickNodeView* p = f; p != nullptr && p != &root_; p = p->parent) {
    if (p->top_layer) { crossed_top_layer = true; break; }
    if (p != f && p->scrollable && p->scroll_axes != NV_SCROLL_AXES_HORIZONTAL) active_scrollers.push_back(p->id);
  }
  for (size_t i = saved_keyboard_scrolls_.size(); i-- > 0u;) {
    if (!alive->load(std::memory_order_acquire)) return false;
    const auto rec = saved_keyboard_scrolls_[i];
    if (std::find(active_scrollers.begin(), active_scrollers.end(), rec.scroller_id) != active_scrollers.end()) continue;
    saved_keyboard_scrolls_.erase(saved_keyboard_scrolls_.begin() + static_cast<ptrdiff_t>(i));
    if (QuickNodeView* sc = find(rec.scroller_id); sc != nullptr && sc->scrollable) {
      const QSizeF cs = quick_scroll_content_size_of(*sc);
      const float cur_y = static_cast<float>(sc->scroll.y());
      const float max_y = std::max(0.0f, static_cast<float>(cs.height() - sc->local.height()));
      const float ty = (std::abs(cur_y - rec.last_revealed_y) <= 1.0f) ? std::clamp(rec.saved_y, 0.0f, max_y) : std::clamp(cur_y, 0.0f, max_y);
      if (std::abs(ty - cur_y) > 0.5f) {
        if (const auto now = set_scroll_offset(sc->id, static_cast<float>(sc->scroll.x()), ty)) {
          sc->scroll = *now;
          update_sticky_for_scroller(sc->id, static_cast<float>(now->x()), static_cast<float>(now->y()));
          sync_subtree_native_items(*sc);
          if (sc->fading_edge_length > 0.0f) bump_paint(*sc); else mark_dirty(*sc);
          (void)dispatch_scroll(sc->id, static_cast<float>(now->x()), static_cast<float>(now->y()),
                                static_cast<float>(cs.width()), static_cast<float>(cs.height()));
        }
      }
    }
  }

  for (const uint32_t sc_id : active_scrollers) {
    if (!alive->load(std::memory_order_acquire)) return scrolled_any;
    QuickNodeView* p = find(sc_id);
    if (p == nullptr || !p->scrollable) continue;
    const QPointF vp_origin = origin_of(*p);
    const float vp_top = static_cast<float>(vp_origin.y());
    const float vp_bottom = vp_top + static_cast<float>(p->local.height());
    const float eff_bottom = std::min(vp_bottom, limit_y);
    if (eff_bottom <= vp_top) continue;
    const float dy = reveal_delta(target_top, target_bottom, vp_top, eff_bottom);
    if (std::abs(dy) <= 0.5f) continue;
    const QSizeF cs = quick_scroll_content_size_of(*p);
    const float cur_y = static_cast<float>(p->scroll.y());
    const float max_y = std::max(0.0f, static_cast<float>(cs.height() - p->local.height()));
    const float next_y = std::clamp(cur_y + dy, 0.0f, max_y);
    if (std::abs(next_y - cur_y) <= 0.5f) continue;
    auto it = std::find_if(saved_keyboard_scrolls_.begin(), saved_keyboard_scrolls_.end(),
                           [sc_id](const SavedQuickScroll& r) { return r.scroller_id == sc_id; });
    if (it == saved_keyboard_scrolls_.end()) saved_keyboard_scrolls_.push_back({sc_id, cur_y, next_y});
    else it->last_revealed_y = next_y;
    if (const auto now = set_scroll_offset(p->id, static_cast<float>(p->scroll.x()), next_y)) {
      const float actual = static_cast<float>(now->y()) - cur_y;
      p->scroll = *now;
      if (it != saved_keyboard_scrolls_.end()) it->last_revealed_y = static_cast<float>(now->y());
      else if (!saved_keyboard_scrolls_.empty()) saved_keyboard_scrolls_.back().last_revealed_y = static_cast<float>(now->y());
      update_sticky_for_scroller(p->id, static_cast<float>(now->x()), static_cast<float>(now->y()));
      sync_subtree_native_items(*p);
      if (p->fading_edge_length > 0.0f) bump_paint(*p); else mark_dirty(*p);
      (void)dispatch_scroll(p->id, static_cast<float>(now->x()), static_cast<float>(now->y()),
                            static_cast<float>(cs.width()), static_cast<float>(cs.height()));
      target_top -= actual; target_bottom -= actual; scrolled_any = true;
    }
  }

  if (crossed_top_layer) return scrolled_any;
  for (QQuickItem* anc = owner_->parentItem(); anc != nullptr; anc = anc->parentItem()) {
    if (!anc->inherits("QQuickFlickable")) continue;
    if (!anc->property("interactive").toBool() || anc->property("flickableDirection").toInt() == 1) continue;
    const double origin_y = anc->property("originY").toDouble();
    const double cur_y = anc->property("contentY").toDouble();
    const double max_y = origin_y + std::max(0.0, anc->property("contentHeight").toDouble() - anc->height());
    if (max_y <= origin_y + 0.5) continue;
    const QPointF owner_in_anc = owner_->mapToItem(anc, QPointF(0.0, 0.0));
    const float anc_top = static_cast<float>(owner_in_anc.y()) + target_top;
    const float anc_bottom = static_cast<float>(owner_in_anc.y()) + target_bottom;
    const float mapped_limit = static_cast<float>(owner_->mapToItem(anc, QPointF(0.0, static_cast<double>(limit_y))).y());
    const float eff_bottom = std::min(static_cast<float>(anc->height()), mapped_limit);
    if (!std::isfinite(eff_bottom) || eff_bottom <= 0.0f) continue;
    const float dy = reveal_delta(anc_top, anc_bottom, 0.0f, eff_bottom);
    if (std::abs(dy) <= 0.5f) continue;
    const double next_y = std::clamp(cur_y + static_cast<double>(dy), origin_y, max_y);
    if (std::abs(next_y - cur_y) <= 0.5) continue;
    auto it = std::find_if(saved_flickable_scrolls_.begin(), saved_flickable_scrolls_.end(),
                           [anc](const SavedFlickableScroll& r) { return r.item.data() == anc; });
    if (it == saved_flickable_scrolls_.end()) saved_flickable_scrolls_.push_back({QPointer<QQuickItem>(anc), cur_y, next_y});
    else it->last_revealed_y = next_y;
    anc->setProperty("contentY", next_y);
    const float actual = static_cast<float>(next_y - cur_y);
    target_top -= actual; target_bottom -= actual; scrolled_any = true;
  }
  return scrolled_any;
}

}  // namespace nv::qt
