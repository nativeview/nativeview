// `nv.text_input` Qt Widgets `NativeViewComponent` plugin (`QLineEdit` / `QPlainTextEdit`).
#include <nv/text_input/qt/component.hpp>
#include <nv/text_input/qt/spans.hpp>
#include "CaretRect.hpp"
#include "Selection.hpp"
#include "WidgetStyle.hpp"

#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>

#include <nv/text_input/controlled.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/hints.hpp>
#include <nv/text_input/state.hpp>

#include <QEnterEvent>
#include <QFocusEvent>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QLineEdit>
#include <QMetaObject>
#include <QPalette>
#include <QPlainTextEdit>
#include <QPointer>
#include <QScrollBar>
#include <QString>

#include <algorithm>
#include <array>
#include <atomic>
#include <memory>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace nv::text_input_qt {

namespace {

using nv::qt::BoxVisual;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtTextStyle;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::text_input::ControlledAnswer;
using nv::text_input::ControlledSelection;
using nv::text_input::ControlledText;
using nv::text_input::SelectionRequest;
using nv::text_input::TextInputSnapshot;

class QtWidgetTextInputComponent;

[[nodiscard]] constexpr int norm_pre_key(int k) noexcept { return k == Qt::Key_Backtab ? Qt::Key_Tab : k; }

struct WidgetField {
  QtWidgetTextInputComponent* owner = nullptr;
  QtHost* host = nullptr;
  QWidget* root_widget = nullptr;
  uint32_t id = 0u;
  QWidget* widget = nullptr;
  QLineEdit* line = nullptr;
  QPlainTextEdit* text_edit = nullptr;
  NvTextInputSpanHighlighter* highlighter = nullptr;
  bool multiline = false;
  bool secure = false;
  bool blur_on_submit = false;
  bool listens_selection_change = false;
  bool listens_selection_rect = false;
  uint32_t spans_res = 0u;
  AppliedQtSpans spans;
  uint32_t max_length = 0u;
  BoxVisual visual;
  QColor text_color{Qt::black};
  NvLayoutRect last_rect{};
  NvLayoutRect last_content{};
  bool style_synced = false;
  ControlledText control;
  ControlledSelection selection;
  nv::text_input::ControlledSelectionRect selection_rect;
  uint32_t current_rect_query_gen = 0u;
  // The text of the last reported edit or host write.
  std::string reported_text;
  bool composing = false;
  bool in_ime = false;
  bool pending_change_after_compose = false;
};

std::string read_field_text(const WidgetField& f) {
  const QString text = f.line != nullptr ? f.line->text() : f.text_edit->toPlainText();
  return text.toStdString();
}

void write_field_text(WidgetField& f, std::string_view text) {
  const auto write = f.control.host_write();
  if (f.line != nullptr) f.line->setText(nv::qt::scene_string(text));
  else if (f.text_edit != nullptr) f.text_edit->setPlainText(nv::qt::scene_string(text, true));
  f.reported_text = read_field_text(f);
}
nv::text_input::TextSelection read_field_selection(const WidgetField& f, std::string_view displayed_utf8) {
  if (f.line != nullptr) return read_line_edit_selection(*f.line, displayed_utf8);
  return f.text_edit != nullptr ? read_plain_edit_selection(*f.text_edit, displayed_utf8) : nv::text_input::TextSelection{};
}
void write_field_selection(WidgetField& f, std::string_view displayed_utf8, nv::text_input::TextSelection clamped) {
  const auto write = f.control.host_write();
  if (f.line != nullptr) write_line_edit_selection(*f.line, displayed_utf8, clamped);
  else if (f.text_edit != nullptr) write_plain_edit_selection(*f.text_edit, displayed_utf8, clamped);
}
struct WidgetSelectionIo {
  WidgetField& f;
  [[nodiscard]] std::string text() const { return read_field_text(f); }
  [[nodiscard]] nv::text_input::TextSelection read(std::string_view d) const { return read_field_selection(f, d); }
  void write(std::string_view d, nv::text_input::TextSelection c) const { write_field_selection(f, d, c); }
};

template <class Base>
class NvTextInputWidgetBase : public Base {
 public:
  explicit NvTextInputWidgetBase(WidgetField* field, QWidget* parent = nullptr) : Base(parent), field_(field) {}
  void detach() noexcept { field_ = nullptr; }

