// Windows visual-tree resolution tests (portable, every OS) and Direct2D pixel-rendering tests
// (`_WIN32`) for `BorderCornerJoin::FlatClip` vs `FollowCurve`, `SpinnerRecipe`, and `EdgeStripe`.
#include "../helpers.hpp"
#if defined(_WIN32)
#include "../d2d_offscreen.hpp"
#endif

#include <bit>
#include <cmath>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

constexpr uint32_t kBlue = 0xFFFF4400u;   // RGBA: r=0, g=68, b=255
constexpr uint32_t kRed = 0xFF0000FFu;    // RGBA: r=255, g=0, b=0
constexpr uint32_t kWhite = 0xFFFFFFFFu;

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

const uint32_t* zero_w_colors() noexcept {
  static constexpr uint32_t kZero[4] = {};
  return kZero;
}

void test_visual_tree_border_join_and_stripe_resolution() {
  constexpr uint32_t kBox = 2u;
  const float lw[4] = {0.0f, 0.0f, 0.0f, 4.0f};
  const uint32_t lc[4] = {0u, 0u, 0u, kBlue};
  const float zero_w[4] = {};
  const uint32_t top_c[4] = {kBlue, 0u, 0u, 0u};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
  w.create(kBox);
  sized(w, kBox, 100.0f, 60.0f);
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
  w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 16.0f);
  w.define_resource(70u, h::kBoxBordersKind, encode_sides_and_stripe(0x08u, lw, 0x08u, lc));
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 70u);
  const uint32_t kids[] = {kBox};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 120.0f, .height = 80.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  // Default FlatClip resolves isolated left border as flat-clipped.
  {
    const auto& rb = node(host, kBox).resolved_borders;
    NV_CHECK(!rb.follow_curve && rb.is_flat_clipped_side(3u) && rb.has_any_flat_clipped_side());
  }

  // FollowCurve opt-out flips follow_curve = true and clears flat-clip.
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_CORNER_JOIN, NV_BORDER_CORNER_JOIN_FOLLOW_CURVE);
  flush(host);
  {
    const auto& rb = node(host, kBox).resolved_borders;
    NV_CHECK(rb.follow_curve && !rb.is_flat_clipped_side(3u) && !rb.has_any_flat_clipped_side());
  }

  // SpinnerRecipe (transparent base border + top color): all 4 sides present -> curved even under FlatClip.
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_CORNER_JOIN, NV_BORDER_CORNER_JOIN_FLAT_CLIP);
  w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 4.0f);
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, 0u);
  w.define_resource(71u, h::kBoxBordersKind, encode_sides_and_stripe(0u, zero_w, 0x01u, top_c));
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 71u);
  flush(host);
  {
    const auto& rb = node(host, kBox).resolved_borders;
    NV_CHECK(!rb.follow_curve && !rb.has_any_flat_clipped_side());
    NV_CHECK(rb.side_present(0u) && rb.side_present(1u) && rb.side_present(2u) && rb.side_present(3u));
  }

  // EdgeStripe logical Start resolves to physical Left(3) in LTR and Right(1) in RTL.
  w.define_resource(72u, h::kBoxBordersKind,
                    encode_sides_and_stripe(0u, zero_w, 0u, zero_w_colors(), true, NV_EDGE_STRIPE_SIDE_START, 6.0f, kRed));
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 72u);
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);
  flush(host);
  {
    const auto& rb = node(host, kBox).resolved_borders;
    NV_CHECK(rb.has_visible_stripe() && rb.stripe.side == 3u && approx(rb.stripe.width, 6.0, 0.02) &&
             rb.stripe.color == kRed);
  }
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  flush(host);
  {
    const auto& rb = node(host, kBox).resolved_borders;
    NV_CHECK(rb.has_visible_stripe() && rb.stripe.side == 1u);
  }
}

#if defined(_WIN32)
constexpr uint32_t kGreen = 0xFF00CC00u;  // RGBA: r=0, g=204, b=0
constexpr uint32_t kGray = 0xFF808080u;
bool d2d_blue(uint32_t bgra) { return (bgra & 0xFFu) > 200u && ((bgra >> 16u) & 0xFFu) < 40u; }
bool d2d_red(uint32_t bgra) { return ((bgra >> 16u) & 0xFFu) > 200u && ((bgra >> 8u) & 0xFFu) < 40u && (bgra & 0xFFu) < 40u; }
bool d2d_green(uint32_t bgra) { return ((bgra >> 8u) & 0xFFu) > 165u && ((bgra >> 16u) & 0xFFu) < 40u && (bgra & 0xFFu) < 40u; }
bool d2d_gray(uint32_t bgra) {
  const int r = static_cast<int>((bgra >> 16u) & 0xFFu);
  const int g = static_cast<int>((bgra >> 8u) & 0xFFu);
  const int b = static_cast<int>(bgra & 0xFFu);
  return std::abs(r - 128) <= 20 && std::abs(g - 128) <= 20 && std::abs(b - 128) <= 20;
}
bool d2d_white(uint32_t bgra) {
  return ((bgra >> 16u) & 0xFFu) > 235u && ((bgra >> 8u) & 0xFFu) > 235u && (bgra & 0xFFu) > 235u;
}

