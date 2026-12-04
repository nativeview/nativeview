// Qt Widgets top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a
// clipped parent, modal inertness (content stays enabled, hidden from accessibility, input blocked
// by the scrim, Tab trapped), focus restore to the opener, scrim color from the item, keep-alive
// close / reopen, Escape forwarded as a plain key (the runtime's close request, never a host
// close), and pointer-down light dismiss (modal swallows, popover lets through, anchor excluded).
#include "NveQtWidgetInternal.hpp"
#include "nve_host_modules.generated.h"
#include "qt_test_helpers.hpp"

#include <nve/host/testing/top_layer_scene.hpp>

#include <cstdio>

#include <QAccessible>
#include <QKeyEvent>
#include <QLineEdit>

namespace {

using namespace nve::qt;
using namespace nve::qt::test;
namespace h = nve::host;
using S = h::testing::TopLayerScene;

size_t key_downs(const ScriptedApp& app, std::string_view key) {
  size_t n = 0u;
  for (const auto& e : app.events) {
    n += e.ev.table == NVE_TABLE_INTERACTION && e.ev.event == NVE_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
  }
  return n;
}

/// A real press: delivered to the child under `p` (owner coordinates), like the window system.
void press_at(NveQtWidget& widget, QPointF p) {
  QWidget* target = widget.childAt(p.toPoint());
  if (target == nullptr) target = &widget;
  click(target, target->mapFrom(&widget, p));
}

bool a11y_invisible(QWidget* w) {
  QAccessibleInterface* iface = QAccessible::queryAccessibleInterface(w);
  return iface != nullptr && iface->state().invisible;
}

void press_escape(NveQtWidget& widget) {
  QWidget* target = widget.focusWidget() != nullptr ? widget.focusWidget() : &widget;
  QKeyEvent esc(QEvent::KeyPress, Qt::Key_Escape, Qt::NoModifier);
  QApplication::sendEvent(target, &esc);
}

void test_widget_top_layer_contract() {
  ScriptedApp app;
  S::mount(app.w);
#if NVE_MOD_TEXT_INPUT
  (void)app.w.set_str(S::kField, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "draft");
#endif
  NveQtWidget widget(QtHostConfig{.width = 640.0f, .height = 420.0f});
  nve::host_modules::register_component_plugins(widget.host());
  NVE_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  // Closed: realized (keep-alive), nested in its scene parent and hidden.
  QWidget* modal_w = widget.nativeWidgetForNodeId(S::kModal);
  QWidget* field_w = widget.nativeWidgetForNodeId(S::kField);
  QWidget* trigger_w = widget.nativeWidgetForNodeId(S::kTrigger);
  NVE_CHECK(modal_w != nullptr && field_w != nullptr && trigger_w != nullptr);
  NVE_CHECK(modal_w->parentWidget() != nullptr && modal_w->parentWidget() != &widget && !modal_w->isVisible());
  NVE_CHECK(!widget.hasOpenModalOverlay() && !widget.isBackgroundInert());
  trigger_w->setFocus(Qt::OtherFocusReason);
  NVE_CHECK(widget.focusWidget() == trigger_w);

  // Open: portal onto the owner, scrim with the item's color, inert (not disabled) content,
  // focus moved into the modal.
  S::set_modal(app.w, S::kModalOpen);
  flush(widget.host());
  NVE_CHECK(widget.nativeWidgetForNodeId(S::kModal) == modal_w && modal_w->parentWidget() == &widget);
  NVE_CHECK(widget.hasOpenModalOverlay() && widget.isBackgroundInert());
  NVE_CHECK(widget.contentRootWidget()->isEnabled() && trigger_w->isEnabled());
  NVE_CHECK(a11y_invisible(trigger_w) && !a11y_invisible(field_w));
  const std::optional<QColor> scrim = widget.scrimColorAt(0u);
  NVE_CHECK(scrim.has_value() && *scrim == QColor(0, 0, 255, 128));
  QWidget* in_modal = widget.focusWidget();
  NVE_CHECK(in_modal != nullptr && modal_w->isAncestorOf(in_modal));
  // Tab cycles within the modal.
  for (int i = 0; i < 3; ++i) {
    QKeyEvent tab(QEvent::KeyPress, Qt::Key_Tab, Qt::NoModifier);
    QApplication::sendEvent(widget.focusWidget(), &tab);
    NVE_CHECK(widget.focusWidget() != nullptr && modal_w->isAncestorOf(widget.focusWidget()));
  }

  // Escape is a plain key; without CLOSE_ON_ESCAPE the modal swallows the close request.
  app.events.clear();
  press_escape(widget);
  NVE_CHECK(key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  S::set_modal(app.w, S::kModalOpen | NVE_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(widget.host());
  app.events.clear();
  press_escape(widget);
  NVE_CHECK(key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u && app.close_count() == 1u);

  // Pointer down on the backdrop light-dismisses the modal; the press never reaches the content.
  app.events.clear();
  press_at(widget, QPointF(630.0, 410.0));  // the backdrop corner
  NVE_CHECK(app.close_count(S::kModal) == 1u && app.count(NVE_INTERACTION_EVENT_PRESS) == 0u);

  // Close: kept alive, nested in its scene parent and hidden, content interactive again, focus
  // back on the opener.
  S::set_modal(app.w, 0u);
  flush(widget.host());
  spin();
  NVE_CHECK(widget.nativeWidgetForNodeId(S::kModal) == modal_w && modal_w->parentWidget() != nullptr);
  NVE_CHECK(modal_w->parentWidget() != &widget && !modal_w->isVisible());
  NVE_CHECK(widget.nativeWidgetForNodeId(S::kField) == field_w);
#if NVE_MOD_TEXT_INPUT
  NVE_CHECK(static_cast<QLineEdit*>(field_w)->text() == QStringLiteral("draft"));
#endif
  NVE_CHECK(!widget.hasOpenModalOverlay() && !widget.isBackgroundInert() && !a11y_invisible(trigger_w));
  NVE_CHECK(widget.focusWidget() == trigger_w);
  NVE_CHECK(!widget.scrimColorAt(0u).has_value());

  // Reopen: the very same widgets.
  S::set_modal(app.w, S::kModalOpen);
  flush(widget.host());
  NVE_CHECK(widget.nativeWidgetForNodeId(S::kField) == field_w && modal_w->parentWidget() == &widget);
  S::set_modal(app.w, 0u);
  flush(widget.host());

  // Popover: no scrim, nothing inert; a press on its anchor keeps it, one elsewhere closes it and
  // still reaches what is under it.
  S::set_popover(app.w, NVE_OVERLAY_FLAGS_OPEN | NVE_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(widget.host());
  NVE_CHECK(widget.topLayerCount() == 1u && !widget.isBackgroundInert() && !widget.scrimColorAt(0u).has_value());
  NVE_CHECK(!a11y_invisible(widget.nativeWidgetForNodeId(S::kPopover)));  // a non-modal popover is never inert
  app.events.clear();
  press_at(widget, QPointF(10.0, 10.0));  // the trigger: the popover's anchor
  NVE_CHECK(app.close_count() == 0u && app.count(NVE_INTERACTION_EVENT_PRESS, S::kTrigger) == 1u);
  press_at(widget, QPointF(95.0, 55.0));  // inside the clip, off the trigger
  NVE_CHECK(app.close_count(S::kPopover) == 1u);
  widget.hide();
}

void test_widget_modal_focus_contract() {
  ScriptedApp app;
  S::mount(app.w);
  S::mount_nested(app.w);
  NveQtWidget widget(QtHostConfig{.width = 640.0f, .height = 420.0f});
  nve::host_modules::register_component_plugins(widget.host());
  NVE_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();
  // The focused node: the scene node whose widget holds (or contains) Qt focus.
  const auto focused = [&]() -> uint32_t {
    for (const QWidget* fw = widget.focusWidget(); fw != nullptr && fw != &widget; fw = fw->parentWidget()) {
      for (const uint32_t id : {S::kTrigger, S::kModal, S::kModalBtn, S::kField, S::kInner, S::kInnerBtn, S::kMenu,
                                S::kMenuBtn}) {
        if (widget.nativeWidgetForNodeId(id) == fw) return id;
      }
    }
    return 0u;
  };
  const char* failed = S::modal_focus_contract(
      app.w,
      [&] {
        flush(widget.host());
        spin();
      },
      focused, [&](uint32_t node) { widget.nativeWidgetForNodeId(node)->setFocus(Qt::OtherFocusReason); });
  if (failed != nullptr) std::fprintf(stderr, "qt widget modal focus contract: %s\n", failed);
  NVE_CHECK(failed == nullptr);
  widget.hide();
}

}  // namespace

void nve_test_qt_widget_top_layer() {
  test_widget_top_layer_contract();
  test_widget_modal_focus_contract();
}
