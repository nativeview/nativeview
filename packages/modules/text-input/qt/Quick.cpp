// `nv.text_input` Qt Quick `NativeViewComponent` plugin (`QQuickPaintedItem`): mounting, scene
// sync, painting, and input-method queries. Editing and IME live in `QuickEdit.cpp`.
#include "CaretRect.hpp"
#include "QuickItem.hpp"

#include <nv/qt/quick_item.hpp>

#include <nv/text_input/hints.hpp>

#include <QFontMetricsF>
#include <QMetaObject>
#include <QPainter>
#include <QPointer>

#include <algorithm>
#include <memory>
#include <unordered_map>

namespace nv::text_input_qt {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::qt::QtTextStyle;
using nv::text_input::TextInputSnapshot;

NvQtQuickTextInputItem::NvQtQuickTextInputItem(QtQuickTextInputComponent* owner, QtHost* host, uint32_t id,
                                               QQuickItem* parent)
    : QQuickPaintedItem(parent), owner_(owner), host_(host), id_(id) {
  setAcceptedMouseButtons(Qt::NoButton);  // parent `NvQtQuickItem` owns unified picking & hit-testing
  setFlag(ItemAcceptsInputMethod, true);
  setOpaquePainting(false);
  setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id_));
  update_display_properties();
}

void NvQtQuickTextInputItem::sync_from_snapshot(const TextInputSnapshot& snap, const QtTextStyle& style,
                                                const QRectF& content_box, bool disabled,
                                                const nv::text_input::DecodedTextInputSpans* decoded_spans,
                                                QQuickItem* root_item) {
  root_item_ = root_item;
  bool dirty = false;
  const bool next_multiline = snap.effective_multiline();
  const bool next_secure = snap.effective_secure();
  const uint8_t next_mode = snap.effective_mode();
  const bool hints_changed =
      multiline_ != next_multiline || secure_ != next_secure || effective_mode_ != next_mode;
  const bool im_enabled_changed = (read_only_ || disabled_) != (snap.read_only || disabled);
  const QString next_placeholder = nv::qt::scene_string(snap.placeholder);
  if (hints_changed || read_only_ != snap.read_only || max_length_ != snap.max_length ||
      placeholder_ != next_placeholder || !(style_ == style) || content_box_ != content_box ||
      disabled_ != disabled) {
    multiline_ = next_multiline;
    secure_ = next_secure;
    effective_mode_ = next_mode;
    read_only_ = snap.read_only;
    max_length_ = snap.max_length;
    placeholder_ = next_placeholder;
    style_ = style;
    content_box_ = content_box;
    disabled_ = disabled;
    ++layout_rev_;
    dirty = true;
  }
  listens_selection_change_ = snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  blur_on_submit_ = snap.blur_on_submit;
  const bool wants_rect = snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_RECT);
  if (!wants_rect && listens_selection_rect_) {
    selection_rect_.on_unsubscribed();
    live_rect_cache_valid_ = false;
  }
  listens_selection_rect_ = wants_rect;
  const bool composing = composing_ || !preedit_.isEmpty();
  bool written = false;
  if (!composing &&
      control_.app_published_with_gen_lazy(snap.value, snap.value_gen, [&] { return edit_.toStdString(); })) {
    const auto write = control_.host_write();
    edit_ = nv::qt::scene_string(snap.value, multiline_);
    caret_ = static_cast<int>(edit_.size());
    anchor_ = caret_;
    ++edit_rev_;
    dirty = true;
    written = true;
  }
  nv::text_input::sync_controlled_selection(
      selection_, nv::text_input::SelectionRequest{snap.selection_gen, {snap.selection_start, snap.selection_end}},
      composing, written, SelectionIo{*this});
  if (snap.spans_res != 0u || spans_.active) {
    const std::string displayed = edit_.toStdString();
    const bool use_raw_crlf = multiline_ && nv::text_input::equals_crlf_normalized(snap.value, displayed);
    const std::string_view source =
        use_raw_crlf ? std::string_view(snap.value) : std::string_view(displayed);
    if (sync_qt_spans(secure_, snap.spans_res, decoded_spans, source, style_.font, spans_, use_raw_crlf)) {
      ++layout_rev_;
      dirty = true;
    }
  }
  if (dirty) {
    update_display_properties();
    update();
  }
  if ((hints_changed || im_enabled_changed) && (focused_ || hasActiveFocus())) {
    Qt::InputMethodQueries queries;
    if (hints_changed) queries |= Qt::ImHints;
    if (im_enabled_changed) queries |= Qt::ImEnabled;
    notify_input_method(queries);
  }
  current_rect_query_gen_ = snap.rect_query_gen;
  const bool run_query = selection_rect_.has_pending_query(snap.rect_query_gen);
  const bool run_live = wants_rect && (focused_ || hasActiveFocus());
  if (run_query || run_live) {
    const uint32_t qs = snap.rect_query_start, qe = snap.rect_query_end, qg = snap.rect_query_gen;
    const QPointer<NvQtQuickTextInputItem> guard(this);
    QMetaObject::invokeMethod(this, [guard, run_query, run_live, qs, qe, qg] {
      if (guard.isNull()) return;
      if (run_query) guard->emit_selection_rect(qs, qe, qg);
      if (!guard.isNull() && run_live) {
        guard->emit_selection_rect(nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
      }
    }, Qt::QueuedConnection);
  }
}

