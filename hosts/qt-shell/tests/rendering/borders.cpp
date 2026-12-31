// Qt 6 pixel-rendering and scene-sync tests for flat-clipped isolated rounded borders
// (`BorderCornerJoin::FlatClip` default vs `FollowCurve` opt-out), curved multi-sided rings
// (`SpinnerRecipe` & adjacent joins), squircle/`border_shape`, and flush padding-box `EdgeStripe`.
#include <nv/qt/paint.hpp>
#include <nv/qt/widget_internal.hpp>
#include "../helpers.hpp"

#include <bit>
#include <cmath>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void push_u32(std::vector<uint8_t>& out, uint32_t v) {
  for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(v >> s));
}
void push_f32(std::vector<uint8_t>& out, float f) { push_u32(out, std::bit_cast<uint32_t>(f)); }

std::vector<uint8_t> encode_sides_and_stripe(uint8_t wmask, const float ws[4], uint8_t cmask, const uint32_t cs[4],
                                             bool has_stripe = false, uint8_t stripe_side = 0u,
                                             float stripe_w = 0.0f, uint32_t stripe_col = 0u) {
  std::vector<uint8_t> out;
  const uint32_t flags = (static_cast<uint32_t>(wmask) << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) |
                         (static_cast<uint32_t>(cmask) << NV_BOX_BORDERS_SIDE_COLOR_SHIFT);
  push_u32(out, flags);
  if ((wmask | cmask) != 0u) {
    for (int i = 0; i < 4; ++i) push_f32(out, (wmask & (1u << i)) != 0u ? ws[i] : 0.0f);
    for (int i = 0; i < 4; ++i) push_u32(out, (cmask & (1u << i)) != 0u ? cs[i] : 0u);
  }
  if (has_stripe) {
    const uint32_t wh = static_cast<uint32_t>(std::lround(stripe_w * 100.0f));
    const uint32_t meta = (static_cast<uint32_t>(stripe_side) << NV_BOX_BORDERS_STRIPE_SIDE_SHIFT) |
                          (NV_BOX_BORDERS_STRIPE_SEM_NONE << NV_BOX_BORDERS_STRIPE_SEM_SHIFT) |
                          (wh << NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT);
    push_u32(out, stripe_col);
    push_u32(out, meta);
  }
  return out;
}

std::vector<uint8_t> make_diamond_shape() {
  std::vector<uint8_t> out;
  push_u32(out, 2u);  // TAG_ROUNDED_POLYGON
  push_u32(out, 4u);
  const float pts[4][2] = {{0.5f, 0.0f}, {1.0f, 0.5f}, {0.5f, 1.0f}, {0.0f, 0.5f}};
  for (const auto& pt : pts) {
    push_f32(out, pt[0]); push_f32(out, 0.0f);
    push_f32(out, pt[1]); push_f32(out, 0.0f);
    push_f32(out, 0.0f);  push_f32(out, 0.0f);
  }
  return out;
}

QImage paint_visual_img(int w, int h_px, const QRectF& box, const BoxVisual& v) {
  QImage img(w, h_px, QImage::Format_ARGB32_Premultiplied);
  img.fill(Qt::white);
  NodePaint np{};
  np.visual = v;
  np.content_box = QRectF(0.0, 0.0, box.width(), box.height());
  QPainter p(&img);
  paint_node(p, box, np);
  return img;
}

constexpr uint32_t kBlue = 0xFFFF4400u;   // RGBA: r=0, g=68, b=255
constexpr uint32_t kRed = 0xFF0000FFu;    // RGBA: r=255, g=0, b=0
constexpr uint32_t kGreen = 0xFF00CC00u;  // RGBA: r=0, g=204, b=0
constexpr uint32_t kGray = 0xFF808080u;
constexpr uint32_t kWhite = 0xFFFFFFFFu;