 protected:
  bool event(QEvent* ev) override;
  void inputMethodEvent(QInputMethodEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void focusInEvent(QFocusEvent* event) override;
  void focusOutEvent(QFocusEvent* event) override;
  void enterEvent(QEnterEvent* event) override;
  void leaveEvent(QEvent* event) override;

  WidgetField* field_;
  uint8_t pre_key_state_ = 0u;  // 0: none, 1: forwarded (not prevented), 2: prevented
  int pre_key_code_ = 0;
  Qt::KeyboardModifiers pre_key_mods_{};
};

class NvTextInputLineEdit final : public NvTextInputWidgetBase<QLineEdit> {
 public:
  explicit NvTextInputLineEdit(WidgetField* field, QWidget* parent = nullptr);

 protected:
  void paintEvent(QPaintEvent* event) override;
};

class NvTextInputPlainEdit final : public NvTextInputWidgetBase<QPlainTextEdit> {
 public:
  explicit NvTextInputPlainEdit(WidgetField* field, QWidget* parent = nullptr);
};

class QtWidgetTextInputComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetTextInputComponent() override { comp_alive_->store(false, std::memory_order_release); clear(); }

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

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      const bool multiline = (host::tag_subtag(it.tag) & 1u) != 0u;
      auto field = std::make_unique<WidgetField>();
      field->owner = this; field->host = ctx.host; field->id = it.id; field->multiline = multiline;
      if (multiline) { field->text_edit = new NvTextInputPlainEdit(field.get(), nullptr); field->widget = field->text_edit; }
      else { field->line = new NvTextInputLineEdit(field.get(), nullptr); field->widget = field->line; }
      QWidget* w = field->widget;
      by_widget_[w] = field.get();
      fields_[it.id] = std::move(field);
      *it.handle = w;
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_field(id);
    TextInputSnapshot snap;
    for (const auto& it : items) {
      WidgetField* f = find_by_id(it.id);
      if (f == nullptr) continue;
      f->host = ctx.host;
      if (!nv::text_input::read_text_input_snapshot(scene, table, it.index, snap)) continue;

      const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, it.index);
      const host::NodeData node = host::read_node(scene, tables, it.index, ts);
      const QtTextStyle style = nv::qt::text_style(ts);
      const BoxVisual next_visual = nv::qt::box_visual(node, {});
      const bool color_changed = !f->style_synced || f->text_color != style.color;
      const bool sheet_changed = color_changed || !(f->visual == next_visual) ||
                                 !same_rect(f->last_rect, node.rect) || !same_rect(f->last_content, node.content);
      f->visual = next_visual; f->text_color = style.color; f->last_rect = node.rect; f->last_content = node.content;
      f->style_synced = true; f->max_length = snap.max_length;
      if (sheet_changed) {
        const QString css = input_style_sheet(f->visual, node, f->text_color);
        if (f->widget->styleSheet() != css) f->widget->setStyleSheet(css);
      }
      QColor ph_col = style.color;
      if (snap.placeholder_color_rgba.has_value()) {
        const uint32_t c = *snap.placeholder_color_rgba;
        ph_col = QColor(c & 0xFFu, (c >> 8u) & 0xFFu, (c >> 16u) & 0xFFu, (c >> 24u) & 0xFFu);
      } else ph_col.setAlpha(style.color.alpha() / 2);
      if (QPalette pal = f->widget->palette(); color_changed || pal.color(QPalette::PlaceholderText) != ph_col) {
        pal.setColor(QPalette::PlaceholderText, ph_col);
        f->widget->setPalette(pal);
      }
      if (f->widget->font() != style.font) f->widget->setFont(style.font);

