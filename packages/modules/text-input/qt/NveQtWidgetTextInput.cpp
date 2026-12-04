// `nve.text_input` Qt Widgets `NativeViewComponent` plugin (`QLineEdit` / `QPlainTextEdit`).
#include <nve/text_input/qt/text_input_component.hpp>

#include "NveQtPaint.hpp"
#include "NveQtText.hpp"

#include <nve/text_input/controlled_text.hpp>
#include <nve/text_input/nve_text_input_tables.generated.h>
#include <nve/text_input/text_input_hints.hpp>
#include <nve/text_input/text_input_state.hpp>

#include <QEnterEvent>
#include <QFocusEvent>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QLineEdit>
#include <QPalette>
#include <QPlainTextEdit>
#include <QPointer>
#include <QString>

#include <algorithm>
#include <memory>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace nve::text_input_qt {

namespace {

using nve::qt::BoxVisual;
using nve::qt::NodeSemantics;
using nve::qt::QtHost;
using nve::qt::QtTextStyle;
using nve::qt::QtWidgetNativeViewComponent;
using nve::qt::QtWidgetSyncContext;
using nve::text_input::ControlledAnswer;
using nve::text_input::ControlledText;
using nve::text_input::TextInputSnapshot;

qreal css_px(qreal v) noexcept { return std::max(0.0, v); }

QString css_color(const QColor& c) {
  return QStringLiteral("rgba(%1, %2, %3, %4)").arg(c.red()).arg(c.green()).arg(c.blue()).arg(c.alpha());
}

QString input_style_sheet(const BoxVisual& v, const host::NodeGeometry& node, const QColor& text) {
  const qreal bw = v.has_border() ? css_px(v.border_width) : 0.0;
  const qreal top = css_px(node.content.y - bw);
  const qreal left = css_px(node.content.x - bw);
  const qreal right = css_px(node.rect.width - node.content.x - node.content.width - bw);
  const qreal bottom = css_px(node.rect.height - node.content.y - node.content.height - bw);
  QString css = QStringLiteral("background-color: %1; border-radius: %2px; padding: %3px %4px %5px %6px; color: %7;")
                    .arg(css_color(v.background))
                    .arg(css_px(v.radius))
                    .arg(top)
                    .arg(right)
                    .arg(bottom)
                    .arg(left)
                    .arg(css_color(text));
  css += bw > 0.0 ? QStringLiteral(" border: %1px solid %2;").arg(bw).arg(css_color(v.border_color))
                  : QStringLiteral(" border: none;");
  return css;
}

class QtWidgetTextInputComponent;

struct WidgetField {
  QtWidgetTextInputComponent* owner = nullptr;
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QWidget* widget = nullptr;
  QLineEdit* line = nullptr;
  QPlainTextEdit* text_edit = nullptr;
  bool multiline = false;
  uint32_t max_length = 0u;
  BoxVisual visual;
  QColor text_color{Qt::black};
  ControlledText control;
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
  if (f.line != nullptr) {
    f.line->setText(nve::qt::scene_string(text));
  } else if (f.text_edit != nullptr) {
    f.text_edit->setPlainText(nve::qt::scene_string(text, true));
  }
}

class NveTextInputLineEdit final : public QLineEdit {
 public:
  explicit NveTextInputLineEdit(WidgetField* field, QWidget* parent = nullptr);
  void detach() noexcept { field_ = nullptr; }

 protected:
  void inputMethodEvent(QInputMethodEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void focusInEvent(QFocusEvent* event) override;
  void focusOutEvent(QFocusEvent* event) override;
  void enterEvent(QEnterEvent* event) override;
  void leaveEvent(QEvent* event) override;

 private:
  WidgetField* field_;
};

class NveTextInputPlainEdit final : public QPlainTextEdit {
 public:
  explicit NveTextInputPlainEdit(WidgetField* field, QWidget* parent = nullptr);
  void detach() noexcept { field_ = nullptr; }

