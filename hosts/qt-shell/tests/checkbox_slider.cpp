// Qt Widgets `nv.checkbox` (`QCheckBox` tristate) and `nv.slider` (`QSlider`) native-view runtime tests:
//   - real `QCheckBox` (`isTristate() == true`), tri-state sync (`Unchecked`/`Checked`/`PartiallyChecked`)
//     with 0 spurious presses, controlled `nextCheckState()` + `consume_raw_pointer_release()`,
//     `QPalette::Accent` tint, typography reset, ancestor disabled, and focusable child deferral
//   - real `QSlider` (`0..10000` mapped range), horizontal/vertical orientation, `QSignalBlocker`
//     programmatic sync (0 spurious events), `valueChanged` -> `NV_SLIDER_EVENT_CHANGE` (`f32` bits),
//     `sliderReleased` -> `NV_SLIDER_EVENT_COMMIT`, a11y range/orientation, disabled, and child deferral
#include <nv/qt/widget_internal.hpp>
#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

#include <QCheckBox>
#include <QCoreApplication>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPalette>
#include <QSlider>
#include <QtGlobal>

#include <cmath>

namespace {

#if NV_MOD_CHECKBOX || NV_MOD_SLIDER
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
#endif

#if NV_MOD_CHECKBOX
void test_qt_widget_checkbox_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kCb = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kCb);
  size_node(w, kParent, 240.0f, 80.0f);
  size_node(w, kCb, 160.0f, 32.0f);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_UNCHECKED);
  (void)w.set_str(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_LABEL, "Accept terms");
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_TINT, h::rgba(37, 99, 235));
  subscribe(w, kCb, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kCb};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(240, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* cb = qobject_cast<QCheckBox*>(widget.nativeWidgetForNodeId(kCb));
  NV_CHECK(cb != nullptr && cb->isTristate());
  NV_CHECK(cb->checkState() == Qt::Unchecked && cb->isEnabled());
  NV_CHECK(cb->text() == QStringLiteral("Accept terms"));
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
  NV_CHECK(cb->palette().color(QPalette::Accent) == QColor(37, 99, 235));
#endif

  // Programmatic tri-state sync (`Checked`, `PartiallyChecked`) without spurious presses.
  const size_t before_sync = app.events.size();
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
  flush(host);
  NV_CHECK(cb->checkState() == Qt::Checked && app.events.size() == before_sync);
  NV_CHECK(widget.accessibilityInfoForNodeId(kCb)->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE));

  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_INDETERMINATE);
  flush(host);
  NV_CHECK(cb->checkState() == Qt::PartiallyChecked && app.events.size() == before_sync);
  NV_CHECK(widget.accessibilityInfoForNodeId(kCb)->checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_MIXED));

  const auto count_presses = [&](size_t from) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kCb && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
        ++n;
      }
    }
    return n;
  };

  // Controlled click: dispatches Press once and preserves `Qt::PartiallyChecked` when Rust rejects.
  const size_t before_click = app.events.size();
  cb->click();
  NV_CHECK(count_presses(before_click) == 1u);
  NV_CHECK(cb->checkState() == Qt::PartiallyChecked);

  // Real QMouseEvent press/release dispatches exactly 1 Press (no double-fire).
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
  NV_CHECK(cb->checkState() == Qt::PartiallyChecked);

  // Ancestor disabled + direct disabled.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(!cb->isEnabled());
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(cb->isEnabled());

  // Visual child remounts to focusable child-deferral container; Space activates; `display: none` restores `QCheckBox`.
  text_node(w, kChild, "Custom");
  const uint32_t cb_kids[] = {kChild};
  w.set_children(kCb, cb_kids);
  flush(host);
  QWidget* deferred = widget.nativeWidgetForNodeId(kCb);
  NV_CHECK(deferred != nullptr && qobject_cast<QCheckBox*>(deferred) == nullptr &&
           deferred->focusPolicy() != Qt::NoFocus);
  const size_t before_space = app.events.size();
  QKeyEvent space_ev(QEvent::KeyPress, Qt::Key_Space, Qt::NoModifier, QStringLiteral(" "));
  QCoreApplication::sendEvent(deferred, &space_ev);
  NV_CHECK(count_presses(before_space) == 1u);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QCheckBox*>(widget.nativeWidgetForNodeId(kCb)) != nullptr);
}
#endif

