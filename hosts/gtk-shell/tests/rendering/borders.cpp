// GTK4 pixel-rendering tests for flat-clipped isolated rounded borders (`FlatClip` default vs
// `FollowCurve` opt-out), curved multi-sided rings (`SpinnerRecipe`), squircle/`border_shape`,
// and flush padding-box `EdgeStripe` (above background, below borders, LTR/RTL).
#include "../helpers.hpp"
#include <nv/gtk/internal.hpp>

#include <bit>
#include <cmath>
#include <memory>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

constexpr uint32_t kFrame = 2u;
constexpr uint32_t kBox = 3u;
constexpr uint32_t kBlue = 0xFFFF4400u;   // RGBA: r=0, g=68, b=255
constexpr uint32_t kRed = 0xFF0000FFu;    // RGBA: r=255, g=0, b=0
constexpr uint32_t kGreen = 0xFF00CC00u;  // RGBA: r=0, g=204, b=0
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

struct SurfaceUnref { void operator()(cairo_surface_t* s) const noexcept { cairo_surface_destroy(s); } };
struct Rgb { int r = 0, g = 0, b = 0, a = 0; };

struct Raster {
  std::unique_ptr<cairo_surface_t, SurfaceUnref> surf;
  [[nodiscard]] Rgb at(int x, int y) const {
    const unsigned char* d = cairo_image_surface_get_data(surf.get());
    const int st = cairo_image_surface_get_stride(surf.get());
    const uint32_t px = *reinterpret_cast<const uint32_t*>(d + y * st + x * 4);
    return Rgb{static_cast<int>((px >> 16u) & 0xFFu), static_cast<int>((px >> 8u) & 0xFFu),
               static_cast<int>(px & 0xFFu), static_cast<int>((px >> 24u) & 0xFFu)};
  }
};

Raster snap(GtkWidget* widget, int w, int h_px) {
  GdkPaintable* p = gtk_widget_paintable_new(widget);
  GskRenderNode* node = nullptr;
  for (int i = 0; i < 40 && node == nullptr; ++i) {
    if (i > 0) g_usleep(5000);
    while (g_main_context_iteration(nullptr, FALSE)) {}
    GtkSnapshot* s = gtk_snapshot_new();
    gdk_paintable_snapshot(p, s, w, h_px);
    node = gtk_snapshot_free_to_node(s);
  }
  NV_CHECK(node != nullptr);
  Raster r{std::unique_ptr<cairo_surface_t, SurfaceUnref>(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, h_px))};
  cairo_t* cr = cairo_create(r.surf.get());
  gsk_render_node_draw(node, cr);
  cairo_destroy(cr);
  cairo_surface_flush(r.surf.get());
  gsk_render_node_unref(node);
  g_object_unref(p);
  return r;
}

bool is_blue(Rgb c) { return c.b > 200 && c.r < 40; }
bool is_red(Rgb c) { return c.r > 200 && c.g < 40 && c.b < 40; }
bool is_green(Rgb c) { return c.g > 165 && c.r < 40 && c.b < 40; }
bool is_white(Rgb c) { return c.r > 235 && c.g > 235 && c.b > 235; }

void setup_frame(h::Nv02Writer& w, float fw, float fh) {
  w.create(1u);
  w.create(kFrame);
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(fw));
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(fh));
  w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
  w.create(kBox);
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(fw));
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(fh));
  w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, kWhite);
  const uint32_t fk[] = {kBox};
  w.set_children(kFrame, fk);
  const uint32_t rk[] = {kFrame};
  w.set_children(1u, rk);
}