 protected:
  void inputMethodEvent(QInputMethodEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void focusInEvent(QFocusEvent* event) override;
  void focusOutEvent(QFocusEvent* event) override;
  void enterEvent(QEnterEvent* event) override;
  void leaveEvent(QEvent* event) override;

 private:
  WidgetField* field_;
};

class QtWidgetTextInputComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetTextInputComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_TEXT_INPUT_KEY; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nve::text_input::text_input_subtag(scene, index, false);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items) override {
    for (auto& it : items) {
      const bool multiline = (host::tag_subtag(it.tag) & 1u) != 0u;
      auto field = std::make_unique<WidgetField>();
      field->owner = this;
      field->host = ctx.host;
      field->id = it.id;
      field->multiline = multiline;
      if (multiline) {
        auto* te = new NveTextInputPlainEdit(field.get(), nullptr);
        field->text_edit = te;
        field->widget = te;
      } else {
        auto* le = new NveTextInputLineEdit(field.get(), nullptr);
        field->line = le;
        field->widget = le;
      }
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
      if (!nve::text_input::read_text_input_snapshot(scene, table, it.index, snap)) continue;

      const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, it.index);
      const host::NodeData node = host::read_node(scene, tables, it.index, ts);
      const QtTextStyle style = nve::qt::text_style(ts);
      f->visual = nve::qt::box_visual(node, {});
      f->text_color = style.color;
      f->max_length = snap.max_length;

      const QString css = input_style_sheet(f->visual, node, f->text_color);
      if (f->widget->styleSheet() != css) f->widget->setStyleSheet(css);

      QPalette pal = f->widget->palette();
      QColor dim = style.color;
      dim.setAlpha(style.color.alpha() / 2);
      pal.setColor(QPalette::PlaceholderText, dim);
      f->widget->setPalette(pal);
      if (f->widget->font() != style.font) f->widget->setFont(style.font);

      const QString placeholder = nve::qt::scene_string(snap.placeholder);
      const bool secure = snap.effective_secure();
      if (f->line != nullptr) {
        QLineEdit& e = *f->line;
        if (e.placeholderText() != placeholder) e.setPlaceholderText(placeholder);
        const QLineEdit::EchoMode echo = secure ? QLineEdit::Password : QLineEdit::Normal;
        if (e.echoMode() != echo) e.setEchoMode(echo);
        constexpr uint32_t kQtMaxLength = 32767u;
        const int max_len = static_cast<int>(
            snap.max_length > 0u ? std::min(snap.max_length, kQtMaxLength) : kQtMaxLength);
        if (e.maxLength() != max_len) e.setMaxLength(max_len);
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

      if (!f->composing) {
        if (f->control.app_published_with_gen(snap.value, snap.value_gen, read_field_text(*f))) {
          write_field_text(*f, snap.value);
        }
      }
    }
  }

  void move(QtWidgetSyncContext&, QWidget*& widget, const host::NodeGeometry& node) override {
    WidgetField* f = find_by_widget(widget);
    if (f == nullptr) return;
    const QString css = input_style_sheet(f->visual, node, f->text_color);
    if (f->widget->styleSheet() != css) f->widget->setStyleSheet(css);
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) teardown_field(it.id);
  }