      const QString placeholder = nv::qt::scene_string(snap.placeholder);
      const bool secure = snap.effective_secure();
      f->secure = secure;
      f->blur_on_submit = snap.blur_on_submit;
      f->listens_selection_change = snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
      f->spans_res = snap.spans_res;
      const Qt::InputMethodHints im_hints =
          resolve_input_method_hints(secure, snap.effective_multiline(), snap.effective_mode());
      if (f->widget->inputMethodHints() != im_hints) f->widget->setInputMethodHints(im_hints);
      if (f->line != nullptr) {
        QLineEdit& e = *f->line;
        if (e.placeholderText() != placeholder) e.setPlaceholderText(placeholder);
        const QLineEdit::EchoMode echo = secure ? QLineEdit::Password : QLineEdit::Normal;
        if (e.echoMode() != echo) e.setEchoMode(echo);
        constexpr uint32_t kQtMaxLength = 32767u;
        const int max_len = static_cast<int>(
            snap.max_length > 0u ? std::min(snap.max_length, kQtMaxLength) : kQtMaxLength);
        if (e.maxLength() != max_len) {
          const auto write = f->control.host_write();
          e.setMaxLength(max_len);
          f->reported_text = read_field_text(*f);
        }
        if (e.isReadOnly() != snap.read_only) e.setReadOnly(snap.read_only);
        const Qt::Alignment align = (style.justify ? Qt::AlignLeft : style.align) | Qt::AlignVCenter;
        if (e.alignment() != align) e.setAlignment(align);
      } else if (f->text_edit != nullptr) {
        QPlainTextEdit& e = *f->text_edit;
        if (e.placeholderText() != placeholder) e.setPlaceholderText(placeholder);
        if (e.isReadOnly() != snap.read_only) e.setReadOnly(snap.read_only);
      }