void test_gtk_flat_clip_vs_follow_curve() {
  const float lw[4] = {0.0f, 0.0f, 0.0f, 4.0f};
  const uint32_t lc[4] = {0u, 0u, 0u, kBlue};

  // Circular rounded box: default FlatClip reserves transparent CSS inset & paints straight strip; FollowCurve curves!
  {
    ScriptedApp app;
    setup_frame(app.w, 100.0f, 60.0f);
    app.w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 16.0f);
    app.w.define_resource(80u, h::kBoxBordersKind, encode_sides_and_stripe(0x08u, lw, 0x08u, lc));
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 80u);

    NvGtkHost host(GtkHostConfig{.width = 120.0f, .height = 80.0f});
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* win = present(host, 120, 80);
    spin();
    NV_CHECK(host.active_css().find("border-left: 4px solid transparent;") != std::string::npos);
    GtkWidget* frame = host.widget_for_node_id(kFrame);
    NV_CHECK(frame != nullptr);
    {
      const Raster r = snap(frame, 100, 60);
      NV_CHECK(is_blue(r.at(2, 30)));
      NV_CHECK(is_white(r.at(1, 1)));   // outer rounded corner clip
      NV_CHECK(is_white(r.at(6, 4)));   // FlatClip: NO corner flare past x=4
      NV_CHECK(is_white(r.at(5, 5)));
    }
    // Live toggle to FollowCurve -> curved corner flare appears!
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_CORNER_JOIN, NV_BORDER_CORNER_JOIN_FOLLOW_CURVE);
    flush(host);
    spin();
    {
      const Raster r = snap(frame, 100, 60);
      NV_CHECK(is_blue(r.at(2, 30)));
      NV_CHECK(is_blue(r.at(6, 4)));
      NV_CHECK(is_white(r.at(14, 30)));
    }
    // Squircle FollowCurve vs FlatClip through custom Cairo painter (zero leak outside squircle).
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_CORNER_CURVE, NV_CORNER_CURVE_CONTINUOUS);
    flush(host);
    spin();
    {
      const Raster r = snap(frame, 100, 60);
      NV_CHECK(is_blue(r.at(2, 30)) && is_blue(r.at(6, 4)) && is_white(r.at(1, 1)));
    }
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_CORNER_JOIN, NV_BORDER_CORNER_JOIN_FLAT_CLIP);
    flush(host);
    spin();
    {
      const Raster r = snap(frame, 100, 60);
      NV_CHECK(is_blue(r.at(2, 30)) && is_white(r.at(6, 4)));
    }
    gtk_window_destroy(GTK_WINDOW(win));
    spin();
  }
}

void test_gtk_spinner_recipe_and_opposite_sides() {
  // 1) Transparent-track SpinnerRecipe on BOTH circular rrect AND continuous squircle.
  const float zero_w[4] = {};
  const uint32_t top_c[4] = {kBlue, 0u, 0u, 0u};
  for (const uint8_t curve : {uint8_t{NV_CORNER_CURVE_CIRCULAR}, uint8_t{NV_CORNER_CURVE_CONTINUOUS}}) {
    ScriptedApp app;
    setup_frame(app.w, 60.0f, 60.0f);
    app.w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 30.0f);
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_CORNER_CURVE, curve);
    app.w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 4.0f);
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, 0u);  // transparent track
    app.w.define_resource(81u, h::kBoxBordersKind, encode_sides_and_stripe(0u, zero_w, 0x01u, top_c));
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 81u);

    NvGtkHost host(GtkHostConfig{.width = 80.0f, .height = 80.0f});
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* win = present(host, 80, 80);
    spin();
    const Raster r = snap(host.widget_for_node_id(kFrame), 60, 60);
    NV_CHECK(is_blue(r.at(30, 2)));   // top apex
    NV_CHECK(is_blue(r.at(44, 6)));   // 60 deg curved arc (y=6 > 4!)
    NV_CHECK(is_white(r.at(30, 8)));  // inside inner ring
    NV_CHECK(is_white(r.at(57, 30)) && is_white(r.at(30, 57)) && is_white(r.at(2, 30)));
    gtk_window_destroy(GTK_WINDOW(win));
    spin();
  }

  // 2) Opposite 2-sided solid borders (Top red + Bottom blue, FlatClip default).
  {
    const float tbw[4] = {4.0f, 0.0f, 4.0f, 0.0f};
    const uint32_t tbc[4] = {kRed, 0u, kBlue, 0u};
    ScriptedApp app;
    setup_frame(app.w, 100.0f, 60.0f);
    app.w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 16.0f);
    app.w.define_resource(82u, h::kBoxBordersKind, encode_sides_and_stripe(0x05u, tbw, 0x05u, tbc));
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 82u);

    NvGtkHost host(GtkHostConfig{.width = 120.0f, .height = 80.0f});
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* win = present(host, 120, 80);
    spin();
    const Raster r = snap(host.widget_for_node_id(kFrame), 100, 60);
    NV_CHECK(is_red(r.at(50, 2)) && is_blue(r.at(50, 57)));
    NV_CHECK(is_white(r.at(4, 7)) && is_white(r.at(4, 52)));
    gtk_window_destroy(GTK_WINDOW(win));
    spin();
  }
}

