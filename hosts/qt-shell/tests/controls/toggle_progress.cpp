// Qt Widgets `nv.toggle` (`QCheckBox`) and `nv.progress` (`QProgressBar`) native-view runtime tests:
//   - real `QCheckBox` mount, `QSignalBlocker` programmatic sync (0 spurious presses), single-press
//     on `click()`, tint QSS, ancestor `Interaction.disabled`, label a11y freshness, child deferral
//   - real `QProgressBar` mount, determinate `0..1000` range/value, timer interval, indeterminate
//     `0..0` range, tint QSS, and child-deferral container remounting
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/toggle/nv_toggle_tables.generated.h>

#include <QCheckBox>
#include <QCoreApplication>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPalette>
#include <QProgressBar>
#include <QtGlobal>

#include <cmath>

namespace {

#if NV_MOD_TOGGLE || NV_MOD_PROGRESS
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
#endif

#if NV_MOD_TOGGLE
void test_qt_widget_toggle_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kToggle = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kToggle);
  size_node(w, kParent, 240.0f, 80.0f);
  size_node(w, kToggle, 140.0f, 36.0f);
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 0u);
  (void)w.set_str(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_LABEL, "Dark Mode");
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_TINT, h::rgba(34, 197, 94));
  subscribe(w, kToggle, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kToggle};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(240, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* cb = qobject_cast<QCheckBox*>(widget.nativeWidgetForNodeId(kToggle));
  NV_CHECK(cb != nullptr);
  NV_CHECK(!cb->isChecked());
  NV_CHECK(cb->isEnabled());
  NV_CHECK(cb->text() == QStringLiteral("Dark Mode"));
  NV_CHECK(!cb->styleSheet().contains(QStringLiteral("QCheckBox::indicator:checked")));
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
  NV_CHECK(cb->palette().color(QPalette::Accent) == QColor(34, 197, 94));
#endif

  const auto a11y_initial = widget.accessibilityInfoForNodeId(kToggle);
  NV_CHECK(a11y_initial.has_value() && a11y_initial->role == QAccessible::CheckBox &&
           a11y_initial->label == QStringLiteral("Dark Mode") &&
           a11y_initial->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_FALSE));

  // Programmatic checked sync must NOT emit spurious Press events (`QSignalBlocker`).
  const size_t before_sync = app.events.size();
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  flush(host);
  NV_CHECK(cb->isChecked());
  NV_CHECK(app.events.size() == before_sync);
  const auto a11y_checked = widget.accessibilityInfoForNodeId(kToggle);
  NV_CHECK(a11y_checked.has_value() && a11y_checked->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE));

  const auto count_presses = [&](size_t from) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kToggle && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
        ++n;
      }
    }
    return n;
  };

  // Controlled click: dispatches Press once and stays `checked == true` when Rust rejects the toggle.
  const size_t before_click = app.events.size();
  cb->click();
  NV_CHECK(count_presses(before_click) == 1u);
  NV_CHECK(cb->isChecked());

  // Real QMouseEvent press/release dispatches exactly 1 Press (no PressFilter + nextCheckState double-fire).
  const size_t before_mouse = app.events.size();
  const QPointF local_pos(cb->width() * 0.5, cb->height() * 0.5);
  const QPointF global_pos = cb->mapToGlobal(local_pos);
  QMouseEvent press_ev(QEvent::MouseButtonPress, local_pos, global_pos, Qt::LeftButton, Qt::LeftButton,
                       Qt::NoModifier);
  QMouseEvent release_ev(QEvent::MouseButtonRelease, local_pos, global_pos, Qt::LeftButton, Qt::NoButton,
                         Qt::NoModifier);
  QCoreApplication::sendEvent(cb, &press_ev);
  QCoreApplication::sendEvent(cb, &release_ev);
  NV_CHECK(count_presses(before_mouse) == 1u);
  NV_CHECK(cb->isChecked());

  // Typography override applies and resets cleanly back to default font when detached.
  const QFont base_font = cb->font();
  w.set_f32(kToggle, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 22.0f);
  flush(host);
  NV_CHECK(cb->font().pixelSize() == 22);
  w.detach(kToggle, NV_TABLE_TYPOGRAPHY_DESC);
  flush(host);
  NV_CHECK(cb->font() == base_font);

  // Label update refreshes checkbox text and accessible label.
  (void)w.set_str(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_LABEL, "Auto Sync");
  flush(host);
  NV_CHECK(cb->text() == QStringLiteral("Auto Sync"));
  const auto a11y_renamed = widget.accessibilityInfoForNodeId(kToggle);
  NV_CHECK(a11y_renamed.has_value() && a11y_renamed->label == QStringLiteral("Auto Sync"));

  // Incremental ancestor `Interaction.disabled` propagates without touching `nv.toggle`.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(!cb->isEnabled());
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(cb->isEnabled());

  // Direct `nv.toggle.disabled` disables checkbox.
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DISABLED, 1u);
  flush(host);
  NV_CHECK(!cb->isEnabled());
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DISABLED, 0u);
  flush(host);

  // Visual child remounts to focusable child-deferral container; Space activates; `display: none` remounts `QCheckBox`.
  text_node(w, kChild, "Badge");
  const uint32_t tog_kids[] = {kChild};
  w.set_children(kToggle, tog_kids);
  flush(host);
  QWidget* deferred = widget.nativeWidgetForNodeId(kToggle);
  NV_CHECK(deferred != nullptr && qobject_cast<QCheckBox*>(deferred) == nullptr);
  NV_CHECK(deferred->focusPolicy() != Qt::NoFocus);
  const size_t before_space = app.events.size();
  QKeyEvent space_ev(QEvent::KeyPress, Qt::Key_Space, Qt::NoModifier, QStringLiteral(" "));
  QCoreApplication::sendEvent(deferred, &space_ev);
  NV_CHECK(count_presses(before_space) == 1u);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QCheckBox*>(widget.nativeWidgetForNodeId(kToggle)) != nullptr);
}
#endif

