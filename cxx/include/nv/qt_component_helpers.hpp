// Shared Qt 6 `NativeViewComponent` helpers (fixed-notation QSS formatting and explicit
// `nv.accessibility` role/label probing).
#pragma once

#include <nv/host/scene_nodes.hpp>
#include <nv/qt/host.hpp>
#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>

#include <QColor>
#include <QEnterEvent>
#include <QFocusEvent>
#include <QFont>
#include <QKeyEvent>
#include <QPalette>
#include <QPointer>
#include <QString>
#include <QWidget>
#include <QtGlobal>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <string>

namespace nv::qt_util {

struct ExplicitA11y {
  bool has_role = false;
  bool has_label = false;
};

[[nodiscard]] inline ExplicitA11y read_explicit_a11y(const host::SceneReader& scene, const host::SceneTables& tables,
                                                     uint32_t index) noexcept {
  ExplicitA11y out{};
  if (const NvNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      out.has_role = a.opt_bits(NV_TABLE_ACCESSIBILITY_ROLE).has_value();
      out.has_label = !a.str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
    }
  }
  return out;
}

[[nodiscard]] inline QString qss_rgba(host::Rgba c) {
  return QStringLiteral("rgba(%1, %2, %3, %4)").arg(c.r()).arg(c.g()).arg(c.b()).arg(c.a());
}

[[nodiscard]] inline QString qss_px(float v) {
  const double clamped = std::isfinite(v) ? static_cast<double>(std::clamp(v, 0.0f, 10000.0f)) : 0.0;
  return QString::number(clamped, 'f', 2);
}

inline void push_progress_semantics(nv::qt::QtHost* host, uint32_t id, bool has_explicit_role,
                                    std::optional<float> frac) {
  if (host == nullptr) return;
  host->update_native_semantics(id, [&](nv::qt::NodeSemantics& s) {
    if (!has_explicit_role) s.role = QAccessible::ProgressBar;
    if (frac.has_value()) {
      s.value_min = 0.0f;
      s.value_max = 1.0f;
      s.value_now = *frac;
      s.busy = false;
    } else {
      s.value_min = NAN;
      s.value_max = NAN;
      s.value_now = NAN;
      s.busy = true;
    }
  });
}

template <class Map, class DetachFn>
inline void teardown_widget_entry(Map& entries, uint32_t id, DetachFn&& detach) {
  const auto it = entries.find(id);
  if (it == entries.end()) return;
  detach(it->second.get());
  entries.erase(it);
}

template <class Entry, auto PrimaryMember, auto ContainerMember>
inline void detach_dual_widget_entry(Entry* e) noexcept {
  if (e == nullptr) return;
  if (!(e->*PrimaryMember).isNull()) (e->*PrimaryMember)->detach();
  if (!(e->*ContainerMember).isNull()) (e->*ContainerMember)->detach();
}

inline void apply_control_font(QWidget& w, const QFont& default_font, const std::string& family,
                               std::optional<float> size, std::optional<uint16_t> weight) {
  QFont font = default_font;
  if (!family.empty()) font.setFamily(nv::qt::scene_string(family));
  if (size.has_value()) {
    font.setPixelSize(std::max(1, static_cast<int>(std::lround(*size))));
  }
  if (weight.has_value()) {
    font.setWeight(static_cast<QFont::Weight>(std::clamp<int>(*weight, 100, 900)));
  }
  if (w.font() != font) w.setFont(font);
}

inline void apply_accent_palette(QWidget& w, const QPalette& default_palette, std::optional<host::Rgba> tint) {
  QPalette pal = default_palette;
  if (tint.has_value()) {
    const QColor accent = nv::qt::qcolor(tint->packed);
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
    pal.setColor(QPalette::Accent, accent);
#else
    pal.setColor(QPalette::Highlight, accent);
#endif
  }
  if (w.palette() != pal) w.setPalette(pal);
}