void NvQtQuickTextInputItem::on_focus() {
  focused_ = true;
  if (listens_selection_rect_) {
    const QPointer<NvQtQuickTextInputItem> guard(this);
    QMetaObject::invokeMethod(this, [guard] {
      if (!guard.isNull() && guard->listens_selection_rect_) {
        guard->emit_selection_rect(nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
      }
    }, Qt::QueuedConnection);
  }
  if (selection_.last_selection_gen() == 0u) {
    caret_ = static_cast<int>(edit_.size());
    anchor_ = caret_;
  } else {
    const int len = static_cast<int>(edit_.size());
    caret_ = std::clamp(caret_, 0, len);
    anchor_ = std::clamp(anchor_, 0, len);
  }
  update();
}

void NvQtQuickTextInputItem::paint(QPainter* p) {
  if (p == nullptr) return;
  paint_count_.fetch_add(1u, std::memory_order_relaxed);
  const QRectF content = content_box_.isValid() && !content_box_.isEmpty() ? content_box_ : boundingRect();
  QtTextStyle style = style_;
  style.wrap = multiline_ ? host::TextWrap::BreakWord : host::TextWrap::None;
  style.max_lines = multiline_ ? 0 : 1;
  const int caret = std::clamp(caret_, 0, static_cast<int>(edit_.size()));
  const int anchor = std::clamp(anchor_, 0, static_cast<int>(edit_.size()));
  static const QList<QTextLayout::FormatRange> kEmptySpans;
  const auto& active_spans = (!secure_ && spans_.active) ? spans_.formats : kEmptySpans;

  QTextLayout tl;
  QString shown;
  int pre_len = 0;
  build_qt_quick_text_layout(tl, edit_, preedit_, style, content, multiline_, secure_, caret, active_spans, true,
                             shown, pre_len);
  const qreal scroll_x = compute_qt_quick_scroll_x(tl, caret + pre_len, content, multiline_);
  const QPointF draw_origin(content.left() - scroll_x, content.top());

  p->save();
  p->setClipRect(content);
  if (shown.isEmpty() && !placeholder_.isEmpty()) {
    QtTextStyle dim = style;
    dim.color.setAlphaF(style.color.alphaF() * 0.5f);
    (void)nv::qt::layout_text(placeholder_, dim, content.width(), p, content.topLeft());
  } else {
    if (focused_ && anchor != caret && pre_len == 0) {
      const int lo = std::min(anchor, caret), hi = std::max(anchor, caret);
      QColor sel_bg = style.color;
      sel_bg.setAlphaF(std::max(0.15f, style.color.alphaF() * 0.25f));
      for (int i = 0; i < tl.lineCount(); ++i) {
        const QTextLine ln = tl.lineAt(i);
        const int a = std::max(lo, ln.textStart()), b = std::min(hi, ln.textStart() + ln.textLength());
        if (a >= b) continue;
        float min_x = std::numeric_limits<float>::infinity(), max_x = -std::numeric_limits<float>::infinity();
        union_qtextline_range_x(tl, ln, a, b, static_cast<float>(draw_origin.x()), min_x, max_x);
        if (std::isfinite(min_x) && max_x > min_x) {
          p->fillRect(QRectF(min_x, draw_origin.y() + ln.y(), max_x - min_x, ln.height()), sel_bg);
        }
      }
    }
    p->setPen(style.color);
    tl.draw(p, draw_origin);
  }
  const qreal fallback_h = std::max<qreal>(1.0, QFontMetricsF(style.font).height());
  if (pre_len > 0) {
    for (int i = 0; i < tl.lineCount(); ++i) {
      const QTextLine ln = tl.lineAt(i);
      const int a = std::max(caret, ln.textStart()), b = std::min(caret + pre_len, ln.textStart() + ln.textLength());
      if (a >= b) continue;
      float min_x = std::numeric_limits<float>::infinity(), max_x = -std::numeric_limits<float>::infinity();
      union_qtextline_range_x(tl, ln, a, b, static_cast<float>(draw_origin.x()), min_x, max_x);
      if (std::isfinite(min_x) && max_x > min_x) {
        p->fillRect(QRectF(min_x, draw_origin.y() + ln.y() + ln.height() - 1.0, max_x - min_x, 1.0), style.color);
      }
    }
  }
  if (focused_ && !read_only_) {
    const int cpos = caret + pre_len;
    const QTextLine ln = tl.lineCount() > 0 ? tl.lineForTextPosition(cpos) : QTextLine();
    const qreal cx = draw_origin.x() + (ln.isValid() ? ln.cursorToX(cpos) : 0.0);
    const qreal cy = draw_origin.y() + (ln.isValid() ? ln.y() : 0.0);
    const qreal ch = ln.isValid() ? std::max<qreal>(1.0, ln.height()) : fallback_h;
    p->fillRect(QRectF(std::clamp(cx, content.left(), std::max(content.left(), content.right() - 1.0)), cy, 1.0, ch),
                style.color);
  }
  p->restore();
}

QVariant NvQtQuickTextInputItem::inputMethodQuery(Qt::InputMethodQuery query) const {
  switch (query) {
    case Qt::ImEnabled: return !read_only_ && !disabled_;
    case Qt::ImSurroundingText: return QVariant(edit_);
    case Qt::ImCursorPosition: return QVariant(caret_);
    case Qt::ImAnchorPosition: return QVariant(anchor_);
    case Qt::ImHints:
      return static_cast<int>(resolve_input_method_hints(secure_, multiline_, effective_mode_));
    case Qt::ImCursorRectangle: {
      const QRectF content = content_box_.isValid() && !content_box_.isEmpty() ? content_box_ : boundingRect();
      const int caret = std::clamp(caret_, 0, static_cast<int>(edit_.size()));
      static const QList<QTextLayout::FormatRange> kEmptySpans;
      const auto& active_spans = (!secure_ && spans_.active) ? spans_.formats : kEmptySpans;
      QTextLayout tl;
      QString shown;
      int pre_len = 0;
      build_qt_quick_text_layout(tl, edit_, preedit_, style_, content, multiline_, secure_, caret, active_spans, true,
                                 shown, pre_len);
      const int cpos = caret + pre_len;
      const qreal scroll_x = compute_qt_quick_scroll_x(tl, cpos, content, multiline_);
      const QPointF at = position() + content.topLeft() - QPointF(scroll_x, 0.0);
      const QTextLine ln = tl.lineCount() > 0 ? tl.lineForTextPosition(cpos) : QTextLine();
      const qreal cx = at.x() + (ln.isValid() ? ln.cursorToX(cpos) : 0.0);
      const qreal cy = at.y() + (ln.isValid() ? ln.y() : 0.0);
      const qreal ch = ln.isValid() ? std::max<qreal>(1.0, ln.height()) : std::max<qreal>(1.0, QFontMetricsF(style_.font).height());
      return QRectF(cx, cy, 1.0, ch);
    }
    default: return QQuickPaintedItem::inputMethodQuery(query);
  }
}

class QtQuickTextInputComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickTextInputComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TEXT_INPUT_KEY; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::text_input::text_input_subtag(scene, index);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    spans_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                               full);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickTextInputItem(this, ctx.host, it.id, ctx.root_item);
      items_[it.id] = item;
      by_item_[item] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) forget(id);
    TextInputSnapshot snap;
    for (const auto& it : items) {
      NvQtQuickTextInputItem* item = find_by_id(it.id);
      if (item == nullptr) continue;
      item->set_host(ctx.host);
      if (!nv::text_input::read_text_input_snapshot(scene, table, it.index, snap)) continue;
      const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, it.index);
      const host::NodeData node = host::read_node(scene, tables, it.index, ts);
      const QtTextStyle style = nv::qt::text_style(ts);
      const QRectF content(node.content.x, node.content.y, node.content.width, node.content.height);
      item->sync_from_snapshot(snap, style, content, node.interaction.disabled, spans_cache_.find(it.id), ctx.root_item);

      if (ctx.host != nullptr) {
        const QString placeholder = nv::qt::scene_string(snap.placeholder);
        const bool has_explicit_role = node.a11y.present && node.a11y.role.has_value();
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!has_explicit_role) s.role = QAccessible::EditableText;
          s.placeholder = placeholder;
          if (s.label.isEmpty()) s.label = placeholder;
          s.focusable = true;
          s.secure = snap.effective_secure();
          s.multiline = snap.effective_multiline();
          s.read_only = snap.read_only;
          s.search = snap.is_search() || s.search;
        });
      }
    }
  }

  void move(QtQuickSyncContext&, QQuickItem*& handle, const host::NodeGeometry& node) override {
    if (auto* item = find_by_item(handle)) {
      item->set_content_box(QRectF(node.content.x, node.content.y, node.content.width, node.content.height));
    }
  }

  void unmount_batch(QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) forget(it.id);
  }

  bool focus(QtQuickSyncContext&, QQuickItem*& handle) override {
    if (auto* item = find_by_item(handle)) {
      item->on_focus();
      return true;
    }
    return false;
  }

  void blur(QtQuickSyncContext&, QQuickItem*& handle) override {
    if (auto* item = find_by_item(handle)) item->on_blur();
  }

  [[nodiscard]] bool captures_text_keys(QQuickItem* const& handle) const noexcept override { return handle != nullptr; }

  [[nodiscard]] bool is_composing(QQuickItem* const& handle) const noexcept override {
    const auto* item = find_by_item(handle);
    return item != nullptr && item->is_composing();
  }

  void clear() noexcept override {
    for (auto& [id, item] : items_) {
      if (item != nullptr) item->detach();
    }
    spans_cache_.clear();
    by_item_.clear();
    items_.clear();
  }

  [[nodiscard]] NvQtQuickTextInputItem* find_by_id(uint32_t id) const noexcept {
    const auto it = items_.find(id);
    return it != items_.end() ? it->second : nullptr;
  }

 private:
  [[nodiscard]] NvQtQuickTextInputItem* find_by_item(const QQuickItem* h) const noexcept {
    if (h == nullptr) return nullptr;
    const auto it = by_item_.find(const_cast<QQuickItem*>(h));
    return it != by_item_.end() ? it->second : nullptr;
  }

  void forget(uint32_t id) noexcept {
    spans_cache_.erase(id);
    const auto it = items_.find(id);
    if (it == items_.end()) return;
    if (it->second != nullptr) {
      by_item_.erase(it->second);
      it->second->detach();
    }
    items_.erase(it);
  }

  nv::text_input::TextInputSpansCache spans_cache_;
  std::unordered_map<uint32_t, NvQtQuickTextInputItem*> items_;
  std::unordered_map<QQuickItem*, NvQtQuickTextInputItem*> by_item_;
};

NvQtQuickTextInputItem* find_quick_item(const QtQuickTextInputComponent& owner, uint32_t node_id) noexcept {
  return owner.find_by_id(node_id);
}

std::unique_ptr<QtQuickNativeViewComponent> make_quick_text_input_component() {
  return std::make_unique<QtQuickTextInputComponent>();
}

uint64_t quick_paint_count_for_node(const nv::qt::NvQtQuickItem& item, uint32_t node_id) noexcept {
  for (QQuickItem* child : item.childItems()) {
    if (const auto* ti = dynamic_cast<const NvQtQuickTextInputItem*>(child); ti != nullptr && ti->node_id() == node_id) {
      return ti->paint_count();
    }
  }
  return 0u;
}

}  // namespace nv::text_input_qt
