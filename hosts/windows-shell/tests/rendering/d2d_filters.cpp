// Windows-only Direct2D `filter` / `backdrop_filter` pixels through the real painter: every stage
// kind (blur, color matrix, drop shadow with spread, morphology, directional blur), effect graph
// caching, a backdrop replay under an ancestor's rounded clip layer with clamped edges, and the
// damage a backdrop filter spreads over, and a filtered node drawn again by a backdrop's replay.
#include "../d2d_offscreen.hpp"

#include <array>
#include <bit>
#include <cmath>
#include <cstdlib>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

constexpr uint32_t kWhite = 0xFFFFFFFFu;

void place(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height) {
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  sized(w, id, width, height);
}

h::FilterStage stage(uint32_t kind, std::initializer_list<float> f, uint32_t rgba = 0u) {
  h::FilterStage s;
  s.kind = kind;
  size_t i = 0u;
  for (const float v : f) s.f[i++] = v;
  s.rgba = rgba;
  return s;
}

/// An `nv.res.filter_list` payload carrying only lowered stages (native hosts read nothing else).
std::vector<uint8_t> filter_list(std::initializer_list<h::FilterStage> stages) {
  std::vector<uint32_t> words{0u, static_cast<uint32_t>(stages.size()), NV_FILTER_HEADER_WORDS, NV_BLUR_MATERIAL_NONE};
  for (const h::FilterStage& s : stages) {
    words.push_back(s.kind);
    for (const float v : s.f) words.push_back(std::bit_cast<uint32_t>(v));
    words.push_back(s.rgba);
  }
  std::vector<uint8_t> out(words.size() * 4u);
  for (size_t i = 0; i < words.size(); ++i) {
    for (size_t b = 0; b < 4u; ++b) out[i * 4u + b] = static_cast<uint8_t>(words[i] >> (8u * b));
  }
  return out;
}

void set_filter(h::Nv02Writer& w, uint32_t node, uint32_t res, std::initializer_list<h::FilterStage> stages,
                bool backdrop = false) {
  w.define_resource(res, h::kFilterListKind, filter_list(stages));
  w.set(node, NV_TABLE_VISUAL_DESC, backdrop ? NV_TABLE_VISUAL_BACKDROP_FILTER : NV_TABLE_VISUAL_FILTER, res);
}

bool close_to(uint32_t px, uint32_t want, int tol = 3) {
  for (uint32_t shift = 0u; shift < 32u; shift += 8u) {
    if (std::abs(static_cast<int>((px >> shift) & 0xFFu) - static_cast<int>((want >> shift) & 0xFFu)) > tol) return false;
  }
  return true;
}

int red(uint32_t px) { return static_cast<int>((px >> 16u) & 0xFFu); }
int blue(uint32_t px) { return static_cast<int>(px & 0xFFu); }