      if (ctx.host != nullptr) {
        const bool has_explicit_role = node.a11y.present && node.a11y.role.has_value();
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!has_explicit_role) s.role = QAccessible::EditableText;
          s.placeholder = placeholder;
          if (s.label.isEmpty()) s.label = placeholder;
          s.focusable = true;
          s.secure = secure;
          s.multiline = snap.effective_multiline();
          s.read_only = snap.read_only;
          s.search = snap.is_search() || s.search;
        });
      }

      bool written = false;
      if (!f->composing &&
          f->control.app_published_with_gen_lazy(snap.value, snap.value_gen, [&] { return read_field_text(*f); })) {
        write_field_text(*f, snap.value);
        written = true;
      }
      nv::text_input::sync_controlled_selection(
          f->selection, SelectionRequest{snap.selection_gen, {snap.selection_start, snap.selection_end}},
          f->composing, written, WidgetSelectionIo{*f});
      if (!f->composing) sync_field_spans(*f);
      f->root_widget = ctx.root_widget;
      const bool wants_rect = snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_RECT);
      if (!wants_rect && f->listens_selection_rect) f->selection_rect.on_unsubscribed();
      f->listens_selection_rect = wants_rect;
      f->current_rect_query_gen = snap.rect_query_gen;
      const bool run_query = f->selection_rect.has_pending_query(snap.rect_query_gen);
      const bool run_live = wants_rect && f->widget != nullptr && f->widget->hasFocus();
      if ((run_query || run_live) && f->widget != nullptr) {
        const uint32_t id = f->id, qs = snap.rect_query_start, qe = snap.rect_query_end, qg = snap.rect_query_gen;
        const QPointer<QWidget> guard(f->widget);
        const auto comp_alive = comp_alive_;
        QMetaObject::invokeMethod(f->widget, [this, comp_alive, guard, id, run_query, run_live, qs, qe, qg] {
          if (!comp_alive->load(std::memory_order_acquire) || guard.isNull()) return;
          if (run_query) if (WidgetField* cur = find_by_id(id)) emit_selection_rect(*cur, qs, qe, qg);
          if (run_live && comp_alive->load(std::memory_order_acquire) && !guard.isNull()) {
            if (WidgetField* cur = find_by_id(id)) emit_live_rect(*cur);
          }
        }, Qt::QueuedConnection);
      }
    }
  }

  void move(QtWidgetSyncContext&, QWidget*& widget, const host::NodeGeometry& node) override {
    WidgetField* f = find_by_widget(widget);
    if (f == nullptr) return;
    if (f->style_synced && same_rect(f->last_rect, node.rect) && same_rect(f->last_content, node.content)) return;
    f->last_rect = node.rect;
    f->last_content = node.content;
    const QString css = input_style_sheet(f->visual, node, f->text_color);
    if (f->widget->styleSheet() != css) f->widget->setStyleSheet(css);
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) teardown_field(it.id);
  }
  bool focus(QtWidgetSyncContext&, QWidget*& widget) override { if (widget == nullptr) return false; widget->setFocus(Qt::OtherFocusReason); return true; }
  void blur(QtWidgetSyncContext&, QWidget*& widget) override { if (widget != nullptr && widget->hasFocus()) widget->clearFocus(); }

  [[nodiscard]] bool captures_text_keys(QWidget* const& widget) const noexcept override { return widget != nullptr; }

  [[nodiscard]] bool is_composing(QWidget* const& widget) const noexcept override {
    const WidgetField* f = find_by_widget(widget);
    return f != nullptr && f->composing;
  }

  void clear() noexcept override {
    for (auto& [id, f] : fields_) detach_widget(f.get());
    spans_cache_.clear();
    by_widget_.clear();
    fields_.clear();
  }

  void on_text_edited(WidgetField& f) {
    if (f.host == nullptr) return;
    std::string current = read_field_text(f);
    if (f.text_edit != nullptr && f.max_length > 0u) {
      const QString q = QString::fromStdString(current);
      if (static_cast<uint32_t>(q.size()) > f.max_length) {
        // One host-write scope over the truncation AND the caret move: `moveCursor` emits
        // `cursorPositionChanged` synchronously, which must not report a selection (or pump a
        // sync that could unmount `f`) ahead of the `Change`.
        const auto write = f.control.host_write();
        current = q.left(static_cast<qsizetype>(f.max_length)).toStdString();
        write_field_text(f, current);
        f.text_edit->moveCursor(QTextCursor::End);
      }
    }
    f.reported_text = current;
    const auto sel = read_field_selection(f, current);
    const uint32_t id = f.id;
    QtHost* host = f.host;
    const QPointer<QWidget> guard(f.widget);
    const auto comp_alive = comp_alive_, host_alive = host->alive_token();
    (void)nv::text_input::dispatch_controlled_edit<WidgetField>(
        f, f.control, f.selection, current, sel,
        [&](std::string_view sent, const std::array<uint32_t, 6>& payload) {
          return host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_CHANGE, sent, 0u,
                                                 payload);
        },
        [&]() -> ControlledAnswer<WidgetField> {
          if (!comp_alive->load(std::memory_order_acquire) || !host_alive->load(std::memory_order_acquire) ||
              guard.isNull() || host->is_paired()) return {};
          WidgetField* cur = find_by_id(id);
          if (cur == nullptr) return {};
          return {cur, &cur->control, &cur->selection, cur->control.app_value()};
        },
        write_field_text, [](WidgetField& dst) { return WidgetSelectionIo{dst}; });
    if (comp_alive->load(std::memory_order_acquire) && host_alive->load(std::memory_order_acquire) && !guard.isNull()) {
      if (WidgetField* cur = find_by_id(id); cur != nullptr && cur->listens_selection_rect) emit_live_rect(*cur);
    }
  }
  void emit_live_rect(WidgetField& f) { emit_selection_rect(f, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u); }

  /// Composition ended without committing text: applies a `selection_gen` deferred meanwhile.
  static void composition_cancelled(WidgetField& f) {
    nv::text_input::replay_pending_selection(f.selection, WidgetSelectionIo{f});
  }

  void emit_selection_rect(WidgetField& f, uint32_t qstart, uint32_t qend, uint32_t qgen) {
    if (f.host == nullptr || f.widget == nullptr) return;
    if (qgen == 0u ? !f.listens_selection_rect : (qgen != f.current_rect_query_gen || !f.selection_rect.has_pending_query(qgen))) return;
    const std::string displayed = read_field_text(f);
    const auto live_sel = read_field_selection(f, displayed);
    const auto q = nv::text_input::resolve_rect_query(displayed, qstart, qend, qgen, live_sel);
    const auto rect = measure_qt_widget_selection_rect(f.widget, f.root_widget, f.line, f.text_edit, displayed, q.lo, q.hi, f.secure, f.composing, qgen);
    if (!rect || !f.selection_rect.should_emit(*rect)) return;
    const uint32_t id = f.id, prev_gen = f.selection_rect.last_query_gen();
    if (qgen != 0u) f.selection_rect.ack_query(qgen);
    const QPointer<QWidget> guard(f.widget);
    const auto comp_alive = comp_alive_, host_alive = f.host->alive_token();
    const bool ok = f.host->dispatch_table_event_ok(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SELECTION_RECT,
                                                    nv::text_input::encode_selection_rect_payload(*rect));
    if (!ok && comp_alive->load(std::memory_order_acquire) && host_alive->load(std::memory_order_acquire) && !guard.isNull()) {
      if (WidgetField* cur = find_by_id(id)) {
        if (qgen != 0u && cur->selection_rect.last_query_gen() == qgen) cur->selection_rect.restore_query_gen(prev_gen);
        else if (qgen == 0u) cur->selection_rect.on_unsubscribed();
      }
    }
  }

  void on_selection_changed(WidgetField& f) {
    if (f.host == nullptr || f.composing || f.in_ime || f.control.writing()) return;
    const std::string displayed = read_field_text(f);
    if (displayed != f.reported_text) return;  // the coming `Change` carries this selection
    const uint32_t id = f.id;
    const QPointer<QWidget> guard(f.widget);
    const auto comp_alive = comp_alive_, host_alive = f.host->alive_token();
    if (f.listens_selection_change) {
      const auto sel = read_field_selection(f, displayed);
      if (f.selection.on_host_selection(sel)) {
        (void)f.host->dispatch_table_event(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                                           nv::text_input::encode_selection_payload(sel));
        if (!comp_alive->load(std::memory_order_acquire) || !host_alive->load(std::memory_order_acquire) || guard.isNull()) return;
      }
    }
    if (WidgetField* cur = find_by_id(id); cur != nullptr && cur->listens_selection_rect) emit_live_rect(*cur);
  }

  void on_submit(WidgetField& f) {
    if (f.host == nullptr) return;
    const uint32_t id = f.id;
    const QPointer<QWidget> guard(f.widget);
    const auto comp_alive = comp_alive_, host_alive = f.host->alive_token();
    (void)f.host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SUBMIT,
                                            read_field_text(f));
    if (!comp_alive->load(std::memory_order_acquire) || !host_alive->load(std::memory_order_acquire) || guard.isNull()) return;
    if (WidgetField* cur = find_by_id(id); cur != nullptr && !cur->multiline && cur->blur_on_submit && cur->widget != nullptr && cur->widget->hasFocus()) {
      cur->widget->clearFocus();
    }
  }

  void dispatch_composition(WidgetField& f, NvTextInputEvent kind, std::string_view text) {
    if (f.host == nullptr) return;
    (void)f.host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, f.id, kind, text);
  }

  void sync_field_spans(WidgetField& f) {
    if (f.spans_res == 0u && !f.spans.active) return;
    const std::string displayed = read_field_text(f);
    const bool use_raw_crlf = f.text_edit != nullptr && nv::text_input::equals_crlf_normalized(f.control.app_value(), displayed);
    const std::string_view source = use_raw_crlf ? std::string_view(f.control.app_value()) : std::string_view(displayed);
    const bool changed = sync_qt_spans(f.secure, f.spans_res, spans_cache_.find(f.id), source, f.widget->font(), f.spans, use_raw_crlf);
    if (f.text_edit != nullptr) {
      const auto write = f.control.host_write();
      if (f.spans.active) {
        if (f.highlighter == nullptr) f.highlighter = new NvTextInputSpanHighlighter(f.text_edit->document());
        f.highlighter->set_ranges(f.spans.formats);
      } else if (f.highlighter != nullptr) f.highlighter->clear_ranges();
    } else if (f.line != nullptr && changed) f.line->update();
  }

 private:
  [[nodiscard]] WidgetField* find_by_id(uint32_t id) noexcept { return nv::text_input::find_unique_ptr(fields_, id); }
  [[nodiscard]] WidgetField* find_by_widget(const QWidget* w) const noexcept {
    if (w == nullptr) return nullptr;
    const auto it = by_widget_.find(const_cast<QWidget*>(w));
    return it != by_widget_.end() ? it->second : nullptr;
  }
  static void detach_widget(WidgetField* f) noexcept {
    if (f == nullptr) return;
    if (auto* le = dynamic_cast<NvTextInputLineEdit*>(f->line)) { le->detach(); le->disconnect(le); }
    if (auto* te = dynamic_cast<NvTextInputPlainEdit*>(f->text_edit)) { te->detach(); te->disconnect(te); }
  }
  void teardown_field(uint32_t id) {
    spans_cache_.erase(id);
    const auto it = fields_.find(id);
    if (it == fields_.end()) return;
    if (it->second) { by_widget_.erase(it->second->widget); detach_widget(it->second.get()); }
    fields_.erase(it);
  }

  nv::text_input::TextInputSpansCache spans_cache_;
  std::unordered_map<uint32_t, std::unique_ptr<WidgetField>> fields_;
  std::unordered_map<QWidget*, WidgetField*> by_widget_;
  std::shared_ptr<std::atomic<bool>> comp_alive_ = std::make_shared<std::atomic<bool>>(true);
};

