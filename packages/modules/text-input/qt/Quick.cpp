// `nv.text_input` Qt Quick `NativeViewComponent` plugin (`QQuickPaintedItem`).
#include <nv/text_input/qt/component.hpp>
#include <nv/text_input/qt/spans.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>

#include <nv/text_input/controlled.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/hints.hpp>
#include <nv/text_input/state.hpp>

#include <QFontMetricsF>
#include <QGuiApplication>
#include <QInputMethod>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QPainter>
#include <QQuickPaintedItem>
#include <QString>

#include <algorithm>
#include <atomic>
#include <memory>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace nv::text_input_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::qt::QtTextStyle;
using nv::text_input::ControlledAnswer;
using nv::text_input::ControlledText;
using nv::text_input::TextInputSnapshot;

class QtQuickTextInputComponent;

class NvQtQuickTextInputItem final : public QQuickPaintedItem {
 public:
  NvQtQuickTextInputItem(QtQuickTextInputComponent* owner, QtHost* host, uint32_t id, QQuickItem* parent = nullptr)
      : QQuickPaintedItem(parent), owner_(owner), host_(host), id_(id) {
    setAcceptedMouseButtons(Qt::NoButton);  // parent `NvQtQuickItem` owns unified picking & hit-testing
    setFlag(ItemAcceptsInputMethod, true);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id_));
    update_display_properties();
  }

  void detach() noexcept {
    owner_ = nullptr;
    host_ = nullptr;
  }

  void set_host(QtHost* host) noexcept { host_ = host; }
  [[nodiscard]] uint32_t node_id() const noexcept { return id_; }
  [[nodiscard]] bool is_composing() const noexcept { return composing_; }
  [[nodiscard]] uint64_t paint_count() const noexcept { return paint_count_.load(std::memory_order_relaxed); }

  void sync_from_snapshot(const TextInputSnapshot& snap, const QtTextStyle& style, const QRectF& content_box,
                          bool disabled, const nv::text_input::DecodedTextInputSpans* decoded_spans) {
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
      dirty = true;
    }
    if (!composing_ && preedit_.isEmpty()) {
      if (control_.app_published_with_gen_lazy(snap.value, snap.value_gen, [&] { return edit_.toStdString(); })) {
        const auto write = control_.host_write();
        edit_ = nv::qt::scene_string(snap.value, multiline_);
        caret_ = static_cast<int>(edit_.size());
        dirty = true;
      }
    }
    if (snap.spans_res != 0u || spans_.active) {
      const std::string displayed = edit_.toStdString();
      const bool use_raw_crlf = multiline_ && nv::text_input::equals_crlf_normalized(snap.value, displayed);
      const std::string_view source =
          use_raw_crlf ? std::string_view(snap.value) : std::string_view(displayed);
      if (sync_qt_spans(secure_, snap.spans_res, decoded_spans, source, style_.font, spans_, use_raw_crlf)) {
        dirty = true;
      }
    }
    if (dirty) {
      update_display_properties();
      update();
    }
    if ((hints_changed || im_enabled_changed) && (focused_ || hasActiveFocus())) {
      if (QInputMethod* im = QGuiApplication::inputMethod()) {
        Qt::InputMethodQueries queries;
        if (hints_changed) queries |= Qt::ImHints;
        if (im_enabled_changed) queries |= Qt::ImEnabled;
        im->update(queries);
      }
    }
  }

  void set_content_box(const QRectF& content_box) {
    if (content_box_ != content_box) {
      content_box_ = content_box;
      update();
    }
  }

  void on_focus() {
    focused_ = true;
    caret_ = static_cast<int>(edit_.size());
    update();
  }

  void on_blur();

  void paint(QPainter* p) override {
    if (p == nullptr) return;
    paint_count_.fetch_add(1u, std::memory_order_relaxed);
    const QRectF content = content_box_.isValid() && !content_box_.isEmpty() ? content_box_ : boundingRect();
    QtTextStyle style = style_;
    style.wrap = multiline_ ? host::TextWrap::BreakWord : host::TextWrap::None;
    style.max_lines = multiline_ ? 0 : 1;
    const QString shown = secure_ ? QString(edit_.size(), QChar(0x2022)) : edit_;
    const int caret = std::clamp(caret_, 0, static_cast<int>(shown.size()));
    QString text = shown;
    text.insert(caret, preedit_);
    p->save();
    p->setClipRect(content);
    if (text.isEmpty() && !placeholder_.isEmpty()) {
      QtTextStyle dim = style;
      dim.color.setAlphaF(style.color.alphaF() * 0.5f);
      (void)nv::qt::layout_text(placeholder_, dim, content.width(), p, content.topLeft());
    } else if (!secure_ && spans_.active && !spans_.formats.isEmpty()) {
      QString layout_str = text;
      if (multiline_) layout_str.replace(QChar(u'\n'), QChar::LineSeparator);
      const QList<QTextLayout::FormatRange> formats =
          preedit_.isEmpty() ? spans_.formats
                             : shift_format_ranges_for_preedit(spans_.formats, caret, static_cast<int>(preedit_.size()));
      (void)layout_cache_.paint(layout_str, style, content.width(), p, content.topLeft(), formats);
    } else {
      (void)nv::qt::layout_text(text, style, content.width(), p, content.topLeft());
    }
    const QFontMetricsF fm(style.font);
    const qreal line = fm.height();
    if (!preedit_.isEmpty()) {
      const qreal x0 = content.left() + fm.horizontalAdvance(shown.left(caret));
      p->fillRect(QRectF(x0, content.top() + line - 1.0, fm.horizontalAdvance(preedit_), 1.0), style.color);
    }
    if (focused_ && !read_only_) {
      const qreal x = content.left() + fm.horizontalAdvance(text.left(caret + static_cast<int>(preedit_.size())));
      p->fillRect(QRectF(std::min(x, content.right() - 1.0), content.top(), 1.0, line), style.color);
    }
    p->restore();
  }

  [[nodiscard]] QVariant inputMethodQuery(Qt::InputMethodQuery query) const override {
    switch (query) {
      case Qt::ImEnabled: return !read_only_ && !disabled_;
      case Qt::ImSurroundingText: return QVariant(edit_);
      case Qt::ImCursorPosition:
      case Qt::ImAnchorPosition: return QVariant(caret_);
      case Qt::ImHints:
        return static_cast<int>(resolve_input_method_hints(secure_, multiline_, effective_mode_));
      case Qt::ImCursorRectangle: {
        const QFontMetricsF fm(style_.font);
        const QPointF at = position() + content_box_.topLeft();
        return QRectF(at.x() + fm.horizontalAdvance(edit_.left(caret_)), at.y(), 1.0, fm.height());
      }
      default: return QQuickPaintedItem::inputMethodQuery(query);
    }
  }

 protected:
  void keyPressEvent(QKeyEvent* event) override;
  void inputMethodEvent(QInputMethodEvent* event) override;

 private:
  void update_display_properties() {
    setProperty("nvDisplayText", edit_);
    setProperty("nvAccessibleValue", secure_ ? QString(edit_.size(), QChar(0x2022)) : edit_);
  }

  void apply_edit(const QString& text, int caret);

  QtQuickTextInputComponent* owner_;
  QtHost* host_;
  uint32_t id_;
  bool multiline_ = false;
  uint8_t effective_mode_ = NV_INPUT_MODE_TEXT;
  bool secure_ = false;
  bool read_only_ = false;
  bool disabled_ = false;
  bool focused_ = false;
  uint32_t max_length_ = 0u;
  QString placeholder_;
  QString edit_;
  int caret_ = 0;
  QString preedit_;
  bool composing_ = false;
  bool pending_change_after_compose_ = false;
  QtTextStyle style_;
  QRectF content_box_;
  AppliedQtSpans spans_;
  nv::qt::TextLayoutCache layout_cache_;
  ControlledText control_;
  std::atomic<uint64_t> paint_count_{0u};

  friend class QtQuickTextInputComponent;
};

class QtQuickTextInputComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickTextInputComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TEXT_INPUT_KEY; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::text_input::text_input_subtag(scene, index, false);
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
      item->sync_from_snapshot(snap, style, content, node.interaction.disabled, spans_cache_.find(it.id));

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

void NvQtQuickTextInputItem::apply_edit(const QString& text, int caret) {
  if (host_ == nullptr || owner_ == nullptr) return;
  QString next = text;
  if (max_length_ > 0u && static_cast<uint32_t>(next.size()) > max_length_) {
    next.truncate(static_cast<qsizetype>(max_length_));
  }
  edit_ = next;
  caret_ = std::clamp(caret, 0, static_cast<int>(next.size()));
  update_display_properties();
  update();
  QGuiApplication::inputMethod()->update(Qt::ImSurroundingText | Qt::ImCursorPosition);

  const uint32_t id = id_;
  QtHost* host = host_;
  QtQuickTextInputComponent* owner = owner_;
  const auto alive = host->alive_token();
  const std::string utf8 = next.toStdString();
  (void)nv::text_input::dispatch_controlled_edit<NvQtQuickTextInputItem>(
      control_, utf8,
      [&](std::string_view sent) {
        return host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_CHANGE, sent);
      },
      [&]() -> ControlledAnswer<NvQtQuickTextInputItem> {
        if (!alive->load(std::memory_order_acquire) || host->is_paired()) return {};
        NvQtQuickTextInputItem* cur = owner->find_by_id(id);
        if (cur == nullptr) return {};
        return {cur, &cur->control_, cur->control_.app_value()};
      },
      [](NvQtQuickTextInputItem& dst, std::string_view value) {
        dst.edit_ = nv::qt::scene_string(value, dst.multiline_);
        dst.caret_ = std::min(dst.caret_, static_cast<int>(dst.edit_.size()));
        dst.update_display_properties();
        dst.update();
        QGuiApplication::inputMethod()->update(Qt::ImSurroundingText | Qt::ImCursorPosition);
      });
}

