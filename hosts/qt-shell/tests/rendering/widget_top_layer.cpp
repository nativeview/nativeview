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
#include <QScrollArea>
#include <QScrollBar>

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

// Qt Widgets pointer picking follows painted `nv.transform` (rotation, translation, scale, zero
// scale), and `scale > 1` re-rasterizes at oversampled resolution instead of upscaling a blurry
// 1x `QGraphicsEffect` pixmap.
void test_widget_transformed_picking_and_crisp_upscale() {
  constexpr uint32_t kRoot = 1u, kRotBox = 2u, kRotBtn = 3u, kScaledCard = 4u, kSharpStripe = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(kRoot);
  w.set(kRoot, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));

  // Rotated 90deg + translated (+100, 0) container at (20, 40, 80, 40):
  // center (60, 60) -> (160, 60), painted rect covers x=[140..180], y=[20..100].
  w.create(kRotBox);
  w.set(kRotBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(kRotBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(20.0f));
  w.set(kRotBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(40.0f));
  size_node(w, kRotBox, 80.0f, 40.0f);
  w.set_f32(kRotBox, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 100.0f);
  w.set_f32(kRotBox, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f);
  w.set(kRotBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(220, 38, 38));

  w.create(kRotBtn);
  w.set(kRotBtn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(kRotBtn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(10.0f));
  w.set(kRotBtn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(5.0f));
  size_node(w, kRotBtn, 60.0f, 30.0f);
  subscribe(w, kRotBtn, {NV_INTERACTION_EVENT_PRESS, NV_INTERACTION_EVENT_POINTER_ENTER, NV_INTERACTION_EVENT_POINTER_MOVE});
  w.set(kRotBtn, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(37, 99, 235));
  const uint32_t rot_kids[] = {kRotBtn};
  w.set_children(kRotBox, rot_kids);

  // Transformed scroll container (translated +140 X) to verify wheel retargeting at painted vs stale layout box.
  constexpr uint32_t kRotScroll = 6u, kRotScrollTall = 7u;
  w.create(kRotScroll);
  w.attach(kRotScroll, NV_TABLE_SCROLL_DESC);
  w.set(kRotScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  w.set(kRotScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(kRotScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(20.0f));
  w.set(kRotScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(110.0f));
  size_node(w, kRotScroll, 80.0f, 60.0f);
  w.set_f32(kRotScroll, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 140.0f);
  w.create(kRotScrollTall);
  size_node(w, kRotScrollTall, 80.0f, 240.0f);
  const uint32_t sc_kids[] = {kRotScrollTall};
  w.set_children(kRotScroll, sc_kids);

  // `scale(4, 4)` box (top-left origin at (240, 20), 20x20 -> painted 80x80 at 240..320, 20..100)
  // containing a crisp 10x20 black right half (painted 280..320): boundary at x=280 must stay
  // crisp (not blurred across 4px by upscaling a 1x pixmap).
  w.create(kScaledCard);
  w.set(kScaledCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(kScaledCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(240.0f));
  w.set(kScaledCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(20.0f));
  size_node(w, kScaledCard, 20.0f, 20.0f);
  w.set_f32(kScaledCard, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 4.0f);
  w.set_f32(kScaledCard, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 4.0f);
  w.set_f32(kScaledCard, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_X, 0.0f);
  w.set_f32(kScaledCard, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_Y, 0.0f);
  w.set(kScaledCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));

  w.create(kSharpStripe);
  w.set(kSharpStripe, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(kSharpStripe, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(10.0f));
  w.set(kSharpStripe, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(0.0f));
  size_node(w, kSharpStripe, 10.0f, 20.0f);
  w.set(kSharpStripe, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 0));
  const uint32_t scaled_kids[] = {kSharpStripe};
  w.set_children(kScaledCard, scaled_kids);

  const uint32_t root_kids[] = {kRotBox, kScaledCard, kRotScroll};
  w.set_children(kRoot, root_kids);

  NvQtWidget widget(QtHostConfig{.width = 400.0f, .height = 200.0f});
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  // Picking follows painted transform: painted wing (160, 40) hits kRotBtn, stale layout (50, 60) misses.
  NV_CHECK(widget.hitTestNode(QPointF(160.0, 40.0)) == kRotBtn);
  NV_CHECK(widget.hitTestNode(QPointF(160.0, 80.0)) == kRotBtn);
  NV_CHECK(widget.hitTestNode(QPointF(50.0, 60.0)) == 0u);
  // Real mouse press delivered to the window hits kRotBtn at painted coords and misses at layout coords.
  app.events.clear();
  press_at(widget, QPointF(160.0, 40.0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kRotBtn) == 1u);
  app.events.clear();
  press_at(widget, QPointF(50.0, 60.0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kRotBtn) == 0u);

  // Buttonless MouseMove (hover) hits kRotBtn at painted (160, 40) and ignores stale layout (50, 60).
  struct HoverSpy final : QObject {
    int enters = 0, leaves = 0, moves = 0;
    QPointF last_move;
    bool eventFilter(QObject*, QEvent* e) override {
      if (e->type() == QEvent::Enter) ++enters;
      else if (e->type() == QEvent::Leave) ++leaves;
      else if (e->type() == QEvent::MouseMove) { ++moves; last_move = static_cast<QMouseEvent*>(e)->position(); }
      return false;
    }
  } hover_spy;
  QWidget* rot_btn_w = widget.nativeWidgetForNodeId(kRotBtn);
  NV_CHECK(rot_btn_w != nullptr);
  rot_btn_w->installEventFilter(&hover_spy);
  app.events.clear();
  const auto send_move = [&](QPointF surface_pt) {
    QWidget* dst = widget.childAt(surface_pt.toPoint());
    if (dst == nullptr) dst = &widget;
    QMouseEvent mv(QEvent::MouseMove, dst->mapFrom(&widget, surface_pt), widget.mapToGlobal(surface_pt),
                   Qt::NoButton, Qt::NoButton, Qt::NoModifier);
    QApplication::sendEvent(dst, &mv);
  };
  send_move(QPointF(50.0, 60.0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER, kRotBtn) == 0u);
  NV_CHECK(hover_spy.enters == 0 && hover_spy.moves == 0);
  send_move(QPointF(160.0, 40.0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER, kRotBtn) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_MOVE, kRotBtn) >= 1u);
  NV_CHECK(hover_spy.enters == 1 && hover_spy.moves == 1 &&
           std::abs(hover_spy.last_move.x() - 10.0) < 1.0 && std::abs(hover_spy.last_move.y() - 15.0) < 1.0);
  send_move(QPointF(50.0, 60.0));
  NV_CHECK(hover_spy.leaves == 1);
  rot_btn_w->removeEventFilter(&hover_spy);

  // Wheel retargets to transformed scroll container at painted (200, 140) and ignores stale layout (60, 140).
  auto* scroll_area = widget.nativeWidgetForNodeId(kRotScroll)->findChild<QScrollArea*>();
  NV_CHECK(scroll_area != nullptr && scroll_area->verticalScrollBar()->value() == 0);
  const auto send_wheel = [&](QPointF surface_pt, int dy) {
    QWidget* dst = widget.childAt(surface_pt.toPoint());
    if (dst == nullptr) dst = &widget;
    QWheelEvent we(dst->mapFrom(&widget, surface_pt), widget.mapToGlobal(surface_pt),
                   QPoint(0, 0), QPoint(0, dy), Qt::NoButton, Qt::NoModifier, Qt::NoScrollPhase, false);
    QApplication::sendEvent(dst, &we);
  };
  send_wheel(QPointF(60.0, 140.0), -120);
  NV_CHECK(scroll_area->verticalScrollBar()->value() == 0);
  send_wheel(QPointF(200.0, 140.0), -120);
  NV_CHECK(scroll_area->verticalScrollBar()->value() > 0);

  // Oversampled scale(4, 4) re-rasterization: crisp white->black step at x=280 (no 4px blur ramp).
  const QImage img = render(&widget);
  NV_CHECK(same_rgb(pixel(img, 278, 60), 255, 255, 255, 8));
  NV_CHECK(same_rgb(pixel(img, 281, 60), 0, 0, 0, 8));
  NV_CHECK(same_rgb(pixel(img, 310, 60), 0, 0, 0, 8));

  // Singular scale(0, 1) makes subtree unpickable.
  w.set_f32(kRotBox, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 0.0f);
  flush(widget.host());
  spin();
  NV_CHECK(widget.hitTestNode(QPointF(160.0, 40.0)) == 0u);
  widget.hide();
}

// Cross-parent CSS `z_index` promotion in Qt Widgets (`WidgetStacking.cpp` + `nv/host/stacking.hpp`):
// TabBar(isolated SC) -> [Tab0 -> Label0(z=1, blue), Tab1 -> [Pill(tx=-100, red), Label1(z=1)]],
// plus real SC trapping (`opacity: 0.5`) and overflow-clip stop (`overflow: hidden`).
void test_widget_cross_parent_z_index_promotion() {
  constexpr uint32_t kRoot = 1u, kTabBar = 2u, kTab0 = 3u, kLabel0 = 4u, kTab1 = 5u, kPill = 6u,
                     kLabel1 = 7u, kScWrap = 8u, kTrapped = 9u, kClipWrap = 10u, kClipped = 11u;
  auto abs_box = [](h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height) {
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
    size_node(w, id, width, height);
  };
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  for (uint32_t id = kRoot; id <= kClipped; ++id) w.create(id);
  w.set(kRoot, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  abs_box(w, kTabBar, 20.0f, 20.0f, 200.0f, 40.0f);
  w.set(kTabBar, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
  abs_box(w, kTab0, 0.0f, 0.0f, 100.0f, 40.0f);
  abs_box(w, kLabel0, 10.0f, 5.0f, 80.0f, 30.0f);
  w.set(kLabel0, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u);
  w.set(kLabel0, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(37, 99, 235));
  abs_box(w, kTab1, 0.0f, 0.0f, 200.0f, 40.0f);
  abs_box(w, kPill, 0.0f, 0.0f, 100.0f, 40.0f);
  w.set(kPill, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(220, 38, 38));
  abs_box(w, kLabel1, 110.0f, 5.0f, 80.0f, 30.0f);
  w.set(kLabel1, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u);
  abs_box(w, kScWrap, 20.0f, 80.0f, 80.0f, 40.0f);
  w.set_f32(kScWrap, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.5f);
  abs_box(w, kTrapped, 10.0f, 5.0f, 60.0f, 30.0f);
  w.set(kTrapped, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 5u);
  abs_box(w, kClipWrap, 120.0f, 80.0f, 80.0f, 40.0f);
  w.set(kClipWrap, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  abs_box(w, kClipped, 10.0f, 5.0f, 60.0f, 30.0f);
  w.set(kClipped, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 3u);

  const uint32_t rk[] = {kTabBar, kScWrap, kClipWrap}, tbk[] = {kTab0, kTab1}, t0k[] = {kLabel0},
                 t1k[] = {kPill, kLabel1}, sck[] = {kTrapped}, clk[] = {kClipped};
  w.set_children(kRoot, rk); w.set_children(kTabBar, tbk); w.set_children(kTab0, t0k);
  w.set_children(kTab1, t1k); w.set_children(kScWrap, sck); w.set_children(kClipWrap, clk);

  NvQtWidget widget(QtHostConfig{.width = 320.0f, .height = 160.0f});
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show(); spin();

  QWidget* tabBar = widget.nativeWidgetForNodeId(kTabBar);
  QWidget* tab0 = widget.nativeWidgetForNodeId(kTab0);
  QWidget* label0 = widget.nativeWidgetForNodeId(kLabel0);
  QWidget* label1 = widget.nativeWidgetForNodeId(kLabel1);
  QWidget* scWrap = widget.nativeWidgetForNodeId(kScWrap);
  QWidget* trapped = widget.nativeWidgetForNodeId(kTrapped);
  QWidget* clipWrap = widget.nativeWidgetForNodeId(kClipWrap);
  QWidget* clipped = widget.nativeWidgetForNodeId(kClipped);
  NV_CHECK(label0->parentWidget() == tabBar && label1->parentWidget() == tabBar);
  NV_CHECK(trapped->parentWidget() == scWrap && clipped->parentWidget() == clipWrap);
  // Label0 (blue) renders and picks ABOVE sliding red Pill at (70, 40)!
  NV_CHECK(widget.hitTestNode(QPointF(70.0, 40.0)) == kLabel0);
  NV_CHECK(widget.hitTestNode(QPointF(25.0, 40.0)) == kPill);
  const QImage img = render(&widget);
  NV_CHECK(same_rgb(pixel(img, 70, 40), 37, 99, 235, 12));
  NV_CHECK(same_rgb(pixel(img, 25, 40), 220, 38, 38, 12));
  // Un-promoting: clearing Label0's z_index returns it to Tab0, and red Pill covers it.
  w.set_none(kLabel0, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX);
  flush(widget.host()); spin();
  NV_CHECK(label0->parentWidget() == tab0 && widget.hitTestNode(QPointF(70.0, 40.0)) == kPill);
  widget.hide();
}

}  // namespace

void nv_test_qt_widget_top_layer() {
  test_widget_top_layer_contract();
  test_widget_transformed_overlay_shadow();
  test_widget_transformed_picking_and_crisp_upscale();
  test_widget_cross_parent_z_index_promotion();
}