void test_d2d_borders_and_stripe_pixels() {
  constexpr uint32_t kBox = 2u;
  const float lw[4] = {0.0f, 0.0f, 0.0f, 4.0f};
  const uint32_t lc[4] = {0u, 0u, 0u, kBlue};
  const float zero_w[4] = {};
  const uint32_t top_c[4] = {kBlue, 0u, 0u, 0u};

  // 1) FlatClip vs FollowCurve pixel check on 100x60 rounded box (r=16).
  {
    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.create(1u);
    w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
    w.create(kBox);
    sized(w, kBox, 100.0f, 60.0f);
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
    w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 16.0f);
    w.define_resource(73u, h::kBoxBordersKind, encode_sides_and_stripe(0x08u, lw, 0x08u, lc));
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 73u);
    const uint32_t kids[] = {kBox};
    w.set_children(1u, kids);

    const auto host_owner = make_host(WinHostConfig{.width = 100.0f, .height = 60.0f});
    NvWinHost& host = *host_owner;
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    Offscreen s(100u, 60u);
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
    NV_CHECK(d2d_blue(s.pixel(2u, 30u)) && d2d_white(s.pixel(1u, 1u)) && d2d_white(s.pixel(6u, 4u)));

    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_CORNER_JOIN, NV_BORDER_CORNER_JOIN_FOLLOW_CURVE);
    flush(host);
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
    NV_CHECK(d2d_blue(s.pixel(2u, 30u)) && d2d_blue(s.pixel(6u, 4u)) && d2d_white(s.pixel(14u, 30u)));
  }

  // 2) SpinnerRecipe (visible gray track + blue top arc) on 60x60 circle.
  {
    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.create(1u);
    w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
    w.create(kBox);
    sized(w, kBox, 60.0f, 60.0f);
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
    w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 30.0f);
    w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 4.0f);
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, kGray);
    w.define_resource(74u, h::kBoxBordersKind, encode_sides_and_stripe(0u, zero_w, 0x01u, top_c));
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 74u);
    const uint32_t kids[] = {kBox};
    w.set_children(1u, kids);

    const auto host_owner = make_host(WinHostConfig{.width = 60.0f, .height = 60.0f});
    NvWinHost& host = *host_owner;
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    Offscreen s(60u, 60u);
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
    NV_CHECK(d2d_blue(s.pixel(30u, 2u)) && d2d_blue(s.pixel(44u, 6u)));
    NV_CHECK(d2d_gray(s.pixel(57u, 30u)) && d2d_gray(s.pixel(50u, 50u)) && d2d_white(s.pixel(30u, 30u)));
  }

  // 3) EdgeStripe flush inside padding-box: ABOVE white background, BELOW 2px green border.
  {
    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.create(1u);
    w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
    w.create(kBox);
    sized(w, kBox, 100.0f, 60.0f);
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
    w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 12.0f);
    w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 2.0f);
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, kGreen);
    w.define_resource(75u, h::kBoxBordersKind,
                      encode_sides_and_stripe(0u, zero_w, 0u, zero_w_colors(), true, NV_EDGE_STRIPE_SIDE_LEFT, 6.0f, kRed));
    w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 75u);
    const uint32_t kids[] = {kBox};
    w.set_children(1u, kids);

    const auto host_owner = make_host(WinHostConfig{.width = 100.0f, .height = 60.0f});
    NvWinHost& host = *host_owner;
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    Offscreen s(100u, 60u);
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
    NV_CHECK(d2d_green(s.pixel(1u, 30u)) && d2d_red(s.pixel(5u, 30u)) && d2d_white(s.pixel(12u, 30u)));
  }
}
#endif

}  // namespace

void nv_test_win_borders() {
  test_visual_tree_border_join_and_stripe_resolution();
#if defined(_WIN32)
  test_d2d_borders_and_stripe_pixels();
#endif
}