bool is_blue(QColor c) { return c.blue() > 210 && c.red() < 35; }
bool is_red(QColor c) { return c.red() > 210 && c.green() < 35 && c.blue() < 35; }
bool is_green(QColor c) { return c.green() > 170 && c.red() < 35 && c.blue() < 35; }
bool is_gray(QColor c) { return std::abs(c.red() - 128) <= 20 && std::abs(c.green() - 128) <= 20 && std::abs(c.blue() - 128) <= 20; }
bool is_white(QColor c) { return c.red() > 240 && c.green() > 240 && c.blue() > 240; }

void test_flat_clip_vs_follow_curve_and_opposite_sides() {
  const QRectF box(0.0, 0.0, 100.0, 60.0);
  const float lw[4] = {0.0f, 0.0f, 0.0f, 4.0f};
  const uint32_t lc[4] = {0u, 0u, 0u, kBlue};
  const auto left_bb = h::decode_box_borders(encode_sides_and_stripe(0x08u, lw, 0x08u, lc));
  NV_CHECK(left_bb.has_value());

  // 1) FlatClip default: straight vertical strip inside [0..4], ZERO curved corner flare at (7, 4) / (9, 2).
  {
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 16.0;
    v.resolved_borders = h::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*left_bb, false, false);
    NV_CHECK(v.resolved_borders.is_flat_clipped_side(3u) && v.resolved_borders.has_any_flat_clipped_side());
    const QImage img = paint_visual_img(100, 60, box, v);
    NV_CHECK(is_blue(img.pixelColor(2, 30)));
    NV_CHECK(is_blue(img.pixelColor(2, 10)));
    NV_CHECK(is_white(img.pixelColor(1, 1)));   // clipped cleanly by outer rounded corner
    NV_CHECK(is_white(img.pixelColor(6, 4)));   // NO inward curve flare past x=4
    NV_CHECK(is_white(img.pixelColor(5, 5)));   // NO inward curve flare past x=4
    NV_CHECK(is_white(img.pixelColor(8, 2)));   // NO inward curve flare past x=4
    NV_CHECK(is_white(img.pixelColor(12, 30)));
  }

  // 2) FollowCurve opt-out: curves around TL & BL corners -> (6, 4), (5, 5), (6, 55) are solid blue, opposite edges clean.
  {
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 16.0;
    v.resolved_borders = h::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*left_bb, false, true);
    NV_CHECK(!v.resolved_borders.is_flat_clipped_side(3u) && !v.resolved_borders.has_any_flat_clipped_side());
    const QImage img = paint_visual_img(100, 60, box, v);
    NV_CHECK(is_blue(img.pixelColor(2, 30)));
    NV_CHECK(is_blue(img.pixelColor(6, 4)));    // curved TL corner band (strictly past x=4)
    NV_CHECK(is_blue(img.pixelColor(5, 5)));    // curved TL corner interior
    NV_CHECK(is_blue(img.pixelColor(6, 55)));   // curved BL corner band
    NV_CHECK(is_white(img.pixelColor(1, 1)));
    NV_CHECK(is_white(img.pixelColor(14, 30)));
    NV_CHECK(is_white(img.pixelColor(50, 1)));  // no coincident-edge hairline on top
    NV_CHECK(is_white(img.pixelColor(98, 30))); // no coincident-edge hairline on right
    NV_CHECK(is_white(img.pixelColor(50, 58))); // no coincident-edge hairline on bottom
  }

  // 3) Opposite 2-sided solid borders (Top + Bottom): both flat-clipped by default, zero corner flare.
  {
    const float tbw[4] = {4.0f, 0.0f, 4.0f, 0.0f};
    const uint32_t tbc[4] = {kRed, 0u, kBlue, 0u};
    const auto tb_bb = h::decode_box_borders(encode_sides_and_stripe(0x05u, tbw, 0x05u, tbc));
    NV_CHECK(tb_bb.has_value());
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 16.0;
    v.resolved_borders = h::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*tb_bb, false, false);
    NV_CHECK(v.resolved_borders.is_flat_clipped_side(0u) && v.resolved_borders.is_flat_clipped_side(2u));
    const QImage img = paint_visual_img(100, 60, box, v);
    NV_CHECK(is_red(img.pixelColor(50, 2)));
    NV_CHECK(is_blue(img.pixelColor(50, 57)));
    NV_CHECK(is_white(img.pixelColor(4, 7)));   // NO top-left curve flare past y=4
    NV_CHECK(is_white(img.pixelColor(4, 52)));  // NO bottom-left curve flare past y=56
  }

  // 4) Continuous squircle: FlatClip vs FollowCurve parity.
  for (const bool follow : {false, true}) {
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 16.0;
    v.corner_curve = NV_CORNER_CURVE_CONTINUOUS;
    v.resolved_borders = h::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*left_bb, false, follow);
    const QImage img = paint_visual_img(100, 60, box, v);
    NV_CHECK(is_blue(img.pixelColor(2, 30)));
    NV_CHECK(follow ? is_blue(img.pixelColor(6, 4)) : is_white(img.pixelColor(6, 4)));
    NV_CHECK(is_white(img.pixelColor(1, 1)));   // outer squircle clip intact
  }
}

