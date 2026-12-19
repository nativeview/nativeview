// Allocation & copy-count regression guard for Qt (`NvQtWidget` and `NvQtQuickItem`) visual
// resource reconciliation (audit finding #18). Verifies that unchanged `box_shadows`, `clip_path`,
// `border_shape`, and `background_fill` resources perform zero vector reallocations/copies on
// steady-state dirty frames and still update accurately on resource change, republish, or clear.
#define NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS 1

#include <nv/qt/widget_internal.hpp>
#ifdef NV_QT_HAS_QUICK
#include <nv/qt/quick_internal.hpp>
#endif

#include <nv/host/core_resources.hpp>
#include <nv/host/testing/alloc_counter.hpp>
#include <nv/host/testing/scripted_app.hpp>

#include <QApplication>

#include <bit>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <vector>

namespace {

using namespace nv::qt;
namespace h = nv::host;
using h::testing::AllocScope;
using h::testing::ScriptedApp;

int g_failures = 0;
void check(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL qt reconcile_alloc.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}
#define CHECK(expr) check((expr), #expr, __LINE__)

void push_u32(std::vector<uint8_t>& out, uint32_t w) {
  for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
}
void push_f32(std::vector<uint8_t>& out, float f) { push_u32(out, std::bit_cast<uint32_t>(f)); }

std::vector<uint8_t> make_polygon_shape(uint32_t sides, float radius) {
  std::vector<uint8_t> b;
  push_u32(b, 2u);  // TAG_ROUNDED_POLYGON
  push_u32(b, sides);
  for (uint32_t i = 0u; i < sides; ++i) {
    const float t = static_cast<float>(i) / static_cast<float>(sides);
    push_f32(b, t);
    push_f32(b, 0.0f);
    push_f32(b, 1.0f - t);
    push_f32(b, 0.0f);
    push_f32(b, radius);
    push_f32(b, 0.5f);
  }
  return b;
}

std::vector<uint8_t> make_linear_gradient(uint32_t stops) {
  std::vector<uint8_t> b;
  push_u32(b, 1u);  // TAG_LINEAR
  push_f32(b, 45.0f);
  push_u32(b, stops);
  for (uint32_t i = 0u; i < stops; ++i) {
    push_f32(b, static_cast<float>(i) / static_cast<float>(stops > 1u ? stops - 1u : 1u));
    push_u32(b, h::rgba(static_cast<uint8_t>(40 + i * 40), 100, 220, 255));
  }
  return b;
}

constexpr uint32_t kNodes = 16u;
constexpr uint32_t kClipRes = 10u;
constexpr uint32_t kShapeRes = 11u;
constexpr uint32_t kShadowRes = 12u;
constexpr uint32_t kBgFillRes = 13u;

void populate_scene(h::Nv02Writer& w, const std::vector<uint8_t>& clip, const std::vector<uint8_t>& shape,
                    const std::vector<uint8_t>& shadows, const std::vector<uint8_t>& grad) {
  w.define_resource(kClipRes, h::kBoxShapeKind, clip);
  w.define_resource(kShapeRes, h::kBoxShapeKind, shape);
  w.define_resource(kShadowRes, h::kBoxShadowsKind, shadows);
  w.define_resource(kBgFillRes, h::kBackgroundFillKind, grad);

  w.create(1u);
  std::vector<uint32_t> kids;
  kids.reserve(kNodes);
  for (uint32_t i = 0u; i < kNodes; ++i) {
    const uint32_t id = 2u + i;
    kids.push_back(id);
    w.create(id);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(80.0f));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
    w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(30, 60, 90, 255));
    w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_CLIP_PATH, kClipRes);
    w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, kShapeRes);
    w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, kShadowRes);
    w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, kBgFillRes);
  }
  w.set_children(1u, kids);
}

