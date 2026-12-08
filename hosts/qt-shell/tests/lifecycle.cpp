// Qt Widgets host lifecycle, live kitchen-sink dylib smoke, container child unparenting, and
// shadow alignment fast-path tests (split from `basic.cpp` to maintain file-size headroom).
#include <nv/qt/widget_internal.hpp>
#include "helpers.hpp"

#include <cmath>
#include <cstdlib>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void test_live_kitchen_sink_if_configured() {
  const char* path = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (path == nullptr || *path == '\0') return;
  NvQtWidget widget(QtHostConfig{.surface_id = 1u, .width = 1280.0f, .height = 800.0f});
  QtHost& host = widget.host();
  nv::host::ModuleError err = nv::host::ModuleError::None;
  std::string msg;
  NV_CHECK(host.load_dylib(path, &err, &msg) && err == nv::host::ModuleError::None);
  NV_CHECK(host.is_loaded() && widget.viewCount() > 10u);

  const auto labels = [&] {
    std::vector<NvQtNodeWidget*> out;
    const auto walk = [&](auto& self, QObject* o) -> void {
      if (auto* f = dynamic_cast<NvQtNodeWidget*>(o); f != nullptr && f->content() == NodeContent::Text) out.push_back(f);
      for (QObject* c : o->children()) self(self, c);
    };
    walk(walk, &widget);
    return out;
  };
  const auto has_node_children = [](const QWidget* w) {
    for (const QObject* c : w->children()) {
      if (c->property(kNodeIdProperty).isValid()) return true;
    }
    return false;
  };
  const auto find_label = [&](std::string_view text) -> NvQtNodeWidget* {
    for (NvQtNodeWidget* f : labels()) {
      if (f->text().toStdString() == text) return f;
    }
    return nullptr;
  };
  const auto pressable = [&](QWidget* w) -> uint32_t {
    for (; w != nullptr && w != &widget; w = w->parentWidget()) {
      const uint32_t id = widget.nodeIdForNativeWidget(w);
      if (id != 0u && widget.accessibilityInfoForNodeId(id)->activatable) return id;
    }
    return 0u;
  };

  NV_CHECK(find_label("NV Kitchen Sink") != nullptr && find_label("Count: 0") != nullptr);
  size_t measured = 0u;
  for (NvQtNodeWidget* l : labels()) {
    NV_CHECK(!has_node_children(l));
    if (!l->isVisibleTo(&widget) || l->text().isEmpty()) continue;
    NV_CHECK(l->width() > 0 && l->height() >= 10);
    ++measured;
  }
  NV_CHECK(measured > 10u);
  const uint32_t inc = pressable(find_label("Increment +"));
  const uint32_t reset = pressable(find_label("Reset"));
  NV_CHECK(inc != 0u && reset != 0u && inc != reset);
  click(widget.nativeWidgetForNodeId(inc), QPointF(3.0, 3.0));
  NV_CHECK(find_label("Count: 1") != nullptr);
  NV_CHECK(host.simulate_press(inc) && find_label("Count: 2") != nullptr);
  NV_CHECK(host.simulate_press(reset) && find_label("Count: 0") != nullptr);
  for (int i = 0; i < 3; ++i) NV_CHECK(host.simulate_press(inc));
  NV_CHECK(find_label("Count: 3") != nullptr);

  const size_t views = widget.viewCount();
  NvQtNodeWidget* count = find_label("Count: 3");
  NV_CHECK(host.reload_dylib(path, &err, &msg));
  NV_CHECK(find_label("Count: 3") == count && widget.viewCount() == views);
  spin();
}

/// `QObject::children()` is a live list: walks that unparent children must snapshot it.
void test_containers_release_every_child() {
  constexpr uint32_t kP = 2u, kQ = 3u;
  const uint32_t p_kids[] = {4u, 5u, 6u};
  const uint32_t q_kids[] = {7u, 8u, 9u};
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  for (uint32_t id = kP; id <= 9u; ++id) {
    w.create(id);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(20.0f));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(20.0f));
    w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  }
  w.set_children(kP, p_kids);
  w.set_children(kQ, q_kids);
  const uint32_t top[] = {kP, kQ};
  w.set_children(1u, top);
  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 200.0f});
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();
  QWidget* const p_widget = widget.nativeWidgetForNodeId(kP);
  for (const uint32_t id : p_kids) NV_CHECK(widget.nativeWidgetForNodeId(id)->parentWidget() == p_widget);

  // Frame 2: drop P's children & remove Q while Q's children move to root (must snapshot QObject::children()).
  w.set_children(kP, std::span<const uint32_t>());
  w.remove(kQ);
  const uint32_t moved[] = {kP, 7u, 8u, 9u};
  w.set_children(1u, moved);
  flush(widget.host());
  spin();
  for (const uint32_t id : p_kids) {
    const QWidget* kid = widget.nativeWidgetForNodeId(id);
    NV_CHECK(kid == nullptr || (kid->parentWidget() != p_widget && !kid->isVisible()));
  }
  for (const uint32_t id : q_kids) {
    const QWidget* kid = widget.nativeWidgetForNodeId(id);
    NV_CHECK(kid != nullptr && kid->parentWidget() == widget.contentRootWidget() && kid->isVisible());
  }
  // Frame 3: re-attach & touch every child (a widget deleted under a live view would fault under ASan).
  w.set_children(kP, p_kids);
  for (uint32_t id = 4u; id <= 9u; ++id) w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  flush(widget.host());
  spin();
  for (const uint32_t id : p_kids) NV_CHECK(widget.nativeWidgetForNodeId(id)->parentWidget() == p_widget);
  for (const uint32_t id : q_kids) NV_CHECK(widget.nativeWidgetForNodeId(id)->isVisible());
}

void test_shadow_alignment_and_fast_paths() {
  NodePaint np;
  np.visual.shadows = {{300.0f, 300.0f, 100.0f, 40.0f, h::rgba(0, 0, 0, 0), false},
                       {2.0f, 5.0f, 0.0f, 0.0f, h::rgba(0, 0, 0, 255), false}};
  NV_CHECK(np.paints_only_background() && outer_shadow_margins(np.visual.shadows) == QMarginsF(0.0, 0.0, 2.0, 5.0));
  np.visual.shadows.push_back({0.0f, 0.0f, 4.0f, 0.0f, h::rgba(0, 0, 0, 255), true});
  NV_CHECK(!np.paints_only_background());
  const ShadowCanvas frac = shadow_canvas(QSizeF(10.1, 10.1), 1.0);
  NV_CHECK(frac.logical_rect(QPointF(2.0, 3.0)) == QRectF(2.0, 3.0, 11.0, 11.0));
  const ShadowCanvas clamped = shadow_canvas(QSizeF(100000.0, 10.0), 1.0);
  const QRectF cr = clamped.logical_rect(QPointF());
  NV_CHECK(std::abs(cr.width() * clamped.scale - clamped.image.width()) < 1e-6 &&
           std::abs(cr.height() * clamped.scale - clamped.image.height()) < 1e-6);
}

}  // namespace

void nv_test_qt_lifecycle() {
  test_live_kitchen_sink_if_configured();
  test_containers_release_every_child();
  test_shadow_alignment_and_fast_paths();
}