  bool focus(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget == nullptr) return false;
    widget->setFocus(Qt::OtherFocusReason);
    return true;
  }

  void blur(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget != nullptr && widget->hasFocus()) widget->clearFocus();
  }

  [[nodiscard]] bool captures_text_keys(QWidget* const& widget) const noexcept override {
    return find_by_widget(widget) != nullptr;
  }

  [[nodiscard]] bool is_composing(QWidget* const& widget) const noexcept override {
    const WidgetField* f = find_by_widget(widget);
    return f != nullptr && f->composing;
  }

  void clear() noexcept override {
    for (auto& [id, f] : fields_) detach_widget(f.get());
    by_widget_.clear();
    fields_.clear();
  }

  void on_text_edited(WidgetField& f) {
    if (f.host == nullptr) return;
    std::string current = read_field_text(f);
    if (f.text_edit != nullptr && f.max_length > 0u) {
      const QString q = QString::fromStdString(current);
      if (static_cast<uint32_t>(q.size()) > f.max_length) {
        current = q.left(static_cast<qsizetype>(f.max_length)).toStdString();
        write_field_text(f, current);
        f.text_edit->moveCursor(QTextCursor::End);
      }
    }
    const uint32_t id = f.id;
    QtHost* host = f.host;
    const auto alive = host->alive_token();
    (void)nve::text_input::dispatch_controlled_edit<WidgetField>(
        f.control, current,
        [&](std::string_view sent) {
          return host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                                 NVE_TEXT_INPUT_EVENT_CHANGE, sent);
        },
        [&]() -> ControlledAnswer<WidgetField> {
          if (!alive->load(std::memory_order_acquire) || host->is_paired()) return {};
          WidgetField* cur = find_by_id(id);
          if (cur == nullptr) return {};
          return {cur, &cur->control, cur->control.app_value()};
        },
        write_field_text);
  }

  void on_submit(WidgetField& f) {
    if (f.host == nullptr) return;
    (void)f.host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, f.id, NVE_TEXT_INPUT_EVENT_SUBMIT,
                                            read_field_text(f));
  }

  void dispatch_composition(WidgetField& f, NveTextInputEvent kind, std::string_view text) {
    if (f.host == nullptr) return;
    (void)f.host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, f.id, kind, text);
  }

 private:
  [[nodiscard]] WidgetField* find_by_id(uint32_t id) noexcept {
    const auto it = fields_.find(id);
    return it != fields_.end() ? it->second.get() : nullptr;
  }

  [[nodiscard]] WidgetField* find_by_widget(const QWidget* w) const noexcept {
    if (w == nullptr) return nullptr;
    const auto it = by_widget_.find(const_cast<QWidget*>(w));
    return it != by_widget_.end() ? it->second : nullptr;
  }

  static void detach_widget(WidgetField* f) noexcept {
    if (f == nullptr) return;
    if (auto* le = dynamic_cast<NveTextInputLineEdit*>(f->line)) {
      le->detach();
      le->disconnect(le);
    }
    if (auto* te = dynamic_cast<NveTextInputPlainEdit*>(f->text_edit)) {
      te->detach();
      te->disconnect(te);
    }
  }

  void teardown_field(uint32_t id) {
    const auto it = fields_.find(id);
    if (it == fields_.end()) return;
    if (it->second) {
      by_widget_.erase(it->second->widget);
      detach_widget(it->second.get());
    }
    fields_.erase(it);
  }

  std::unordered_map<uint32_t, std::unique_ptr<WidgetField>> fields_;
  std::unordered_map<QWidget*, WidgetField*> by_widget_;
};

NveTextInputLineEdit::NveTextInputLineEdit(WidgetField* field, QWidget* parent) : QLineEdit(parent), field_(field) {
  setAttribute(Qt::WA_InputMethodEnabled, true);
  setFrame(false);
  connect(this, &QLineEdit::textEdited, this, [this](const QString&) {
    if (field_ != nullptr && !field_->composing && !field_->in_ime) field_->owner->on_text_edited(*field_);
  });
  connect(this, &QLineEdit::returnPressed, this, [this] {
    if (field_ != nullptr && !field_->composing) field_->owner->on_submit(*field_);
  });
}

