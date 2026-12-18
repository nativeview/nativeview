// Qt Quick host `nv.transform`: each node's `QSGTransformNode` composes the reference matrix
// (`T(origin) * T(translate) * S(scale) * R(rotate) * T(-origin)`) over its box, children follow
// their parent's matrix, picking inverse-maps through it, and an identity row restores the box.
#include <nv/qt/quick_internal.hpp>
#include "helpers.hpp"

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void place(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height, uint32_t rgba) {
  size_node(w, id, width, height);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba);
}

void test_quick_paints_and_picks_through_transforms() {
  constexpr uint32_t kSpin = 2u, kScaled = 3u, kDot = 4u, kMoved = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(240, 240, 240));
  w.create(kSpin);
  place(w, kSpin, 40.0f, 40.0f, 80.0f, 40.0f, h::rgba(220, 38, 38));
  w.set_f32(kSpin, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f);
  w.create(kScaled);
  place(w, kScaled, 200.0f, 40.0f, 40.0f, 40.0f, h::rgba(22, 163, 74));
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 2.0f);
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 2.0f);
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_X, 0.0f);
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_Y, 0.0f);
  w.create(kDot);
  place(w, kDot, 20.0f, 20.0f, 10.0f, 10.0f, h::rgba(255, 255, 255));
  const uint32_t dot[] = {kDot};
  w.set_children(kScaled, dot);
  w.create(kMoved);
  place(w, kMoved, 40.0f, 150.0f, 40.0f, 40.0f, h::rgba(37, 99, 235));
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 100.0f);
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_Y, 10.0f);
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 0.5f);
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_Y, 1.0f);
  const uint32_t kids[] = {kSpin, kScaled, kMoved};
  w.set_children(1u, kids);

  QuickHarness q(QSize(320, 240));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(item.nodeRect(kSpin) == QRectF(40, 40, 80, 40));  // layout boxes ignore transforms

  QImage img = q.grab();
  const auto is = [&](int x, int y, int r, int g, int b) { return same_rgb(img.pixelColor(x, y), r, g, b, 6); };
  NV_CHECK(is(80, 30, 220, 38, 38) && is(80, 90, 220, 38, 38));       // rotated 90deg about (80, 60)
  NV_CHECK(is(50, 60, 240, 240, 240) && is(110, 60, 240, 240, 240));  // ...off its layout box
  NV_CHECK(is(270, 110, 22, 163, 74) && is(225, 65, 22, 163, 74));    // scale(2) about the corner
  NV_CHECK(is(250, 90, 255, 255, 255));                               // the child rides along
  NV_CHECK(is(160, 190, 37, 99, 235) && is(160, 175, 240, 240, 240) && is(60, 170, 240, 240, 240));
  // Picking follows the paint.
  NV_CHECK(item.hitTestNode(QPointF(80, 30)) == kSpin);
  NV_CHECK(item.hitTestNode(QPointF(50, 60)) != kSpin);
  NV_CHECK(item.hitTestNode(QPointF(250, 90)) == kDot);
  NV_CHECK(item.hitTestNode(QPointF(160, 190)) == kMoved && item.hitTestNode(QPointF(60, 170)) != kMoved);

  // Identity rows restore the layout box.
  w.set_f32(kSpin, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
  flush(item.host());
  img = q.grab();
  NV_CHECK(is(50, 60, 220, 38, 38) && is(80, 30, 240, 240, 240));
  NV_CHECK(item.hitTestNode(QPointF(50, 60)) == kSpin);
}

void test_quick_hit_outset_priority_and_clipping() {
  constexpr uint32_t kCard = 2u, kSib = 3u, kBtn = 4u, kClip = 5u, kClipped = 6u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  const auto outset = [&](uint32_t id, uint8_t px) {
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_TOP, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_RIGHT, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_BOTTOM, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_LEFT, px);
  };
  w.create(1u);
  w.create(kCard);
  place(w, kCard, 20.0f, 20.0f, 200.0f, 120.0f, h::rgba(240, 240, 240));
  w.create(kSib);
  place(w, kSib, 40.0f, 40.0f, 16.0f, 16.0f, h::rgba(200, 200, 200));
  subscribe(w, kSib, {NV_INTERACTION_EVENT_PRESS});
  w.create(kBtn);
  place(w, kBtn, 60.0f, 40.0f, 16.0f, 16.0f, h::rgba(37, 99, 235));
  subscribe(w, kBtn, {NV_INTERACTION_EVENT_PRESS});
  outset(kBtn, 12u);
  w.create(kClip);
  place(w, kClip, 240.0f, 20.0f, 40.0f, 40.0f, h::rgba(230, 230, 230));
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  w.create(kClipped);
  place(w, kClipped, 0.0f, 0.0f, 12.0f, 12.0f, h::rgba(22, 163, 74));
  outset(kClipped, 10u);
  const uint32_t root_kids[] = {kCard, kClip};
  const uint32_t card_kids[] = {kSib, kBtn};
  const uint32_t clip_kids[] = {kClipped};
  w.set_children(1u, root_kids);
  w.set_children(kCard, card_kids);
  w.set_children(kClip, clip_kids);

  QuickHarness q(QSize(400, 300));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(item.hitTestNode(QPointF(104, 68)) == kBtn);
  NV_CHECK(item.hitTestNode(QPointF(78, 68)) == kBtn);
  NV_CHECK(item.hitTestNode(QPointF(72, 68)) == kSib);   // sibling real box beats btn's ring
  NV_CHECK(item.hitTestNode(QPointF(110, 68)) == kCard);
  NV_CHECK(item.hitTestNode(QPointF(258, 26)) == kClipped);
  NV_CHECK(item.hitTestNode(QPointF(235, 26)) == 0u);    // clipped by overflow: hidden
}

}  // namespace

void nv_test_qt_quick_transform() {
  test_quick_paints_and_picks_through_transforms();
  test_quick_hit_outset_priority_and_clipping();
}