#if NV_MOD_PROGRESS
void test_qt_widget_progress_behavior() {
  constexpr uint32_t kProg = 2u;
  constexpr uint32_t kChild = 3u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kProg);
  size_node(w, kProg, 160.0f, 16.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 40.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TINT, h::rgba(59, 130, 246));
  const uint32_t kids[] = {kProg};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* bar = qobject_cast<QProgressBar*>(widget.nativeWidgetForNodeId(kProg));
  NV_CHECK(bar != nullptr);
  NV_CHECK(!bar->isTextVisible());
  NV_CHECK(bar->minimum() == 0 && bar->maximum() == 1000 && bar->value() == 400);
  NV_CHECK(bar->styleSheet().contains(QStringLiteral("QProgressBar::chunk")));

  const auto a11y_det = widget.accessibilityInfoForNodeId(kProg);
  NV_CHECK(a11y_det.has_value() && a11y_det->role == QAccessible::ProgressBar &&
           std::fabs(a11y_det->value_now - 0.40f) < 1e-4f && !a11y_det->busy);

  // Determinate update.
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 85.0f);
  flush(host);
  NV_CHECK(bar->minimum() == 0 && bar->maximum() == 1000 && bar->value() == 850);

  // Indeterminate switches range to `0..0` (native Qt indeterminate animation).
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 1u);
  flush(host);
  NV_CHECK(bar->minimum() == 0 && bar->maximum() == 0);
  const auto a11y_ind = widget.accessibilityInfoForNodeId(kProg);
  NV_CHECK(a11y_ind.has_value() && a11y_ind->busy && std::isnan(a11y_ind->value_now));

  // Timer interval restores `0..1000` range with computed fraction step.
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_INDETERMINATE, 0u);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
  w.set_i64(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TIMER_END_S, 2000000000LL);
  w.set(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u);
  flush(host);
  NV_CHECK(bar->minimum() == 0 && bar->maximum() == 1000);
  NV_CHECK(bar->value() > 0 && bar->value() < 1000);

  // Visual child remounts to child-deferral container; `display: none` remounts back to `QProgressBar`.
  text_node(w, kChild, "Custom");
  const uint32_t prog_kids[] = {kChild};
  w.set_children(kProg, prog_kids);
  flush(host);
  QWidget* deferred = widget.nativeWidgetForNodeId(kProg);
  NV_CHECK(deferred != nullptr && qobject_cast<QProgressBar*>(deferred) == nullptr);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QProgressBar*>(widget.nativeWidgetForNodeId(kProg)) != nullptr);
}
#endif

}  // namespace

void nv_test_qt_toggle_progress() {
#if NV_MOD_TOGGLE
  test_qt_widget_toggle_behavior();
#endif
#if NV_MOD_PROGRESS
  test_qt_widget_progress_behavior();
#endif
}
