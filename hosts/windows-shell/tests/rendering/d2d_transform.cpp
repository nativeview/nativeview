// Windows-only Direct2D `nv.transform` pixels: an `overflow: hidden` box rotated by a non-right
// angle clips its children to the rotated rect itself, not to that rect's axis-aligned bounding
// box (`PushAxisAlignedClip` under a rotated world transform).
#include "../d2d_offscreen.hpp"

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

void place(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height) {
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  sized(w, id, width, height);
}

void test_rotated_clip_pixels() {
  constexpr uint32_t kClip = 2u, kFill = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, kClip, 60.0f, 90.0f, 80.0f, 20.0f);  // centered on (100, 100)
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  w.set_f32(kClip, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 45.0f);
  place(w, kFill, -100.0f, -100.0f, 300.0f, 300.0f);  // overflows the clip on every side
  w.set(kFill, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 0));
  const uint32_t fill[] = {kFill};
  w.set_children(kClip, fill);
  const uint32_t kids[] = {kClip};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 200.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(200u, 200u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  // Along the rotated long axis: clipped in.
  NV_CHECK(s.pixel(100, 100) == 0xFF00FF00u && s.pixel(125, 125) == 0xFF00FF00u && s.pixel(75, 75) == 0xFF00FF00u);
  // Inside the rotated rect's bounding box but off the rect: clipped out.
  NV_CHECK(s.pixel(125, 75) == 0xFFFFFFFFu && s.pixel(75, 125) == 0xFFFFFFFFu);
  // Outside the bounding box: clipped out.
  NV_CHECK(s.pixel(20, 100) == 0xFFFFFFFFu && s.pixel(100, 20) == 0xFFFFFFFFu);

  // An axis-preserving transform keeps the axis-aligned clip path (scale 2 about the center).
  w.set_f32(kClip, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
  w.set_f32(kClip, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 2.0f);
  w.set_f32(kClip, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 2.0f);
  flush(host);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(s.pixel(25, 100) == 0xFF00FF00u && s.pixel(100, 85) == 0xFF00FF00u);  // 160x40 about (100, 100)
  NV_CHECK(s.pixel(15, 100) == 0xFFFFFFFFu && s.pixel(100, 75) == 0xFFFFFFFFu);
}

}  // namespace

void nv_test_win_direct2d_transform() { test_rotated_clip_pixels(); }
