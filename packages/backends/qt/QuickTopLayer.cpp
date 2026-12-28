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

#include <array>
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

}  // namespace nv::qt