void test_gtk_edge_stripe_and_rtl() {
  const float zero_w[4] = {};
  const uint32_t zero_c[4] = {};

  // 1) Stripe flush inside padding-box: ABOVE white background, BELOW 2px green border; RTL Start flips Left -> Right.
  {
    ScriptedApp app;
    setup_frame(app.w, 100.0f, 60.0f);
    app.w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 12.0f);
    app.w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 2.0f);
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, kGreen);
    app.w.define_resource(83u, h::kBoxBordersKind,
                          encode_sides_and_stripe(0u, zero_w, 0u, zero_c, true, NV_EDGE_STRIPE_SIDE_START, 6.0f, kRed));
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 83u);
    app.w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);

    NvGtkHost host(GtkHostConfig{.width = 120.0f, .height = 80.0f});
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* win = present(host, 120, 80);
    spin();
    GtkWidget* frame = host.widget_for_node_id(kFrame);
    {
      const Raster r = snap(frame, 100, 60);
      NV_CHECK(is_green(r.at(1, 30)));  // 2px border ABOVE stripe
      NV_CHECK(is_red(r.at(5, 30)));    // 6px left stripe [2..8] ABOVE white bg
      NV_CHECK(is_white(r.at(12, 30))); // interior white bg
      NV_CHECK(is_white(r.at(94, 30))); // right interior white bg
      NV_CHECK(is_white(r.at(1, 1)));   // rounded corner clip
    }
    // Flip to RTL -> Start stripe moves to Right [92..98], inside right 2px green border [98..100].
    app.w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
    flush(host);
    spin();
    {
      const Raster r = snap(frame, 100, 60);
      NV_CHECK(is_green(r.at(98, 30)));
      NV_CHECK(is_red(r.at(95, 30)));
      NV_CHECK(is_white(r.at(5, 30)));
    }
    // Semi-transparent border must NOT show red stripe leaking underneath.
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 200, 0, 128));
    flush(host);
    spin();
    {
      const Raster r = snap(frame, 100, 60);
      const Rgb bpx = r.at(98, 30);
      NV_CHECK(bpx.g > 190 && bpx.b > 95);
      NV_CHECK(is_red(r.at(95, 30)));
    }
    // Diamond border_shape + Top stripe clips cleanly to diamond.
    app.w.set_f32(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 0.0f);
    app.w.define_resource(84u, h::kBoxShapeKind, make_diamond_shape());
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 84u);
    app.w.define_resource(85u, h::kBoxBordersKind,
                          encode_sides_and_stripe(0u, zero_w, 0u, zero_c, true, NV_EDGE_STRIPE_SIDE_TOP, 8.0f, kBlue));
    app.w.set(kBox, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_BORDERS, 85u);
    flush(host);
    spin();
    {
      const Raster r = snap(frame, 100, 60);
      NV_CHECK(is_blue(r.at(50, 4)) && is_white(r.at(10, 4)));
    }
    gtk_window_destroy(GTK_WINDOW(win));
    spin();
  }
}

}  // namespace

void nv_test_gtk_borders() {
  test_gtk_flat_clip_vs_follow_curve();
  test_gtk_spinner_recipe_and_opposite_sides();
  test_gtk_edge_stripe_and_rtl();
}