void NveTextInputLineEdit::inputMethodEvent(QInputMethodEvent* event) {
  const QPointer<NveTextInputLineEdit> self(this);
  if (field_ == nullptr) {
    QLineEdit::inputMethodEvent(event);
    return;
  }
  const bool was_composing = field_->composing;
  const QString preedit = event->preeditString();
  const QString commit = event->commitString();
  const bool now_composing = !preedit.isEmpty();
  const bool commits = !commit.isEmpty() || event->replacementLength() > 0;
  field_->composing = now_composing;
  if (!was_composing && now_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_START, {});
    if (self.isNull() || field_ == nullptr) return;
  }
  if (now_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit.toStdString());
    if (self.isNull() || field_ == nullptr) return;
  }
  field_->in_ime = true;
  QLineEdit::inputMethodEvent(event);
  if (self.isNull() || field_ == nullptr) return;
  field_->in_ime = false;
  if (was_composing && !now_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_END, commit.toStdString());
    if (self.isNull() || field_ == nullptr) return;
  }
  if (commits && field_->composing) {
    field_->pending_change_after_compose = true;
  } else if (!field_->composing && (commits || std::exchange(field_->pending_change_after_compose, false))) {
    field_->owner->on_text_edited(*field_);
  }
}

void NveTextInputLineEdit::keyPressEvent(QKeyEvent* event) {
  const QPointer<NveTextInputLineEdit> self(this);
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_key(field_->id, NVE_INTERACTION_EVENT_KEY_DOWN, *event, field_->composing);
  }
  if (self.isNull()) return;
  QLineEdit::keyPressEvent(event);
}

void NveTextInputLineEdit::keyReleaseEvent(QKeyEvent* event) {
  const QPointer<NveTextInputLineEdit> self(this);
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_key(field_->id, NVE_INTERACTION_EVENT_KEY_UP, *event, field_->composing);
  }
  if (self.isNull()) return;
  QLineEdit::keyReleaseEvent(event);
}

void NveTextInputLineEdit::focusInEvent(QFocusEvent* event) {
  QLineEdit::focusInEvent(event);
  if (field_ != nullptr && field_->host != nullptr) field_->host->forward_native_focus(field_->id, true);
}

void NveTextInputLineEdit::focusOutEvent(QFocusEvent* event) {
  const QPointer<NveTextInputLineEdit> self(this);
  const bool was_composing = field_ != nullptr && std::exchange(field_->composing, false);
  const bool flush_pending = field_ != nullptr && std::exchange(field_->pending_change_after_compose, false);
  QLineEdit::focusOutEvent(event);
  if (self.isNull() || field_ == nullptr) return;
  if (was_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (self.isNull() || field_ == nullptr) return;
  }
  if (flush_pending) {
    field_->owner->on_text_edited(*field_);
    if (self.isNull() || field_ == nullptr) return;
  }
  if (field_->host != nullptr) field_->host->forward_native_focus(field_->id, false);
}

void NveTextInputLineEdit::enterEvent(QEnterEvent* event) {
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_hover(field_->id, NVE_INTERACTION_EVENT_POINTER_ENTER, event->position());
  }
  QLineEdit::enterEvent(event);
}

void NveTextInputLineEdit::leaveEvent(QEvent* event) {
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_hover(field_->id, NVE_INTERACTION_EVENT_POINTER_LEAVE, QPointF());
  }
  QLineEdit::leaveEvent(event);
}

NveTextInputPlainEdit::NveTextInputPlainEdit(WidgetField* field, QWidget* parent)
    : QPlainTextEdit(parent), field_(field) {
  setAttribute(Qt::WA_InputMethodEnabled, true);
  setFrameShape(QFrame::NoFrame);
  setLineWrapMode(QPlainTextEdit::WidgetWidth);
  connect(this, &QPlainTextEdit::textChanged, this, [this] {
    if (field_ != nullptr && !field_->composing && !field_->in_ime && !field_->control.writing()) {
      field_->owner->on_text_edited(*field_);
    }
  });
}