void NvQtQuickTextInputItem::on_blur() {
  focused_ = false;
  const bool end_comp = std::exchange(composing_, false) || !preedit_.isEmpty();
  const bool flush_pending = std::exchange(pending_change_after_compose_, false);
  preedit_.clear();
  update();
  if (host_ == nullptr || owner_ == nullptr) return;
  const uint32_t id = id_;
  QtHost* host = host_;
  QtQuickTextInputComponent* owner = owner_;
  const auto alive = host->alive_token();
  if (end_comp) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (!alive->load(std::memory_order_acquire)) return;
  }
  if (flush_pending) {
    if (NvQtQuickTextInputItem* cur = owner->find_by_id(id)) {
      cur->apply_edit(cur->edit_, cur->caret_);
    }
  }
}

void NvQtQuickTextInputItem::keyPressEvent(QKeyEvent* event) {
  if (event == nullptr) return;
  if (read_only_ || disabled_) {
    event->accept();
    return;
  }
  QString text = edit_;
  const int caret = std::clamp(caret_, 0, static_cast<int>(text.size()));
  switch (event->key()) {
    case Qt::Key_Left:
      caret_ = std::max(0, caret - 1);
      update();
      event->accept();
      return;
    case Qt::Key_Right:
      caret_ = std::min(static_cast<int>(text.size()), caret + 1);
      update();
      event->accept();
      return;
    case Qt::Key_Home:
      caret_ = 0;
      update();
      event->accept();
      return;
    case Qt::Key_End:
      caret_ = static_cast<int>(text.size());
      update();
      event->accept();
      return;
    case Qt::Key_Backspace:
      if (caret > 0) {
        text.remove(caret - 1, 1);
        apply_edit(text, caret - 1);
      }
      event->accept();
      return;
    case Qt::Key_Delete:
      if (caret < text.size()) {
        text.remove(caret, 1);
        apply_edit(text, caret);
      }
      event->accept();
      return;
    case Qt::Key_Return:
    case Qt::Key_Enter:
      if (multiline_) {
        text.insert(caret, QChar(u'\n'));
        apply_edit(text, caret + 1);
      } else if (host_ != nullptr) {
        (void)host_->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id_, NV_TEXT_INPUT_EVENT_SUBMIT,
                                               text.toStdString());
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
  text.insert(caret, typed);
  apply_edit(text, caret + static_cast<int>(typed.size()));
  event->accept();
}

void NvQtQuickTextInputItem::inputMethodEvent(QInputMethodEvent* event) {
  if (event == nullptr || read_only_ || disabled_ || host_ == nullptr || owner_ == nullptr) return;
  const uint32_t id = id_;
  QtHost* host = host_;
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
  composing_ = now_composing;
  if (!was_composing && now_composing) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_START, {});
    if (!alive->load(std::memory_order_acquire) || owner->find_by_id(id) == nullptr) return;
  }
  if (now_composing) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE,
                                          preedit.toStdString());
    if (!alive->load(std::memory_order_acquire) || owner->find_by_id(id) == nullptr) return;
  }
  if (was_composing && !now_composing) {
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END,
                                          commit.toStdString());
    if (!alive->load(std::memory_order_acquire) || owner->find_by_id(id) == nullptr) return;
  }
  NvQtQuickTextInputItem* cur = owner->find_by_id(id);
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
      cur->pending_change_after_compose_ = true;
      cur->update_display_properties();
      cur->update();
      QGuiApplication::inputMethod()->update(Qt::ImSurroundingText | Qt::ImCursorPosition);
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
  cur->update();
}

}  // namespace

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
