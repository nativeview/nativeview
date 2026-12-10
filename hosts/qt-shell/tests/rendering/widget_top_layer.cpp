// Qt Widgets top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a
// clipped parent, modal inertness (content stays enabled, hidden from accessibility, input blocked
// by the scrim, Tab trapped), focus restore to the opener, scrim color from the item, keep-alive
// close / reopen, Escape forwarded as a plain key (the runtime's close request, never a host
// close), and pointer-down light dismiss (modal swallows, popover lets through, anchor excluded).
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/host/testing/top_layer_scene.hpp>

#include <cstdio>

#include <QAccessible>
#include <QGraphicsColorizeEffect>
#include <QKeyEvent>
#include <QLineEdit>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
using S = h::testing::TopLayerScene;

size_t key_downs(const ScriptedApp& app, std::string_view key) {
  size_t n = 0u;
  for (const auto& e : app.events) {
    n += e.ev.table == NV_TABLE_INTERACTION && e.ev.event == NV_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
  }
  return n;
}

/// A real press: delivered to the child under `p` (owner coordinates), like the window system.
void press_at(NvQtWidget& widget, QPointF p) {
  QWidget* target = widget.childAt(p.toPoint());
  if (target == nullptr) target = &widget;
  click(target, target->mapFrom(&widget, p));
}

bool a11y_invisible(QWidget* w) {
  QAccessibleInterface* iface = QAccessible::queryAccessibleInterface(w);
  return iface != nullptr && iface->state().invisible;
}

void press_escape(NvQtWidget& widget) {
  QWidget* target = widget.focusWidget() != nullptr ? widget.focusWidget() : &widget;
  QKeyEvent esc(QEvent::KeyPress, Qt::Key_Escape, Qt::NoModifier);
  QApplication::sendEvent(target, &esc);
}