#if NV_MOD_SLIDER
void test_qt_widget_slider_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSl = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kSl);
  size_node(w, kParent, 240.0f, 80.0f);
  size_node(w, kSl, 160.0f, 28.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 25.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_STEP, 5.0f);
  (void)w.set_str(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_LABEL, "Volume");
  w.set(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_TINT, h::rgba(37, 99, 235));
  w.set_events(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_EVENTS_WORD,
               NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kSl};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(240, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* sl = qobject_cast<QSlider*>(widget.nativeWidgetForNodeId(kSl));
  NV_CHECK(sl != nullptr);
  NV_CHECK(sl->orientation() == Qt::Horizontal && sl->minimum() == 0 && sl->maximum() == 10000);
  NV_CHECK(sl->value() == 2500 && sl->isEnabled());
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
  NV_CHECK(sl->palette().color(QPalette::Accent) == QColor(37, 99, 235));
#endif

  const auto a11y0 = widget.accessibilityInfoForNodeId(kSl);
  NV_CHECK(a11y0.has_value() && a11y0->role == QAccessible::Slider && a11y0->label == QStringLiteral("Volume") &&
           std::fabs(a11y0->value_now - 25.0f) < 1e-4f &&
           a11y0->orientation == static_cast<uint8_t>(NV_ARIA_ORIENTATION_HORIZONTAL));

  // Programmatic sync uses QSignalBlocker -> 0 spurious events.
  const size_t before_sync = app.events.size();
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 50.0f);
  flush(host);
  NV_CHECK(sl->value() == 5000 && app.events.size() == before_sync);

  // User valueChanged quantizes `6300` (63.0) -> `65.0` and emits `NV_SLIDER_EVENT_CHANGE`.
  const size_t before_change = app.events.size();
  sl->setValue(6300);
  bool saw_change = false;
  for (size_t i = before_change; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSl && app.events[i].ev.table == NV_TABLE_SLIDER_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_SLIDER_EVENT_CHANGE)) {
      const auto v = nv::slider::decode_f32_bits(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 65.0f) < 1e-4f);
      saw_change = true;
    }
  }
  NV_CHECK(saw_change);

  // `sliderReleased()` emits `NV_SLIDER_EVENT_COMMIT` with `65.0f`.
  const size_t before_commit = app.events.size();
  emit sl->sliderReleased();
  bool saw_commit = false;
  for (size_t i = before_commit; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSl && app.events[i].ev.table == NV_TABLE_SLIDER_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_SLIDER_EVENT_COMMIT)) {
      const auto v = nv::slider::decode_f32_bits(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 65.0f) < 1e-4f);
      saw_commit = true;
    }
  }
  NV_CHECK(saw_commit);

  // Vertical orientation flips `QSlider::orientation()` and a11y orientation.
  w.set(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VERTICAL, 1u);
  flush(host);
  NV_CHECK(sl->orientation() == Qt::Vertical);
  NV_CHECK(widget.accessibilityInfoForNodeId(kSl)->orientation == static_cast<uint8_t>(NV_ARIA_ORIENTATION_VERTICAL));

  // Ancestor disabled propagates cleanly.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(!sl->isEnabled());
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(sl->isEnabled());

  // Child deferral remounts away from `QSlider`; `display: none` restores `QSlider`.
  text_node(w, kChild, "Thumb");
  const uint32_t sl_kids[] = {kChild};
  w.set_children(kSl, sl_kids);
  flush(host);
  NV_CHECK(qobject_cast<QSlider*>(widget.nativeWidgetForNodeId(kSl)) == nullptr);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QSlider*>(widget.nativeWidgetForNodeId(kSl)) != nullptr);
}
#endif

}  // namespace

void nv_test_qt_checkbox_slider() {
#if NV_MOD_CHECKBOX
  test_qt_widget_checkbox_behavior();
#endif
#if NV_MOD_SLIDER
  test_qt_widget_slider_behavior();
#endif
}