[[nodiscard]] inline QString visual_qss_props(const std::optional<host::Rgba>& bg,
                                              const std::optional<host::Rgba>& text_color, bool has_border,
                                              std::optional<float> bw, std::optional<host::Rgba> bc,
                                              std::optional<float> radius) {
  QString out;
  if (bg.has_value()) out += QStringLiteral(" background-color: %1;").arg(qss_rgba(*bg));
  if (text_color.has_value()) out += QStringLiteral(" color: %1;").arg(qss_rgba(*text_color));
  if (has_border && bw.has_value() && bc.has_value()) {
    out += QStringLiteral(" border: %1px solid %2;").arg(qss_px(*bw)).arg(qss_rgba(*bc));
  }
  if (radius.has_value()) out += QStringLiteral(" border-radius: %1px;").arg(qss_px(*radius));
  return out;
}

/// Shared Qt Widgets subclass base forwarding key, focus, and hover events to `QtHost` safely
/// with `QPointer` liveness guards.
template <class Base, class Entry>
class NvForwardingWidget : public Base {
 public:
  explicit NvForwardingWidget(Entry* entry, QWidget* parent = nullptr) : Base(parent), entry_(entry) {}

  void detach() noexcept { entry_ = nullptr; }

 protected:
  void keyPressEvent(QKeyEvent* event) override {
    const QPointer<NvForwardingWidget> self(this);
    bool handled = false;
    if (entry_ != nullptr && entry_->host != nullptr) {
      handled = entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
    }
    if (self.isNull()) return;
    if (handled) {
      event->accept();
      return;
    }
    Base::keyPressEvent(event);
  }

  void keyReleaseEvent(QKeyEvent* event) override {
    const QPointer<NvForwardingWidget> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_UP, *event, false);
    }
    if (self.isNull()) return;
    Base::keyReleaseEvent(event);
  }

  void focusInEvent(QFocusEvent* event) override {
    const QPointer<NvForwardingWidget> self(this);
    Base::focusInEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->host != nullptr) entry_->host->forward_native_focus(entry_->id, true);
  }

  void focusOutEvent(QFocusEvent* event) override {
    const QPointer<NvForwardingWidget> self(this);
    Base::focusOutEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->host != nullptr) entry_->host->forward_native_focus(entry_->id, false);
  }

  void enterEvent(QEnterEvent* event) override {
    const QPointer<NvForwardingWidget> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_hover(entry_->id, NV_INTERACTION_EVENT_POINTER_ENTER, event->position());
    }
    if (self.isNull()) return;
    Base::enterEvent(event);
  }

  void leaveEvent(QEvent* event) override {
    const QPointer<NvForwardingWidget> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_hover(entry_->id, NV_INTERACTION_EVENT_POINTER_LEAVE, QPointF());
    }
    if (self.isNull()) return;
    Base::leaveEvent(event);
  }

  Entry* entry_ = nullptr;
};

/// Focusable transparent child-deferral container forwarding Space/Enter activation to `simulate_press`.
template <class Entry>
class NvFocusableDeferredContainer final : public NvForwardingWidget<QWidget, Entry> {
 public:
  explicit NvFocusableDeferredContainer(Entry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QWidget, Entry>(entry, parent) {
    this->setAttribute(Qt::WA_NoSystemBackground, true);
    this->setAutoFillBackground(false);
    this->setFocusPolicy(Qt::StrongFocus);
  }

 protected:
  void keyPressEvent(QKeyEvent* event) override {
    const QPointer<NvFocusableDeferredContainer> self(this);
    bool handled = false;
    if (this->entry_ != nullptr && this->entry_->host != nullptr) {
      handled = this->entry_->host->forward_native_key(this->entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
    }
    if (self.isNull() || this->entry_ == nullptr) return;
    if (handled) {
      event->accept();
      return;
    }
    const int k = event->key();
    if (!event->isAutoRepeat() && (k == Qt::Key_Space || k == Qt::Key_Return || k == Qt::Key_Enter) &&
        this->entry_->host != nullptr && !this->entry_->state.effective_disabled()) {
      nv::qt::QtHost* const host = this->entry_->host;
      const uint32_t id = this->entry_->id;
      event->accept();
      (void)host->simulate_press(id);
      return;
    }
    QWidget::keyPressEvent(event);
  }
};

}  // namespace nv::qt_util