template <class Base>
void NvTextInputWidgetBase<Base>::inputMethodEvent(QInputMethodEvent* event) {
  pre_key_state_ = 0u;
  const QPointer<NvTextInputWidgetBase> self(this);
  if (field_ == nullptr) { Base::inputMethodEvent(event); return; }
  const bool was_composing = field_->composing;
  const QString preedit = event->preeditString(), commit = event->commitString();
  const bool now_composing = !preedit.isEmpty(), commits = !commit.isEmpty() || event->replacementLength() > 0;
  field_->composing = now_composing;
  if (!was_composing && now_composing) {
    field_->owner->dispatch_composition(*field_, NV_TEXT_INPUT_EVENT_COMPOSITION_START, {});
    if (self.isNull() || field_ == nullptr) return;
  }
  if (now_composing) {
    field_->owner->dispatch_composition(*field_, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit.toStdString());
    if (self.isNull() || field_ == nullptr) return;
  }
  field_->in_ime = true;
  Base::inputMethodEvent(event);
  if (self.isNull() || field_ == nullptr) return;
  field_->in_ime = false;
  if (was_composing && !now_composing) {
    field_->owner->dispatch_composition(*field_, NV_TEXT_INPUT_EVENT_COMPOSITION_END, commit.toStdString());
    if (self.isNull() || field_ == nullptr) return;
  }
  if (commits && field_->composing) field_->pending_change_after_compose = true;
  else if (!field_->composing && (commits || std::exchange(field_->pending_change_after_compose, false))) {
    field_->owner->on_text_edited(*field_);
    if (self.isNull() || field_ == nullptr) return;
  } else if (was_composing && !now_composing) QtWidgetTextInputComponent::composition_cancelled(*field_);
  if (was_composing && !now_composing) field_->owner->sync_field_spans(*field_);
  if (!self.isNull() && field_ != nullptr && field_->listens_selection_rect) field_->owner->emit_live_rect(*field_);
}