void test_spinner_recipe_and_adjacent_curved_rings() {
  const QRectF circle(0.0, 0.0, 60.0, 60.0);

  // 1) Transparent-track SpinnerRecipe: border-4 border-transparent border-t-blue rounded-full.
  {
    const float ws[4] = {0.0f, 0.0f, 0.0f, 0.0f};
    const uint32_t cs[4] = {kBlue, 0u, 0u, 0u};
    const auto bb = h::decode_box_borders(encode_sides_and_stripe(0x00u, ws, 0x01u, cs));
    NV_CHECK(bb.has_value());
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 30.0;
    v.resolved_borders = h::resolve_box_borders(4.0f, 0u, NV_BORDER_STYLE_SOLID, &*bb, false, false);
    NV_CHECK(!v.resolved_borders.has_any_flat_clipped_side());
    NV_CHECK(v.resolved_borders.side_present(0u) && v.resolved_borders.side_present(1u) &&
             v.resolved_borders.side_present(2u) && v.resolved_borders.side_present(3u));
    const QImage img = paint_visual_img(60, 60, circle, v);
    NV_CHECK(is_blue(img.pixelColor(30, 2)));   // top apex
    NV_CHECK(is_blue(img.pixelColor(44, 6)));   // 60 deg curved arc (y=6 > 4 proves curved ring!)
    NV_CHECK(is_blue(img.pixelColor(16, 6)));   // symmetric 120 deg curved arc
    NV_CHECK(is_white(img.pixelColor(30, 8)));  // inside inner radius 26
    NV_CHECK(is_white(img.pixelColor(57, 30))); // right transparent track
    NV_CHECK(is_white(img.pixelColor(30, 57))); // bottom transparent track
    NV_CHECK(is_white(img.pixelColor(2, 30)));  // left transparent track
  }

  // 2) Visible-track SpinnerRecipe: border-4 border-gray border-t-blue rounded-full (zero seam at 45 deg).
  {
    const float ws[4] = {0.0f, 0.0f, 0.0f, 0.0f};
    const uint32_t cs[4] = {kBlue, 0u, 0u, 0u};
    const auto bb = h::decode_box_borders(encode_sides_and_stripe(0x00u, ws, 0x01u, cs));
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 30.0;
    v.resolved_borders = h::resolve_box_borders(4.0f, kGray, NV_BORDER_STYLE_SOLID, &*bb, false, false);
    const QImage img = paint_visual_img(60, 60, circle, v);
    NV_CHECK(is_blue(img.pixelColor(30, 2)) && is_blue(img.pixelColor(44, 6)));
    NV_CHECK(is_gray(img.pixelColor(57, 30)) && is_gray(img.pixelColor(30, 57)) && is_gray(img.pixelColor(2, 30)));
    NV_CHECK(is_gray(img.pixelColor(50, 50)));  // bottom-right 45 deg join: solid gray, zero AA seam!
    NV_CHECK(is_white(img.pixelColor(30, 30)));
  }

  // 3) Adjacent 2-sided borders (Top red + Left blue, r=16): curved miter join, NOT flat-clipped.
  {
    const float ws[4] = {4.0f, 0.0f, 0.0f, 4.0f};
    const uint32_t cs[4] = {kRed, 0u, 0u, kBlue};
    const auto bb = h::decode_box_borders(encode_sides_and_stripe(0x09u, ws, 0x09u, cs));
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 16.0;
    v.resolved_borders = h::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*bb, false, false);
    NV_CHECK(!v.resolved_borders.has_any_flat_clipped_side());
    const QImage img = paint_visual_img(100, 60, QRectF(0.0, 0.0, 100.0, 60.0), v);
    NV_CHECK(is_red(img.pixelColor(10, 2)) && is_red(img.pixelColor(50, 2)));
    NV_CHECK(is_blue(img.pixelColor(2, 10)) && is_blue(img.pixelColor(2, 30)));
    NV_CHECK(is_white(img.pixelColor(18, 18)));
  }
}

