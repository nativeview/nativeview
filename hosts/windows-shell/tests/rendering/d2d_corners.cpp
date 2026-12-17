// Windows-only Direct2D corner curves through the real painter: a box shadow of a continuous
// (squircle) corner box follows the same curve as the box's own fill, not a circular rounded rect,
// and replaced content (images) is trimmed to the content edge curve inside the border.
#include "../d2d_offscreen.hpp"

#include "nv_host_modules.generated.h"

#include <nv/image/source.hpp>

#include <cstdlib>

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

int green(uint32_t px) { return static_cast<int>((px >> 8u) & 0xFFu); }

/// Node 2 fills a 60pt squircle (radius 24) black at (10, 10); node 3 is the same transparent
/// squircle at (10, 90) casting a hard black shadow 100pt to the right, so the shadow lands at
/// (110, 90); node 4 is a circular box filled black at (10, 170). The shadow's coverage matches the
/// squircle fill pixel for pixel (antialiasing tolerance), and the circular fill differs from it.
void test_continuous_corner_shadow() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  const auto box = [&](uint32_t id, float x, float y, bool continuous) {
    place(w, id, x, y, 60.0f, 60.0f);
    w.set_f32(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 24.0f);
    if (continuous) w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_CORNER_CURVE, NV_CORNER_CURVE_CONTINUOUS);
  };
  box(2u, 10.0f, 10.0f, true);
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 0));
  box(3u, 10.0f, 90.0f, true);
  const h::BoxShadow shadow{100.0f, 0.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false};
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(std::span(&shadow, 1u)));
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 50u);
  box(4u, 10.0f, 170.0f, false);
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 0));
  const uint32_t kids[] = {2u, 3u, 4u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 240.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(200u, 240u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  int worst = 0;
  int circle_diff = 0;  // summed green difference to the circular box
  for (UINT y = 0u; y < 60u; ++y) {
    for (UINT x = 0u; x < 60u; ++x) {
      const int fill = green(s.pixel(10u + x, 10u + y));
      worst = std::max(worst, std::abs(fill - green(s.pixel(110u + x, 90u + y))));
      circle_diff += std::abs(fill - green(s.pixel(10u + x, 170u + y)));
    }
  }
  NV_CHECK(worst <= 6);          // same curve (a circular shadow is off by ~24 levels at the corners)
  NV_CHECK(circle_diff > 800);   // the circular corner is a different shape (~1700 summed)
  NV_CHECK(green(s.pixel(140u, 120u)) == 0);  // shadow body
}

/// CSS Backgrounds 3 §5.3: a 40pt circle (radius 20) with a 2pt border shows its image inside the
/// inner circle (radius 18 around the content box), never in the strip between the content box's
/// square edge and the outer circle (the flat-sided "circle" the border-box clip used to leave).
void test_image_trimmed_to_content_curve() {
#if NV_MOD_IMAGE
  Offscreen s(60u, 60u);
  const uint32_t green[4] = {0xFF00FF00u, 0xFF00FF00u, 0xFF00FF00u, 0xFF00FF00u};
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.define_resource(80u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(encode_bgra_png(s.wic, 2u, 2u, green)));
  place(w, 2u, 10.0f, 10.0f, 40.0f, 40.0f);
  w.set(2u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, 80u);
  w.set(2u, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, NV_IMAGE_FIT_FILL);
  w.set_f32(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
  w.set_f32(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 2.0f);
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 0, 0, 0));  // invisible border
  const uint32_t kids[] = {2u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 60.0f, .height = 60.0f});
  nv::host_modules::register_component_plugins(*host_owner);
  NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host_owner->visual_tree(), host_owner->text_measurer(),
                                            s.cache)));
  NV_CHECK(s.pixel(30, 30) == 0xFF00FF00u);  // center
  NV_CHECK(s.pixel(13, 30) == 0xFF00FF00u);  // left edge of the inner circle, mid height
  // (12.5, 37.5): inside the content box and the outer circle (18.4 from the center), outside the
  // inner one (radius 18): white.
  NV_CHECK(s.pixel(12, 37) == 0xFFFFFFFFu && s.pixel(47, 22) == 0xFFFFFFFFu);
#endif
}

}  // namespace

void nv_test_win_direct2d_corners() {
  test_continuous_corner_shadow();
  test_image_trimmed_to_content_curve();
}