void test_qt_widget_reconcile_alloc_and_lifecycle() {
  const auto clip = make_polygon_shape(6u, 6.0f);
  const auto shape = make_polygon_shape(8u, 6.0f);
  const h::BoxShadow sh[2] = {
      {0.0f, 4.0f, 12.0f, 0.0f, h::rgba(0, 0, 0, 80), false},
      {0.0f, 1.0f, 4.0f, 0.0f, h::rgba(0, 0, 0, 40), true},
  };
  const auto shadows = h::encode_box_shadows(sh);
  const auto grad = make_linear_gradient(4u);

  ScriptedApp app;
  populate_scene(app.w, clip, shape, shadows, grad);
  NvQtWidget widget(QtHostConfig{.width = 640.0f, .height = 480.0f});
  CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));

  auto* frame0 = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(2u));
  CHECK(frame0 != nullptr);
  if (frame0 == nullptr) return;
  CHECK(frame0->visual().clip_path_bytes == clip);
  CHECK(frame0->visual().border_shape_bytes == shape);
  CHECK(frame0->visual().shadows.size() == 2u);
  CHECK(frame0->visual().background_fill.has_value() && frame0->visual().background_fill->stops.size() == 4u);

  // Warm up one dirty opacity frame so layer effects and caches settle.
  for (uint32_t i = 0u; i < kNodes; ++i) app.w.set_f32(2u + i, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.9f);
  ScriptedApp::flush(widget.host());

  const uint8_t* const clip_ptr = frame0->visual().clip_path_bytes.data();
  const uint8_t* const shape_ptr = frame0->visual().border_shape_bytes.data();
  const h::BoxShadow* const sh_ptr = frame0->visual().shadows.data();
  const h::BackgroundFill::GradientStop* const grad_ptr = frame0->visual().background_fill->stops.data();

  // Steady-state dirty frames (opacity toggle, unchanged resource IDs): zero vector reallocations
  // and bounded allocations (only Qt's internal 1-per-node `QWidget::update()`/`QGraphicsEffect`
  // repaint scheduling, vs 5 * kNodes before when 4 resource vectors were copied per node).
  for (int iter = 0; iter < 6; ++iter) {
    const float op = (iter & 1) ? 0.85f : 0.95f;
    for (uint32_t i = 0u; i < kNodes; ++i) app.w.set_f32(2u + i, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, op);
    (void)widget.host().session().dispatch(ScriptedApp::flush_event(widget.host().surface_id()));
    AllocScope scope;
    const size_t touched = widget.host().pump();
    CHECK(touched == kNodes);
#if !NV_HOST_TEST_HAS_ASAN
    CHECK(scope.allocs() <= kNodes * 2u);
#endif
    CHECK(frame0->visual().clip_path_bytes.data() == clip_ptr);
    CHECK(frame0->visual().border_shape_bytes.data() == shape_ptr);
    CHECK(frame0->visual().shadows.data() == sh_ptr);
    CHECK(frame0->visual().background_fill->stops.data() == grad_ptr);
  }

  // Scalar visual change (border_width toggle while resources stay unchanged): `assign_box_visual`
  // must keep all four heap-backed vectors untouched on `NvQtNodeWidget`.
  for (int iter = 0; iter < 4; ++iter) {
    const float bw = (iter & 1) ? 1.0f : 3.0f;
    for (uint32_t i = 0u; i < kNodes; ++i) app.w.set_f32(2u + i, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, bw);
    ScriptedApp::flush(widget.host());
    CHECK(frame0->visual().clip_path_bytes.data() == clip_ptr);
    CHECK(frame0->visual().border_shape_bytes.data() == shape_ptr);
    CHECK(frame0->visual().shadows.data() == sh_ptr);
    CHECK(frame0->visual().background_fill->stops.data() == grad_ptr);
  }

  // Republishing identical bytes must not reallocate.
  app.w.define_resource(kShapeRes, h::kBoxShapeKind, shape);
  ScriptedApp::flush(widget.host());
  CHECK(frame0->visual().border_shape_bytes.data() == shape_ptr);

  // Republishing new bytes updates shape, shadows, and solid override fill accurately.
  const auto shape2 = make_polygon_shape(5u, 10.0f);
  const h::BoxShadow sh2[1] = {{2.0f, 3.0f, 6.0f, 1.0f, h::rgba(10, 20, 30, 128), false}};
  const auto solid_fill = h::encode_solid_fill(h::rgba(200, 100, 50, 255));
  app.w.define_resource(kShapeRes, h::kBoxShapeKind, shape2);
  app.w.define_resource(kShadowRes, h::kBoxShadowsKind, h::encode_box_shadows(sh2));
  app.w.define_resource(kBgFillRes, h::kBackgroundFillKind, solid_fill);
  ScriptedApp::flush(widget.host());
  CHECK(frame0->visual().border_shape_bytes == shape2);
  CHECK(frame0->visual().shadows.size() == 1u && frame0->visual().shadows[0] == sh2[0]);
  CHECK(frame0->visual().background == QColor(200, 100, 50, 255));

  // Clearing resource IDs to 0 clears vectors and restores fallback Visual::background.
  app.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_CLIP_PATH, 0u);
  app.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 0u);
  app.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 0u);
  app.w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 0u);
  ScriptedApp::flush(widget.host());
  CHECK(frame0->visual().clip_path_bytes.empty());
  CHECK(frame0->visual().border_shape_bytes.empty());
  CHECK(frame0->visual().shadows.empty());
  CHECK(!frame0->visual().background_fill.has_value());
  CHECK(frame0->visual().background == QColor(30, 60, 90, 255));
}