/// Content filters: one tile per stage kind over a white root.
void test_content_filter_stages() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  // 2: red box, invert matrix (spec `invert(1)`: 1 - c per color channel) -> cyan.
  place(w, 2u, 10.0f, 10.0f, 30.0f, 30.0f);
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  set_filter(w, 2u, 60u, {stage(NV_FILTER_STAGE_MATRIX, {-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0})});
  // 3: blue box blurred by sigma 4: spills ~3 sigma, center stays solid.
  place(w, 3u, 60.0f, 10.0f, 40.0f, 40.0f);
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  set_filter(w, 3u, 61u, {stage(NV_FILTER_STAGE_BLUR, {4.0f})});
  // 4: transparent box with a 20x20 green child: a blue zero-blur shadow with a 5 px spread
  // (sticker outline) under the child.
  place(w, 4u, 120.0f, 10.0f, 60.0f, 60.0f);
  place(w, 5u, 20.0f, 20.0f, 20.0f, 20.0f);
  w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 0));
  set_filter(w, 4u, 62u, {stage(NV_FILTER_STAGE_DROP_SHADOW, {0.0f, 0.0f, 0.0f, 5.0f}, h::rgba(0, 0, 255))});
  // 6: red 20x20 box dilated by 3; 7: red 20x20 box eroded by 3.
  place(w, 6u, 10.0f, 80.0f, 20.0f, 20.0f);
  w.set(6u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  set_filter(w, 6u, 63u, {stage(NV_FILTER_STAGE_MORPHOLOGY, {0.0f, 3.0f, 3.0f})});
  place(w, 7u, 50.0f, 80.0f, 20.0f, 20.0f);
  w.set(7u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  set_filter(w, 7u, 64u, {stage(NV_FILTER_STAGE_MORPHOLOGY, {1.0f, 3.0f, 3.0f})});
  // 8: 10x10 blue box with a 45 degree directional blur (clockwise from +x, y down: down-right).
  place(w, 8u, 110.0f, 110.0f, 10.0f, 10.0f);
  w.set(8u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  set_filter(w, 8u, 65u, {stage(NV_FILTER_STAGE_DIRECTIONAL_BLUR, {5.0f, 45.0f})});
  // 9: 10x10 blue box with a vertical (90 degree) directional blur.
  place(w, 9u, 160.0f, 110.0f, 10.0f, 10.0f);
  w.set(9u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  set_filter(w, 9u, 66u, {stage(NV_FILTER_STAGE_DIRECTIONAL_BLUR, {4.0f, 90.0f})});
  const uint32_t sticker_kids[] = {5u};
  w.set_children(4u, sticker_kids);
  const uint32_t kids[] = {2u, 3u, 4u, 6u, 7u, 8u, 9u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 150.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(200u, 150u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));

  NV_CHECK(close_to(s.pixel(25, 25), 0xFF00FFFFu));  // inverted red
  NV_CHECK(s.pixel(8, 25) == kWhite);                // no spill

  NV_CHECK(close_to(s.pixel(80, 30), 0xFF0000FFu));  // blurred box center stays blue
  NV_CHECK(blue(s.pixel(57, 30)) == 255 && red(s.pixel(57, 30)) < 200);  // 3 px outside: tinted
  NV_CHECK(s.pixel(80, 30) != s.pixel(61, 30));                          // the edge softened
  NV_CHECK(close_to(s.pixel(44, 30), kWhite, 2));                        // 4 sigma outside: white

  NV_CHECK(close_to(s.pixel(150, 40), 0xFF00FF00u));  // the child on top
  NV_CHECK(close_to(s.pixel(137, 40), 0xFF0000FFu));  // 3 px out: spread outline
  NV_CHECK(close_to(s.pixel(163, 40), 0xFF0000FFu));
  NV_CHECK(s.pixel(132, 40) == kWhite);               // 8 px out: beyond the spread

  NV_CHECK(close_to(s.pixel(8, 90), 0xFFFF0000u));    // dilate: 2 px outside is red
  NV_CHECK(s.pixel(5, 90) == kWhite);                 // 5 px outside is not
  NV_CHECK(close_to(s.pixel(51, 90), kWhite));        // erode: 1 px inside is gone
  NV_CHECK(close_to(s.pixel(60, 90), 0xFFFF0000u));   // the middle stays

  // Down-right: the diagonal through the box spills, the anti-diagonal stays white.
  NV_CHECK(red(s.pixel(124, 124)) < 245 && red(s.pixel(105, 105)) < 245);
  NV_CHECK(close_to(s.pixel(124, 105), kWhite, 2) && close_to(s.pixel(105, 124), kWhite, 2));
  // Vertical: above and below spill, left and right do not.
  NV_CHECK(red(s.pixel(165, 106)) < 245 && red(s.pixel(165, 124)) < 245);
  NV_CHECK(close_to(s.pixel(156, 115), kWhite, 2) && close_to(s.pixel(174, 115), kWhite, 2));

  const uint32_t edge = s.pixel(58, 30), outline = s.pixel(137, 40);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(s.pixel(58, 30) == edge && s.pixel(137, 40) == outline);  // cached graphs repaint identically

  // New stages rebuild the graph; an empty list paints the plain content again.
  set_filter(w, 3u, 67u, {stage(NV_FILTER_STAGE_MATRIX, {0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0})});
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_FILTER, 0u);
  flush(host);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(close_to(s.pixel(80, 30), 0xFFFFFFFFu) && s.pixel(57, 30) == kWhite);  // blue -> white, unblurred
  NV_CHECK(s.pixel(25, 25) == 0xFFFF0000u);
}

/// A content filter inside a scaled parent blurs in the node's own space (sigma scales).
void test_filter_follows_transform() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 50.0f, 50.0f, 40.0f, 40.0f);  // scaled 2x about its center (100 x 100 .. 140 x 140 -> 30..110)
  w.set_f32(2u, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 2.0f);
  w.set_f32(2u, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 2.0f);
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  set_filter(w, 2u, 60u, {stage(NV_FILTER_STAGE_BLUR, {3.0f})});
  const uint32_t kids[] = {2u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 140.0f, .height = 140.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(140u, 140u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(close_to(s.pixel(70, 70), 0xFF0000FFu));
  // Surface sigma is 6: 10 px outside the scaled box still shows blue (sigma 3 would be white).
  NV_CHECK(red(s.pixel(20, 70)) < 250 && blue(s.pixel(20, 70)) == 255);
}

/// Backdrop: hard red | blue stripes under a glass node inside a rounded `overflow: hidden`
/// card (a clip layer a target read-back could not see into).
void test_backdrop_filter() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 10.0f, 10.0f, 180.0f, 100.0f);  // card
  w.set_f32(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 12.0f);
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  place(w, 3u, 0.0f, 30.0f, 90.0f, 40.0f);  // red stripe (card-relative)
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  place(w, 4u, 90.0f, 30.0f, 90.0f, 40.0f);  // blue stripe
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  place(w, 5u, 20.0f, 30.0f, 140.0f, 40.0f);  // glass exactly over the stripes' rows, white above/below
  set_filter(w, 5u, 60u, {stage(NV_FILTER_STAGE_BLUR, {6.0f})}, /*backdrop=*/true);
  const uint32_t card_kids[] = {3u, 4u, 5u};
  w.set_children(2u, card_kids);
  const uint32_t kids[] = {2u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(200u, 120u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  const uint32_t mix = s.pixel(100, 60);  // the stripe boundary under the glass: blurred together
  NV_CHECK(red(mix) > 60 && blue(mix) > 60);
  NV_CHECK(s.pixel(25, 60) == 0xFFFF0000u && s.pixel(175, 60) == 0xFF0000FFu);  // outside the glass: sharp
  NV_CHECK(close_to(s.pixel(60, 60), 0xFFFF0000u, 2));  // far from the boundary: pure
  // Clamped edges: the white rows above and below the glass never bleed into it.
  NV_CHECK(close_to(s.pixel(60, 41), 0xFFFF0000u, 2) && close_to(s.pixel(140, 79), 0xFF0000FFu, 2));

  // A change under part of the glass repaints all of it (the blur re-samples everything).
  (void)host.take_damage();
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(250, 0, 0));
  flush(host);
  const Rect damage = host.take_damage();
  NV_CHECK(damage.x <= 30.0f && damage.right() >= 170.0f);

  // A translucent background paints over the filtered backdrop; an invert backdrop.
  set_filter(w, 5u, 61u, {stage(NV_FILTER_STAGE_MATRIX, {-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0})},
             /*backdrop=*/true);
  w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255, 128));
  flush(host);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache)));
  NV_CHECK(close_to(s.pixel(60, 60), 0xFF82FFFFu, 4));  // 50% white over cyan (inverted 250, 0, 0)
  NV_CHECK(s.pixel(25, 60) == 0xFFFA0000u);              // outside: untouched
}