void test_edge_stripe_z_order_clip_and_degenerate() {
  const QRectF box(0.0, 0.0, 100.0, 60.0);
  const float zero_w[4] = {};
  const uint32_t zero_c[4] = {};

  // 1) Stripe flush inside padding-box: ABOVE white background, BELOW 2px green border.
  {
    const auto bb = h::decode_box_borders(encode_sides_and_stripe(0u, zero_w, 0u, zero_c, true, NV_EDGE_STRIPE_SIDE_LEFT, 6.0f, kRed));
    NV_CHECK(bb.has_value());
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 12.0;
    v.resolved_borders = h::resolve_box_borders(2.0f, kGreen, NV_BORDER_STYLE_SOLID, &*bb, false, false);
    NV_CHECK(v.has_stripe());
    const QImage img = paint_visual_img(100, 60, box, v);
    NV_CHECK(is_green(img.pixelColor(1, 30)));  // 2px border ABOVE stripe
    NV_CHECK(is_red(img.pixelColor(5, 30)));    // 6px stripe [2..8] ABOVE background
    NV_CHECK(is_white(img.pixelColor(12, 30))); // interior white background
    NV_CHECK(is_white(img.pixelColor(1, 1)));   // clipped outside rounded corner
  }

  // 2) Semi-transparent 2px border: stripe stops at padding box and does NOT bleed under border!
  {
    const auto bb = h::decode_box_borders(encode_sides_and_stripe(0u, zero_w, 0u, zero_c, true, NV_EDGE_STRIPE_SIDE_LEFT, 6.0f, kRed));
    BoxVisual v;
    v.background = Qt::white;
    v.radius = 12.0;
    v.resolved_borders = h::resolve_box_borders(2.0f, h::rgba(0, 200, 0, 128), NV_BORDER_STYLE_SOLID, &*bb, false, false);
    const QImage img = paint_visual_img(100, 60, box, v);
    const QColor border_px = img.pixelColor(1, 30);
    // Green@50% over white => (~128, ~228, ~128); if red leaked underneath, green < 140 and red > 120 with blue < 20!
    NV_CHECK(border_px.green() > 200 && border_px.blue() > 100);
    NV_CHECK(is_red(img.pixelColor(5, 30)));
  }

  // 3) Diamond border_shape + EdgeStripe + NodePaint::paints_only_background() fast-path guard.
  {
    const auto bb = h::decode_box_borders(encode_sides_and_stripe(0u, zero_w, 0u, zero_c, true, NV_EDGE_STRIPE_SIDE_TOP, 8.0f, kBlue));
    BoxVisual v;
    v.background = Qt::white;
    v.border_shape_bytes = make_diamond_shape();
    v.resolved_borders = h::resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*bb, false, false);
    const QImage img = paint_visual_img(100, 60, box, v);
    NV_CHECK(is_blue(img.pixelColor(50, 4)));   // inside diamond top tip
    NV_CHECK(is_white(img.pixelColor(10, 4)));  // outside diamond clipped cleanly

    NodePaint square_stripe{};
    square_stripe.visual.background = Qt::white;
    square_stripe.visual.resolved_borders = v.resolved_borders;
    NV_CHECK(!square_stripe.paints_only_background());  // Qt Quick must rasterize stripe!
  }

  // 4) Degenerate cases: huge stripe width, borders consuming box, zero-size rect.
  {
    const auto huge = h::decode_box_borders(encode_sides_and_stripe(0u, zero_w, 0u, zero_c, true, NV_EDGE_STRIPE_SIDE_RIGHT, 500.0f, kRed));
    BoxVisual v;
    v.background = Qt::white;
    v.resolved_borders = h::resolve_box_borders(40.0f, kGreen, NV_BORDER_STYLE_SOLID, &*huge, false, false);
    (void)paint_visual_img(40, 40, QRectF(0.0, 0.0, 40.0, 40.0), v);  // empty padding box -> no crash
    (void)paint_visual_img(40, 40, QRectF(0.0, 0.0, 0.0, 40.0), v);   // empty rect -> no crash
  }
}