#ifdef NV_QT_HAS_QUICK
void test_qt_quick_reconcile_zero_alloc() {
  const auto clip = make_polygon_shape(6u, 6.0f);
  const auto shape = make_polygon_shape(8u, 6.0f);
  const h::BoxShadow sh[2] = {
      {0.0f, 4.0f, 12.0f, 0.0f, h::rgba(0, 0, 0, 80), false},
      {0.0f, 1.0f, 4.0f, 0.0f, h::rgba(0, 0, 0, 40), true},
  };
  const auto shadows = h::encode_box_shadows(sh);
  const auto grad = make_linear_gradient(4u);

  ScriptedApp app;
  populate_scene(app.w, clip, shape, shadows, grad);
  NvQtQuickItem item;
  CHECK(item.host().attach_interface(&ScriptedApp::get_interface));

  // Warm up one dirty opacity frame so scratch vectors reach steady-state capacity.
  for (uint32_t i = 0u; i < kNodes; ++i) app.w.set_f32(2u + i, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.9f);
  ScriptedApp::flush(item.host());

  // Measure `pump()` allocations across 5 steady-state dirty opacity frames: must be strictly 0
  // C++ heap allocations for unchanged visual resources (previously 4 * kNodes = 64 allocs/frame).
  for (int iter = 0; iter < 5; ++iter) {
    const float op = (iter & 1) ? 0.85f : 0.95f;
    for (uint32_t i = 0u; i < kNodes; ++i) app.w.set_f32(2u + i, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, op);
    (void)item.host().session().dispatch(ScriptedApp::flush_event(item.host().surface_id()));
    AllocScope scope;
    const size_t touched = item.host().pump();
    CHECK(touched == kNodes);
#if !NV_HOST_TEST_HAS_ASAN
    CHECK(scope.allocs() == 0u);
#endif
  }
}
#endif

}  // namespace

int main(int argc, char** argv) {
  qputenv("QT_QPA_PLATFORM", "offscreen");
  qputenv("QT_QUICK_BACKEND", "software");
  QApplication qapp(argc, argv);

  test_qt_widget_reconcile_alloc_and_lifecycle();
#ifdef NV_QT_HAS_QUICK
  test_qt_quick_reconcile_zero_alloc();
#endif

  if (g_failures != 0) {
    std::fprintf(stderr, "nv_qt_reconcile_alloc_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_qt_reconcile_alloc_test: ok");
  return 0;
}