void test_widget_top_layer_contract() {
  ScriptedApp app;
  S::mount(app.w);
#if NV_MOD_TEXT_INPUT
  (void)app.w.set_str(S::kField, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "draft");
#endif
  NvQtWidget widget(QtHostConfig{.width = 640.0f, .height = 420.0f});
  nv::host_modules::register_component_plugins(widget.host());
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  // Closed: realized (keep-alive), nested in its scene parent and hidden.
  QWidget* modal_w = widget.nativeWidgetForNodeId(S::kModal);
  QWidget* field_w = widget.nativeWidgetForNodeId(S::kField);
  QWidget* trigger_w = widget.nativeWidgetForNodeId(S::kTrigger);
  NV_CHECK(modal_w != nullptr && field_w != nullptr && trigger_w != nullptr);
  NV_CHECK(modal_w->parentWidget() != nullptr && modal_w->parentWidget() != &widget && !modal_w->isVisible());
  NV_CHECK(!widget.hasOpenModalOverlay() && !widget.isBackgroundInert());
  trigger_w->setFocus(Qt::OtherFocusReason);
  NV_CHECK(widget.focusWidget() == trigger_w);

  // Open: portal onto the owner, scrim with the item's color, inert (not disabled) content,
  // focus moved into the modal.
  S::set_modal(app.w, S::kModalOpen);
  flush(widget.host());
  NV_CHECK(widget.nativeWidgetForNodeId(S::kModal) == modal_w && modal_w->parentWidget() == &widget);
  NV_CHECK(widget.hasOpenModalOverlay() && widget.isBackgroundInert());
  NV_CHECK(widget.contentRootWidget()->isEnabled() && trigger_w->isEnabled());
  NV_CHECK(a11y_invisible(trigger_w) && !a11y_invisible(field_w));
  const std::optional<QColor> scrim = widget.scrimColorAt(0u);
  NV_CHECK(scrim.has_value() && *scrim == QColor(0, 0, 255, 128));
  QWidget* in_modal = widget.focusWidget();
  NV_CHECK(in_modal != nullptr && modal_w->isAncestorOf(in_modal));
  // Tab cycles within the modal.
  for (int i = 0; i < 3; ++i) {
    QKeyEvent tab(QEvent::KeyPress, Qt::Key_Tab, Qt::NoModifier);
    QApplication::sendEvent(widget.focusWidget(), &tab);
    NV_CHECK(widget.focusWidget() != nullptr && modal_w->isAncestorOf(widget.focusWidget()));
  }

  // Escape is a plain key; without CLOSE_ON_ESCAPE the modal swallows the close request.
  app.events.clear();
  press_escape(widget);
  NV_CHECK(key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  S::set_modal(app.w, S::kModalOpen | NV_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(widget.host());
  app.events.clear();
  press_escape(widget);
  NV_CHECK(key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u && app.close_count() == 1u);

  // Pointer down on the backdrop light-dismisses the modal; the press never reaches the content.
  app.events.clear();
  press_at(widget, QPointF(630.0, 410.0));  // the backdrop corner
  NV_CHECK(app.close_count(S::kModal) == 1u && app.count(NV_INTERACTION_EVENT_PRESS) == 0u);

  // Close: kept alive, nested in its scene parent and hidden, content interactive again, focus
  // back on the opener.
  S::set_modal(app.w, 0u);
  flush(widget.host());
  spin();
  NV_CHECK(widget.nativeWidgetForNodeId(S::kModal) == modal_w && modal_w->parentWidget() != nullptr);
  NV_CHECK(modal_w->parentWidget() != &widget && !modal_w->isVisible());
  NV_CHECK(widget.nativeWidgetForNodeId(S::kField) == field_w);
#if NV_MOD_TEXT_INPUT
  NV_CHECK(static_cast<QLineEdit*>(field_w)->text() == QStringLiteral("draft"));
#endif
  NV_CHECK(!widget.hasOpenModalOverlay() && !widget.isBackgroundInert() && !a11y_invisible(trigger_w));
  NV_CHECK(widget.focusWidget() == trigger_w);
  NV_CHECK(!widget.scrimColorAt(0u).has_value());

  // Reopen: the very same widgets.
  S::set_modal(app.w, S::kModalOpen);
  flush(widget.host());
  NV_CHECK(widget.nativeWidgetForNodeId(S::kField) == field_w && modal_w->parentWidget() == &widget);
  S::set_modal(app.w, 0u);
  flush(widget.host());

  // Popover: no scrim, nothing inert; a press on its anchor keeps it, one elsewhere closes it and
  // still reaches what is under it.
  S::set_popover(app.w, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(widget.host());
  NV_CHECK(widget.topLayerCount() == 1u && !widget.isBackgroundInert() && !widget.scrimColorAt(0u).has_value());
  NV_CHECK(!a11y_invisible(widget.nativeWidgetForNodeId(S::kPopover)));  // a non-modal popover is never inert
  app.events.clear();
  press_at(widget, QPointF(10.0, 10.0));  // the trigger: the popover's anchor
  NV_CHECK(app.close_count() == 0u && app.count(NV_INTERACTION_EVENT_PRESS, S::kTrigger) == 1u);
  press_at(widget, QPointF(95.0, 55.0));  // inside the clip, off the trigger
  NV_CHECK(app.close_count(S::kPopover) == 1u);
  widget.hide();
}

bool dark(const QColor& c) { return c.red() < 60 && c.green() < 60 && c.blue() < 60; }

// An open overlay root's `nv.transform` carries its outer shadow along (the shadow widget's pivot
// follows its top-layer position, on open and while the transform animates), and an untransformed
// opaque node never drops an effect it does not own.
void test_widget_transformed_overlay_shadow() {
  ScriptedApp app;
  S::mount(app.w);
  app.w.set(S::kModal, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(22, 163, 74));
  const h::BoxShadow shadow{0.0f, 12.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false};
  app.w.define_resource(60u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&shadow, 1u)));
  app.w.set(S::kModal, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 60u);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 180.0f);
  NvQtWidget widget(QtHostConfig{.width = 640.0f, .height = 420.0f});
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();
  QWidget* trigger_w = widget.nativeWidgetForNodeId(S::kTrigger);
  auto* foreign = new QGraphicsColorizeEffect(trigger_w);
  trigger_w->setGraphicsEffect(foreign);

  // Opened (no scrim) rotated by 180deg: the shadow 12pt below the box paints 12pt above it.
  S::set_modal(app.w, NV_OVERLAY_FLAGS_OPEN);
  flush(widget.host());
  spin();
  QWidget* modal = widget.nativeWidgetForNodeId(S::kModal);
  NV_CHECK(modal != nullptr && modal->parentWidget() == &widget);
  QRect box = modal->geometry();
  NV_CHECK(box.width() == 200 && box.height() == 120 && box.top() > 20 && box.left() > 200);
  const auto shadow_above = [&](bool above) {
    const QImage img = render(&widget);
    NV_CHECK(same_rgb(pixel(img, box.center().x(), box.center().y()), 22, 163, 74, 8));
    NV_CHECK(dark(pixel(img, box.center().x(), box.top() - 6)) == above);
    NV_CHECK(dark(pixel(img, box.center().x(), box.bottom() + 7)) == !above);
  };
  shadow_above(true);

  // Animating the open overlay's transform (geometry-only syncs, the overlay list unchanged):
  // identity drops the shadow below again, a second half-turn lifts it above.
  for (const float deg : {0.0f, 180.0f, 0.0f}) {
    app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, deg);
    flush(widget.host());
    spin();
    shadow_above(deg != 0.0f);
  }
  // A layout-only resize of the rotated open overlay re-centers it: the shadow's pivot follows.
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 180.0f);
  flush(widget.host());
  S::size(app.w, S::kModal, 240.0f, 100.0f);
  flush(widget.host());
  spin();
  box = modal->geometry();
  NV_CHECK(box.width() == 240 && box.height() == 100);
  shadow_above(true);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
  // ...and a translation moves box and shadow together.
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, -200.0f);
  flush(widget.host());
  spin();
  const QImage img = render(&widget);
  NV_CHECK(same_rgb(pixel(img, box.center().x() - 200, box.center().y()), 22, 163, 74, 8));
  NV_CHECK(dark(pixel(img, box.center().x() - 200, box.bottom() + 7)));
  NV_CHECK(!dark(pixel(img, box.center().x(), box.bottom() + 7)));

  // The trigger re-synced its (identity, opaque) layer effect along the way: the app's own
  // effect survives.
  app.w.set(S::kTrigger, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(200, 0, 0));
  size_node(app.w, S::kTrigger, 90.0f, 24.0f);
  flush(widget.host());
  NV_CHECK(trigger_w->graphicsEffect() == foreign);
  widget.hide();
}

}  // namespace

void nv_test_qt_widget_top_layer() {
  test_widget_top_layer_contract();
  test_widget_transformed_overlay_shadow();
}