/// A content-filtered node under a backdrop filter is drawn twice per frame (the main pass and the
/// backdrop's replay of the scene below), and Direct2D evaluates both draws only at playback: each
/// use needs its own graph with its input still connected at `EndDraw`. Repaints across stage
/// changes (a running `transition_filter`) keep succeeding.
void test_filter_under_backdrop() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  place(w, 2u, 20.0f, 20.0f, 40.0f, 40.0f);  // red, blurred
  w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  set_filter(w, 2u, 60u, {stage(NV_FILTER_STAGE_BLUR, {1.0f})});
  place(w, 3u, 0.0f, 0.0f, 100.0f, 100.0f);  // glass inverting everything below it
  set_filter(w, 3u, 61u, {stage(NV_FILTER_STAGE_MATRIX, {-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0})},
             /*backdrop=*/true);
  const uint32_t kids[] = {2u, 3u};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 120.0f, .height = 120.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  Offscreen s(120u, 120u);
  for (int frame = 0; frame < 4; ++frame) {
    set_filter(w, 2u, 60u, {stage(NV_FILTER_STAGE_BLUR, {1.0f + static_cast<float>(frame)})});
    flush(host);
    const Rect dirty{0.0f, 0.0f, 120.0f, 120.0f};
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host.visual_tree(), host.text_measurer(), s.cache,
                                             frame % 2 == 0 ? nullptr : &dirty)));
    NV_CHECK(close_to(s.pixel(40, 40), 0xFF00FFFFu, 3));  // red under the glass: inverted to cyan
    NV_CHECK(close_to(s.pixel(90, 90), 0xFF000000u, 2));  // white under the glass: black
    NV_CHECK(s.pixel(110, 110) == kWhite);                // outside the glass
  }
}

}  // namespace

void nv_test_win_direct2d_filters() {
  test_content_filter_stages();
  test_filter_follows_transform();
  test_backdrop_filter();
  test_filter_under_backdrop();
}