template <class Base>
bool NvTextInputWidgetBase<Base>::event(QEvent* ev) {
  if (ev != nullptr && field_ != nullptr && field_->host != nullptr && !field_->composing) {
    if (ev->type() == QEvent::ShortcutOverride) {
      auto* ke = static_cast<QKeyEvent*>(ev);
      const int nk = norm_pre_key(ke->key());
      if (pre_key_state_ == 2u && pre_key_code_ == nk && pre_key_mods_ == ke->modifiers()) { ke->accept(); return true; }
      const QPointer<NvTextInputWidgetBase> self(this);
      const bool prev = field_->host->forward_native_key(field_->id, NV_INTERACTION_EVENT_KEY_DOWN, *ke, false);
      if (self.isNull()) return true;
      pre_key_code_ = nk; pre_key_mods_ = ke->modifiers();
      if (prev) { pre_key_state_ = 2u; ke->accept(); return true; }
      pre_key_state_ = 1u;
      return Base::event(ev);
    }
    if (ev->type() == QEvent::KeyPress) {
      auto* ke = static_cast<QKeyEvent*>(ev);
      const int nk = norm_pre_key(ke->key());
      if (pre_key_state_ != 0u && pre_key_code_ == nk && pre_key_mods_ == ke->modifiers()) {
        if (pre_key_state_ == 2u) { pre_key_state_ = 0u; ke->accept(); return true; }
        const QPointer<NvTextInputWidgetBase> self(this);
        const bool res = Base::event(ev);
        if (!self.isNull()) pre_key_state_ = 0u;
        return res;
      }
      pre_key_state_ = 0u;
      if (nk == Qt::Key_Tab) {
        const QPointer<NvTextInputWidgetBase> self(this);
        if (field_->host->forward_native_key(field_->id, NV_INTERACTION_EVENT_KEY_DOWN, *ke, false) || self.isNull()) { ke->accept(); return true; }
        pre_key_state_ = 1u; pre_key_code_ = nk; pre_key_mods_ = ke->modifiers();
        const bool res = Base::event(ev);
        if (!self.isNull()) pre_key_state_ = 0u;
        return res;
      }
    }
  }
  return Base::event(ev);
}
template <class Base>
void NvTextInputWidgetBase<Base>::keyPressEvent(QKeyEvent* event) {
  const QPointer<NvTextInputWidgetBase> self(this);
  if (pre_key_state_ != 0u) {
    const uint8_t st = std::exchange(pre_key_state_, 0u);
    if (pre_key_code_ == norm_pre_key(event->key()) && pre_key_mods_ == event->modifiers()) {
      if (st == 2u && (field_ == nullptr || !field_->composing)) { event->accept(); return; }
      if (st != 2u) { Base::keyPressEvent(event); return; }
    }
  }
  if (field_ != nullptr && field_->host != nullptr) {
    const bool prevented = field_->host->forward_native_key(field_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, field_->composing);
    if (self.isNull()) return;
    if (prevented && !field_->composing) { event->accept(); return; }
  }
  Base::keyPressEvent(event);
}
template <class Base>
void NvTextInputWidgetBase<Base>::keyReleaseEvent(QKeyEvent* event) {
  pre_key_state_ = 0u;
  const QPointer<NvTextInputWidgetBase> self(this);
  if (field_ != nullptr && field_->host != nullptr) field_->host->forward_native_key(field_->id, NV_INTERACTION_EVENT_KEY_UP, *event, field_->composing);
  if (!self.isNull()) Base::keyReleaseEvent(event);
}
template <class Base>
void NvTextInputWidgetBase<Base>::focusInEvent(QFocusEvent* event) {
  const QPointer<NvTextInputWidgetBase> self(this);
  Base::focusInEvent(event);
  if (!self.isNull() && field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_focus(field_->id, true);
    if (!self.isNull() && field_ != nullptr && field_->listens_selection_rect) field_->owner->emit_live_rect(*field_);
  }
}
template <class Base>
void NvTextInputWidgetBase<Base>::focusOutEvent(QFocusEvent* event) {
  pre_key_state_ = 0u;
  const QPointer<NvTextInputWidgetBase> self(this);
  const bool was_composing = field_ != nullptr && std::exchange(field_->composing, false);
  const bool flush_pending = field_ != nullptr && std::exchange(field_->pending_change_after_compose, false);
  Base::focusOutEvent(event);
  if (self.isNull() || field_ == nullptr) return;
  if (was_composing && !flush_pending) QtWidgetTextInputComponent::composition_cancelled(*field_);
  if (was_composing) { field_->owner->dispatch_composition(*field_, NV_TEXT_INPUT_EVENT_COMPOSITION_END, {}); if (self.isNull() || field_ == nullptr) return; }
  if (flush_pending) { field_->owner->on_text_edited(*field_); if (self.isNull() || field_ == nullptr) return; }
  if (was_composing) { field_->owner->sync_field_spans(*field_); if (self.isNull() || field_ == nullptr) return; }
  if (field_->host != nullptr) field_->host->forward_native_focus(field_->id, false);
}
template <class Base>
void NvTextInputWidgetBase<Base>::enterEvent(QEnterEvent* event) {
  const QPointer<NvTextInputWidgetBase> self(this);
  if (field_ != nullptr && field_->host != nullptr) field_->host->forward_native_hover(field_->id, NV_INTERACTION_EVENT_POINTER_ENTER, event->position());
  if (!self.isNull()) Base::enterEvent(event);
}
template <class Base>
void NvTextInputWidgetBase<Base>::leaveEvent(QEvent* event) {
  const QPointer<NvTextInputWidgetBase> self(this);
  if (field_ != nullptr && field_->host != nullptr) field_->host->forward_native_hover(field_->id, NV_INTERACTION_EVENT_POINTER_LEAVE, QPointF());
  if (!self.isNull()) Base::leaveEvent(event);
}
NvTextInputLineEdit::NvTextInputLineEdit(WidgetField* field, QWidget* parent) : NvTextInputWidgetBase<QLineEdit>(field, parent) {
  setAttribute(Qt::WA_InputMethodEnabled, true);
  setFrame(false);
  connect(this, &QLineEdit::textEdited, this, [this](const QString&) { if (field_ != nullptr && !field_->composing && !field_->in_ime) field_->owner->on_text_edited(*field_); });
  connect(this, &QLineEdit::returnPressed, this, [this] { if (field_ != nullptr && !field_->composing) field_->owner->on_submit(*field_); });
  connect(this, &QLineEdit::cursorPositionChanged, this, [this](int, int) { if (field_ != nullptr) field_->owner->on_selection_changed(*field_); });
  connect(this, &QLineEdit::selectionChanged, this, [this] { if (field_ != nullptr) field_->owner->on_selection_changed(*field_); });
}
void NvTextInputLineEdit::paintEvent(QPaintEvent* event) {
  if (field_ != nullptr && field_->spans.active && !field_->spans.formats.isEmpty() && !field_->secure && !field_->composing && !field_->in_ime && echoMode() == QLineEdit::Normal && !text().isEmpty()) {
    paint_line_edit_with_spans(*this, field_->spans.formats, field_->text_color, field_->spans.hscroll);
    return;
  }
  QLineEdit::paintEvent(event);
}
NvTextInputPlainEdit::NvTextInputPlainEdit(WidgetField* field, QWidget* parent) : NvTextInputWidgetBase<QPlainTextEdit>(field, parent) {
  setAttribute(Qt::WA_InputMethodEnabled, true);
  setFrameShape(QFrame::NoFrame);
  setLineWrapMode(QPlainTextEdit::WidgetWidth);
  connect(this, &QPlainTextEdit::textChanged, this, [this] { if (field_ != nullptr && !field_->composing && !field_->in_ime && !field_->control.writing()) field_->owner->on_text_edited(*field_); });
  connect(this, &QPlainTextEdit::cursorPositionChanged, this, [this] { if (field_ != nullptr) field_->owner->on_selection_changed(*field_); });
  connect(this, &QPlainTextEdit::selectionChanged, this, [this] { if (field_ != nullptr) field_->owner->on_selection_changed(*field_); });
  auto on_scroll = [this](int) { if (field_ != nullptr && field_->listens_selection_rect) field_->owner->emit_live_rect(*field_); };
  if (auto* sb = verticalScrollBar()) connect(sb, &QScrollBar::valueChanged, this, on_scroll);
  if (auto* sb = horizontalScrollBar()) connect(sb, &QScrollBar::valueChanged, this, on_scroll);
}

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_text_input_component() {
  return std::make_unique<QtWidgetTextInputComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_text_input_component() { return nullptr; }
uint64_t quick_paint_count_for_node(const nv::qt::NvQtQuickItem&, uint32_t) noexcept { return 0u; }
#endif

}  // namespace nv::text_input_qt