void test_live_widget_scene_join_and_rtl_stripe() {
  constexpr uint32_t kBox = 2u;
  const float lw[4] = {0.0f, 0.0f, 0.0f, 4.0f};
  const uint32_t lc[4] = {0u, 0u, 0u, kBlue};
  const float zero_w[4] = {};
  const uint32_t zero_c[4] = {};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
  w.create(kBox);
  size_node(w, kBox, 100.0f, 60.0f);
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
  w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 16.0f);
  w.define_resource(90u, h::kBoxBordersKind, encode_sides_and_stripe(0x08u, lw, 0x08u, lc));
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 90u);
  const uint32_t kids[] = {kBox};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.width = 100.0f, .height = 60.0f});
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  widget.show();
  spin();

  // Default FlatClip in live scene.
  {
    const QImage img = render(&widget);
    NV_CHECK(is_blue(img.pixelColor(2, 30)));
    NV_CHECK(is_white(img.pixelColor(6, 4)));
  }

  // Toggle live to FollowCurve -> must trigger dirty repaint and curve around corner.
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_CORNER_JOIN, NV_BORDER_CORNER_JOIN_FOLLOW_CURVE);
  flush(widget.host());
  spin();
  {
    const QImage img = render(&widget);
    NV_CHECK(is_blue(img.pixelColor(6, 4)));
  }

  // Logical Start EdgeStripe flips from Left (LTR) to Right (RTL).
  w.define_resource(91u, h::kBoxBordersKind,
                    encode_sides_and_stripe(0u, zero_w, 0u, zero_c, true, NV_EDGE_STRIPE_SIDE_START, 6.0f, kRed));
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 91u);
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);
  flush(widget.host());
  spin();
  {
    const QImage img = render(&widget);
    NV_CHECK(is_red(img.pixelColor(3, 30)) && is_white(img.pixelColor(96, 30)));
  }

  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  flush(widget.host());
  spin();
  {
    const QImage img = render(&widget);
    NV_CHECK(is_white(img.pixelColor(3, 30)) && is_red(img.pixelColor(96, 30)));
  }
  widget.hide();
}

}  // namespace

void nv_test_qt_borders() {
  test_flat_clip_vs_follow_curve_and_opposite_sides();
  test_spinner_recipe_and_adjacent_curved_rings();
  test_edge_stripe_z_order_clip_and_degenerate();
  test_live_widget_scene_join_and_rtl_stripe();
}