void NveTextInputPlainEdit::inputMethodEvent(QInputMethodEvent* event) {
  const QPointer<NveTextInputPlainEdit> self(this);
  if (field_ == nullptr) {
    QPlainTextEdit::inputMethodEvent(event);
    return;
  }
  const bool was_composing = field_->composing;
  const QString preedit = event->preeditString();
  const QString commit = event->commitString();
  const bool now_composing = !preedit.isEmpty();
  const bool commits = !commit.isEmpty() || event->replacementLength() > 0;
  field_->composing = now_composing;
  if (!was_composing && now_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_START, {});
    if (self.isNull() || field_ == nullptr) return;
  }
  if (now_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit.toStdString());
    if (self.isNull() || field_ == nullptr) return;
  }
  field_->in_ime = true;
  QPlainTextEdit::inputMethodEvent(event);
  if (self.isNull() || field_ == nullptr) return;
  field_->in_ime = false;
  if (was_composing && !now_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_END, commit.toStdString());
    if (self.isNull() || field_ == nullptr) return;
  }
  if (commits && field_->composing) {
    field_->pending_change_after_compose = true;
  } else if (!field_->composing && (commits || std::exchange(field_->pending_change_after_compose, false))) {
    field_->owner->on_text_edited(*field_);
  }
}

void NveTextInputPlainEdit::keyPressEvent(QKeyEvent* event) {
  const QPointer<NveTextInputPlainEdit> self(this);
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_key(field_->id, NVE_INTERACTION_EVENT_KEY_DOWN, *event, field_->composing);
  }
  if (self.isNull()) return;
  QPlainTextEdit::keyPressEvent(event);
}

void NveTextInputPlainEdit::keyReleaseEvent(QKeyEvent* event) {
  const QPointer<NveTextInputPlainEdit> self(this);
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_key(field_->id, NVE_INTERACTION_EVENT_KEY_UP, *event, field_->composing);
  }
  if (self.isNull()) return;
  QPlainTextEdit::keyReleaseEvent(event);
}

void NveTextInputPlainEdit::focusInEvent(QFocusEvent* event) {
  QPlainTextEdit::focusInEvent(event);
  if (field_ != nullptr && field_->host != nullptr) field_->host->forward_native_focus(field_->id, true);
}

void NveTextInputPlainEdit::focusOutEvent(QFocusEvent* event) {
  const QPointer<NveTextInputPlainEdit> self(this);
  const bool was_composing = field_ != nullptr && std::exchange(field_->composing, false);
  const bool flush_pending = field_ != nullptr && std::exchange(field_->pending_change_after_compose, false);
  QPlainTextEdit::focusOutEvent(event);
  if (self.isNull() || field_ == nullptr) return;
  if (was_composing) {
    field_->owner->dispatch_composition(*field_, NVE_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (self.isNull() || field_ == nullptr) return;
  }
  if (flush_pending) {
    field_->owner->on_text_edited(*field_);
    if (self.isNull() || field_ == nullptr) return;
  }
  if (field_->host != nullptr) field_->host->forward_native_focus(field_->id, false);
}

void NveTextInputPlainEdit::enterEvent(QEnterEvent* event) {
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_hover(field_->id, NVE_INTERACTION_EVENT_POINTER_ENTER, event->position());
  }
  QPlainTextEdit::enterEvent(event);
}

void NveTextInputPlainEdit::leaveEvent(QEvent* event) {
  if (field_ != nullptr && field_->host != nullptr) {
    field_->host->forward_native_hover(field_->id, NVE_INTERACTION_EVENT_POINTER_LEAVE, QPointF());
  }
  QPlainTextEdit::leaveEvent(event);
}

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_text_input_component() {
  return std::make_unique<QtWidgetTextInputComponent>();
}

#if !defined(NVE_QT_HAS_QUICK)
std::unique_ptr<nve::qt::QtQuickNativeViewComponent> make_quick_text_input_component() { return nullptr; }
#endif

}  // namespace nve::text_input_qt
