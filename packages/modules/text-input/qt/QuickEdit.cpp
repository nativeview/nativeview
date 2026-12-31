// `nv.text_input` Qt Quick item editing: key handling, IME composition, controlled `Change`
// dispatch, and selection reporting / programmatic selection writes.
#include "CaretRect.hpp"
#include "QuickItem.hpp"

#include <QKeyEvent>
#include <QKeySequence>
#include <QPointer>

#include <algorithm>
#include <array>
#include <utility>

namespace nv::text_input_qt {

using nv::text_input::ControlledAnswer;

void NvQtQuickTextInputItem::SelectionIo::write(std::string_view displayed,
                                                nv::text_input::TextSelection clamped) const {
  const auto [a16, f16] = utf16_selection_from_utf8(displayed, clamped);
  item.anchor_ = a16;
  item.caret_ = f16;
  item.update();
  if (item.focused_ || item.hasActiveFocus()) notify_input_method(Qt::ImCursorPosition | Qt::ImAnchorPosition);
}

void NvQtQuickTextInputItem::emit_selection_rect(uint32_t qstart, uint32_t qend, uint32_t qgen) {
  if (host_ == nullptr || owner_ == nullptr) return;
  if (qgen == 0u) {
    if (!listens_selection_rect_) return;
  } else if (qgen != current_rect_query_gen_ || !selection_rect_.has_pending_query(qgen)) {
    return;
  }
  const QRectF content = content_box_.isValid() && !content_box_.isEmpty() ? content_box_ : boundingRect();
  const QPointF origin = root_item_ != nullptr ? mapToItem(root_item_, QPointF(0.0, 0.0)) : position();
  const bool composing = composing_ || !preedit_.isEmpty();
  const LiveRectCacheKey key{edit_rev_, layout_rev_, anchor_, caret_, origin, content, composing};
  if (qgen == 0u && live_rect_cache_valid_ && live_rect_cache_ == key) return;

  const std::string utf8 = edit_.toStdString();
  const auto live_sel = utf8_selection_from_utf16(utf8, anchor_, caret_);
  const auto q = nv::text_input::resolve_rect_query(utf8, qstart, qend, qgen, live_sel);
  static const QList<QTextLayout::FormatRange> kEmptySpans;
  const auto& active_spans = (!secure_ && spans_.active) ? spans_.formats : kEmptySpans;
  const auto rect = measure_qt_quick_selection_rect(
      edit_, preedit_, style_, content, origin, multiline_, secure_, caret_, active_spans, q.lo, q.hi, utf8,
      q.is_live, composing, qgen);
  if (qgen == 0u) {
    live_rect_cache_ = key;
    live_rect_cache_valid_ = true;
  }
  if (!selection_rect_.should_emit(rect)) return;
  const uint32_t prev_gen = selection_rect_.last_query_gen();
  if (qgen != 0u) selection_rect_.ack_query(qgen);
  const QPointer<NvQtQuickTextInputItem> guard(this);
  const bool ok = host_->dispatch_table_event_ok(
      NV_TABLE_TEXT_INPUT_KEY, id_, NV_TEXT_INPUT_EVENT_SELECTION_RECT,
      nv::text_input::encode_selection_rect_payload(rect));
  if (!ok && !guard.isNull()) {
    if (qgen != 0u && selection_rect_.last_query_gen() == qgen) {
      selection_rect_.restore_query_gen(prev_gen);
    } else if (qgen == 0u) {
      selection_rect_.on_unsubscribed();
      live_rect_cache_valid_ = false;
    }
  }
}

void NvQtQuickTextInputItem::emit_selection_change() {
  if (host_ == nullptr || owner_ == nullptr) return;
  const QPointer<NvQtQuickTextInputItem> guard(this);
  if (!composing_ && preedit_.isEmpty() && listens_selection_change_) {
    const std::string utf8 = edit_.toStdString();
    const auto sel = utf8_selection_from_utf16(utf8, anchor_, caret_);
    if (selection_.on_host_selection(sel)) {
      (void)host_->dispatch_table_event(NV_TABLE_TEXT_INPUT_KEY, id_, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                                        nv::text_input::encode_selection_payload(sel));
      if (guard.isNull()) return;
    }
  }
  if (listens_selection_rect_) {
    emit_selection_rect(nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
  }
}

void NvQtQuickTextInputItem::set_user_selection(int anchor, int caret) {
  const int len = static_cast<int>(edit_.size());
  anchor_ = std::clamp(anchor, 0, len);
  caret_ = std::clamp(caret, 0, len);
  update();
  notify_input_method(Qt::ImCursorPosition | Qt::ImAnchorPosition);
  emit_selection_change();
}

void NvQtQuickTextInputItem::apply_edit(const QString& text, int caret) {
  if (host_ == nullptr || owner_ == nullptr) return;
  QString next = text;
  if (max_length_ > 0u && static_cast<uint32_t>(next.size()) > max_length_) {
    next.truncate(static_cast<qsizetype>(max_length_));
  }
  edit_ = next;
  ++edit_rev_;
  caret_ = std::clamp(caret, 0, static_cast<int>(next.size()));
  anchor_ = caret_;
  update_display_properties();
  update();
  notify_input_method(Qt::ImSurroundingText | Qt::ImCursorPosition | Qt::ImAnchorPosition);

  const uint32_t id = id_;
  nv::qt::QtHost* host = host_;
  QtQuickTextInputComponent* owner = owner_;
  const auto alive = host->alive_token();
  const std::string utf8 = next.toStdString();
  (void)nv::text_input::dispatch_controlled_edit<NvQtQuickTextInputItem>(
      *this, control_, selection_, utf8, utf8_selection_from_utf16(utf8, anchor_, caret_),
      [&](std::string_view sent, const std::array<uint32_t, 6>& payload) {
        return host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_CHANGE, sent, 0u,
                                               payload);
      },
      [&]() -> ControlledAnswer<NvQtQuickTextInputItem> {
        if (!alive->load(std::memory_order_acquire) || host->is_paired()) return {};
        NvQtQuickTextInputItem* cur = find_quick_item(*owner, id);
        if (cur == nullptr) return {};
        return {cur, &cur->control_, &cur->selection_, cur->control_.app_value()};
      },
      [](NvQtQuickTextInputItem& dst, std::string_view value) {
        dst.edit_ = nv::qt::scene_string(value, dst.multiline_);
        ++dst.edit_rev_;
        dst.caret_ = std::min(dst.caret_, static_cast<int>(dst.edit_.size()));
        dst.anchor_ = dst.caret_;
        dst.update_display_properties();
        dst.update();
        notify_input_method(Qt::ImSurroundingText | Qt::ImCursorPosition | Qt::ImAnchorPosition);
      },
      [](NvQtQuickTextInputItem& dst) { return SelectionIo{dst}; });
  if (alive->load(std::memory_order_acquire)) {
    if (NvQtQuickTextInputItem* cur = find_quick_item(*owner, id); cur != nullptr && cur->listens_selection_rect_) {
      cur->emit_selection_rect(nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
    }
  }
}

void NvQtQuickTextInputItem::on_blur() {
  focused_ = false;
  const bool end_comp = std::exchange(composing_, false) || !preedit_.isEmpty();
  const bool flush_pending = std::exchange(pending_change_after_compose_, false);
  preedit_.clear();
  update();
  if (end_comp && !flush_pending) nv::text_input::replay_pending_selection(selection_, SelectionIo{*this});
  if (host_ == nullptr || owner_ == nullptr) return;
  const uint32_t id = id_;
  nv::qt::QtHost* host = host_;
  QtQuickTextInputComponent* owner = owner_;
  const auto alive = host->alive_token();
  if (end_comp) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (!alive->load(std::memory_order_acquire)) return;
  }
  if (flush_pending) {
    if (NvQtQuickTextInputItem* cur = find_quick_item(*owner, id)) {
      cur->apply_edit(cur->edit_, cur->caret_);
    }
  }
}

void NvQtQuickTextInputItem::keyPressEvent(QKeyEvent* event) {
  if (event == nullptr) return;
  if (disabled_) {
    event->accept();
    return;
  }
  QString text = edit_;
  const int len = static_cast<int>(text.size());
  const int caret = std::clamp(caret_, 0, len);
  const int anchor = std::clamp(anchor_, 0, len);
  const int sel_lo = std::min(anchor, caret);
  const int sel_hi = std::max(anchor, caret);
  int next_anchor = anchor, next_caret = caret;
  if (resolve_quick_nav_key(*event, text, anchor, caret, next_anchor, next_caret)) {
    set_user_selection(next_anchor, next_caret);
    event->accept();
    return;
  }
  if (read_only_) {
    event->accept();
    return;
  }
  switch (event->key()) {
    case Qt::Key_Backspace:
      if (sel_lo != sel_hi) {
        text.remove(sel_lo, sel_hi - sel_lo);
        apply_edit(text, sel_lo);
      } else if (caret > 0) {
        const int prev = step_utf16_left(text, caret);
        text.remove(prev, caret - prev);
        apply_edit(text, prev);
      }
      event->accept();
      return;
    case Qt::Key_Delete:
      if (sel_lo != sel_hi) {
        text.remove(sel_lo, sel_hi - sel_lo);
        apply_edit(text, sel_lo);
      } else if (caret < len) {
        const int next = step_utf16_right(text, caret);
        text.remove(caret, next - caret);
        apply_edit(text, caret);
      }
      event->accept();
      return;
    case Qt::Key_Return:
    case Qt::Key_Enter:
      if (multiline_) {
        if (sel_lo != sel_hi) text.remove(sel_lo, sel_hi - sel_lo);
        text.insert(sel_lo, QChar(u'\n'));
        apply_edit(text, sel_lo + 1);
      } else if (host_ != nullptr && owner_ != nullptr) {
        const uint32_t id = id_;
        nv::qt::QtHost* host = host_;
        QtQuickTextInputComponent* owner = owner_;
        const auto alive = host->alive_token();
        (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SUBMIT,
                                              text.toStdString());
        if (alive->load(std::memory_order_acquire)) {
          if (NvQtQuickTextInputItem* cur = find_quick_item(*owner, id);
              cur != nullptr && !cur->multiline_ && cur->blur_on_submit_ && (cur->focused_ || cur->hasActiveFocus())) {
            cur->setFocus(false);
          }
        }
      }
      event->accept();
      return;
    default: break;
  }
  const QString typed = nv::qt::scene_string(event->text().toStdString());
  if (typed.isEmpty()) {
    event->ignore();
    return;
  }
  if (sel_lo != sel_hi) text.remove(sel_lo, sel_hi - sel_lo);
  text.insert(sel_lo, typed);
  apply_edit(text, sel_lo + static_cast<int>(typed.size()));
  event->accept();
}

void NvQtQuickTextInputItem::inputMethodEvent(QInputMethodEvent* event) {
  if (event == nullptr || read_only_ || disabled_ || host_ == nullptr || owner_ == nullptr) return;
  const uint32_t id = id_;
  nv::qt::QtHost* host = host_;
  QtQuickTextInputComponent* owner = owner_;
  const auto alive = host->alive_token();
  const bool was_composing = composing_;
  const QString preedit = event->preeditString();
  const QString commit = nv::qt::scene_string(event->commitString().toStdString(), multiline_);
  const bool now_composing = !preedit.isEmpty();
  const int repl_start_rel = event->replacementStart();
  const int repl_len_raw = event->replacementLength();
  const bool commits = !commit.isEmpty() || repl_len_raw > 0;
  preedit_ = preedit;
  ++edit_rev_;
  composing_ = now_composing;
  if (!was_composing && now_composing) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_START, {});
    if (!alive->load(std::memory_order_acquire) || find_quick_item(*owner, id) == nullptr) return;
  }
  if (now_composing) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE,
                                          preedit.toStdString());
    if (!alive->load(std::memory_order_acquire) || find_quick_item(*owner, id) == nullptr) return;
  }
  if (was_composing && !now_composing) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END,
                                          commit.toStdString());
    if (!alive->load(std::memory_order_acquire) || find_quick_item(*owner, id) == nullptr) return;
  }
  NvQtQuickTextInputItem* cur = find_quick_item(*owner, id);
  if (cur == nullptr) return;
  if (commits) {
    QString text = cur->edit_;
    const int len = static_cast<int>(text.size());
    const int caret = std::clamp(cur->caret_, 0, len);
    const int repl_start = std::clamp(caret + repl_start_rel, 0, len);
    const int repl_len = std::clamp(repl_len_raw, 0, len - repl_start);
    if (repl_len > 0) text.remove(repl_start, repl_len);
    text.insert(repl_start, commit);
    if (cur->max_length_ > 0u && static_cast<uint32_t>(text.size()) > cur->max_length_) {
      text.truncate(static_cast<qsizetype>(cur->max_length_));
    }
    const int next_caret =
        std::clamp(repl_start + static_cast<int>(commit.size()), 0, static_cast<int>(text.size()));
    if (now_composing) {
      cur->edit_ = text;
      cur->caret_ = next_caret;
      cur->anchor_ = next_caret;
      cur->pending_change_after_compose_ = true;
      cur->update_display_properties();
      cur->update();
      notify_input_method(Qt::ImSurroundingText | Qt::ImCursorPosition | Qt::ImAnchorPosition);
      if (cur->listens_selection_rect_) {
        cur->emit_selection_rect(nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
      }
      return;
    }
    cur->pending_change_after_compose_ = false;
    cur->apply_edit(text, next_caret);
    return;
  }
  if (!now_composing && std::exchange(cur->pending_change_after_compose_, false)) {
    cur->apply_edit(cur->edit_, cur->caret_);
    return;
  }
  if (was_composing && !now_composing) {
    nv::text_input::replay_pending_selection(cur->selection_, SelectionIo{*cur});  // cancelled
  }
  cur->update();
  if (cur->listens_selection_rect_) {
    cur->emit_selection_rect(nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
  }
}

}  // namespace nv::text_input_qt
