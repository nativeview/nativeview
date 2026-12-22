// CSS `box-shadow` on the GTK host: emitted as GTK CSS, painted by GTK's own shadow render nodes
// (`gtk_snapshot_append_outset_shadow` / `_inset_shadow`), never host pixel code. The widget's
// snapshot is drawn through GSK and pinned against CSS semantics: a Gaussian of sigma = blur / 2,
// no shadow under the box, sharp corners stay sharp under spread, inset shadows inside the
// padding box only.
#include "../helpers.hpp"

#include <bit>
#include <memory>
#include <span>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

constexpr uint32_t kFrame = 2u;
constexpr uint32_t kCard = 3u;
constexpr int kSize = 120;    // frame: 120 x 120, white
constexpr float kInset = 40.0f;  // card: 40 x 40 at (40, 40)

struct SurfaceUnref {
  void operator()(cairo_surface_t* s) const noexcept { cairo_surface_destroy(s); }
};

struct Raster {
  std::unique_ptr<cairo_surface_t, SurfaceUnref> surface;
  /// Shadow coverage at pixel (x, y): black composited over the white frame.
  [[nodiscard]] double coverage(int x, int y) const {
    const unsigned char* data = cairo_image_surface_get_data(surface.get());
    const int stride = cairo_image_surface_get_stride(surface.get());
    const uint32_t argb = *reinterpret_cast<const uint32_t*>(data + y * stride + x * 4);
    return 1.0 - static_cast<double>((argb >> 16u) & 0xFFu) / 255.0;
  }
};

/// The card styled with `shadows` (transparent, `radius`) on the white frame, snapshotted by GTK
/// and drawn through GSK into a `kSize` square raster.
Raster render(std::span<const h::BoxShadow> shadows, float radius) {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kFrame);
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(static_cast<float>(kSize)));
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(static_cast<float>(kSize)));
  for (const NvFieldSpec& side : {NV_TABLE_LAYOUT_PADDING_TOP, NV_TABLE_LAYOUT_PADDING_LEFT}) {
    w.set(kFrame, NV_TABLE_LAYOUT_DESC, side, h::length_points(kInset));
  }
  w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.create(kCard);
  w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(kInset));
  w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(kInset));
  w.set_f32(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, radius);
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(shadows));
  w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 50u);
  const uint32_t frame_kids[] = {kCard};
  w.set_children(kFrame, frame_kids);
  const uint32_t root_kids[] = {kFrame};
  w.set_children(1u, root_kids);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 200, 200);
  spin();
  GtkWidget* frame = host.widget_for_node_id(kFrame);
  NV_CHECK(frame != nullptr && gtk_widget_get_width(frame) == kSize && gtk_widget_get_height(frame) == kSize);

  GdkPaintable* paintable = gtk_widget_paintable_new(frame);
  GtkSnapshot* snapshot = gtk_snapshot_new();
  gdk_paintable_snapshot(paintable, snapshot, kSize, kSize);
  GskRenderNode* node = gtk_snapshot_free_to_node(snapshot);
  NV_CHECK(node != nullptr);
  Raster raster{std::unique_ptr<cairo_surface_t, SurfaceUnref>(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kSize, kSize))};
  cairo_t* cr = cairo_create(raster.surface.get());
  gsk_render_node_draw(node, cr);
  cairo_destroy(cr);
  cairo_surface_flush(raster.surface.get());
  gsk_render_node_unref(node);
  g_object_unref(paintable);
  gtk_window_destroy(GTK_WINDOW(window));
  spin();
  return raster;
}

/// Standard normal CDF.
double phi(double z) { return 0.5 * std::erfc(-z / std::sqrt(2.0)); }

void test_outset_blur_is_the_css_gaussian() {
  const h::BoxShadow shadow[] = {{0.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), false}};
  const Raster r = render(shadow, 0.0f);
  // Left edge, mid-height: coverage of a half-plane blurred by sigma = 8 / 2 = 4 at the pixel centre.
  for (const int x : {39, 37, 35, 33, 31, 28}) {
    const double expected = phi(-(kInset - (x + 0.5)) / 4.0);
    NV_CHECK(approx(r.coverage(x, 60), expected, 0.04));
  }
  NV_CHECK(r.coverage(20, 60) < 0.01);  // beyond 3 sigma + a few pixels
  // Nothing under the (transparent) box.
  for (const int x : {40, 45, 60, 79}) NV_CHECK(r.coverage(x, 60) < 0.01);
}

void test_outset_spread_keeps_sharp_corners_sharp() {
  const h::BoxShadow shadow[] = {{3.0f, 2.0f, 0.0f, 6.0f, h::rgba(0, 0, 0), false}};
  const Raster r = render(shadow, 0.0f);
  // Shape: (40 + 3 - 6, 40 + 2 - 6) .. (80 + 3 + 6, 80 + 2 + 6) = (37, 36) .. (89, 88), corners square.
  NV_CHECK(r.coverage(37, 36) > 0.95 && r.coverage(88, 87) > 0.95);
  NV_CHECK(r.coverage(36, 36) < 0.05 && r.coverage(37, 35) < 0.05 && r.coverage(89, 87) < 0.05 &&
            r.coverage(88, 88) < 0.05);
  NV_CHECK(r.coverage(60, 60) < 0.01);  // box interior stays clear
}

void test_inset_shadow_paints_inside_the_padding_box() {
  const h::BoxShadow shadow[] = {{2.0f, 0.0f, 0.0f, 5.0f, h::rgba(0, 0, 0), true}};
  const Raster r = render(shadow, 0.0f);
  // Hole: (40 + 2 + 5, 40 + 5) .. (80 + 2 - 5, 80 - 5) = (47, 45) .. (77, 75).
  NV_CHECK(r.coverage(40, 60) > 0.95 && r.coverage(46, 60) > 0.95 && r.coverage(60, 44) > 0.95);
  NV_CHECK(r.coverage(47, 60) < 0.05 && r.coverage(60, 45) < 0.05 && r.coverage(76, 60) < 0.05);
  NV_CHECK(r.coverage(77, 60) > 0.95 && r.coverage(79, 60) > 0.95);
  NV_CHECK(r.coverage(39, 60) < 0.01 && r.coverage(80, 60) < 0.01);  // nothing outside the box

  // Blurred inset: 1 - the hole blurred by sigma 4; half coverage at the hole's edge.
  const h::BoxShadow blurred[] = {{0.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), true}};
  const Raster b = render(blurred, 0.0f);
  for (const int x : {40, 42, 44, 47}) {
    const double expected = phi(-((x + 0.5) - kInset) / 4.0);
    NV_CHECK(approx(b.coverage(x, 60), expected, 0.05));
  }
}

struct RgbPixel {
  int r = 0, g = 0, b = 0, a = 0;
};

RgbPixel sample_surface(cairo_surface_t* s, int x, int y) {
  const unsigned char* data = cairo_image_surface_get_data(s);
  const int stride = cairo_image_surface_get_stride(s);
  const uint32_t px = *reinterpret_cast<const uint32_t*>(data + y * stride + x * 4);
  return RgbPixel{static_cast<int>((px >> 16u) & 0xFFu), static_cast<int>((px >> 8u) & 0xFFu),
                  static_cast<int>(px & 0xFFu), static_cast<int>((px >> 24u) & 0xFFu)};
}

void push_u32(std::vector<uint8_t>& out, uint32_t v) {
  for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(v >> s));
}
void push_f32(std::vector<uint8_t>& out, float f) { push_u32(out, std::bit_cast<uint32_t>(f)); }

Raster snapshot_widget(GtkWidget* widget, int size) {
  GdkPaintable* paintable = gtk_widget_paintable_new(widget);
  GtkSnapshot* snapshot = gtk_snapshot_new();
  gdk_paintable_snapshot(paintable, snapshot, size, size);
  GskRenderNode* node = gtk_snapshot_free_to_node(snapshot);
  NV_CHECK(node != nullptr);
  Raster raster{std::unique_ptr<cairo_surface_t, SurfaceUnref>(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, size, size))};
  cairo_t* cr = cairo_create(raster.surface.get());
  gsk_render_node_draw(node, cr);
  cairo_destroy(cr);
  cairo_surface_flush(raster.surface.get());
  gsk_render_node_unref(node);
  g_object_unref(paintable);
  return raster;
}

void test_blend_backdrop_root_gradient_and_border_shape() {
  // 1) Root gradient `BackgroundFill` is preserved as the backdrop for a direct blended child.
  {
    std::vector<uint8_t> grad;
    push_u32(grad, 1u);       // TAG_LINEAR
    push_f32(grad, 90.0f);    // left -> right
    push_u32(grad, 2u);       // 2 stops
    push_f32(grad, 0.0f);
    push_u32(grad, h::rgba(255, 0, 0));
    push_f32(grad, 1.0f);
    push_u32(grad, h::rgba(0, 0, 255));

    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.define_resource(60u, h::kBackgroundFillKind, grad);
    w.create(1u);
    w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 60u);
    w.create(2u);
    w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(static_cast<float>(kSize)));
    w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(static_cast<float>(kSize)));
    w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 0));
    w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_MIX_BLEND_MODE, NV_BLEND_MODE_MULTIPLY);
    const uint32_t root_kids[] = {2u};
    w.set_children(1u, root_kids);

    NvGtkHost host;
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* window = present(host, kSize, kSize);
    spin();
    const Raster r = snapshot_widget(host.root_widget(), kSize);
    const RgbPixel left = sample_surface(r.surface.get(), 4, 60);
    const RgbPixel right = sample_surface(r.surface.get(), kSize - 5, 60);
    // Red * Yellow = Red on left; Blue * Yellow = Black on right.
    NV_CHECK(left.r > 220 && left.g < 35 && left.b < 35);
    NV_CHECK(right.r < 35 && right.g < 35 && right.b < 35);
    gtk_window_destroy(GTK_WINDOW(window));
    spin();
  }

  // 2) Parent `border_shape` (diamond polygon) clips `paint_parent_blend_backdrop`: inside blends
  //    red * yellow = red, while outside corners stay un-painted by the parent's diamond backdrop.
  {
    std::vector<uint8_t> diamond;
    push_u32(diamond, 2u);  // TAG_ROUNDED_POLYGON
    push_u32(diamond, 4u);
    const float pts[4][2] = {{0.5f, 0.0f}, {1.0f, 0.5f}, {0.5f, 1.0f}, {0.0f, 0.5f}};
    for (const auto& pt : pts) {
      push_f32(diamond, pt[0]); push_f32(diamond, 0.0f);
      push_f32(diamond, pt[1]); push_f32(diamond, 0.0f);
      push_f32(diamond, 0.0f);  push_f32(diamond, 0.0f);
    }

    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.define_resource(61u, h::kBoxShapeKind, diamond);
    w.create(1u);
    w.create(kFrame);
    w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(static_cast<float>(kSize)));
    w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(static_cast<float>(kSize)));
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 61u);
    w.create(kCard);
    w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(static_cast<float>(kSize)));
    w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(static_cast<float>(kSize)));
    w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 0));
    w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_MIX_BLEND_MODE, NV_BLEND_MODE_MULTIPLY);
    const uint32_t frame_kids[] = {kCard};
    w.set_children(kFrame, frame_kids);
    const uint32_t root_kids[] = {kFrame};
    w.set_children(1u, root_kids);

    NvGtkHost host;
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* window = present(host, 200, 200);
    spin();
    GtkWidget* frame = host.widget_for_node_id(kFrame);
    NV_CHECK(frame != nullptr);
    const Raster r = snapshot_widget(frame, kSize);
    const RgbPixel center = sample_surface(r.surface.get(), 60, 60);
    const RgbPixel corner = sample_surface(r.surface.get(), 4, 4);
    // Inside diamond: red * yellow = red. Outside diamond corner: yellow over transparent = yellow!
    NV_CHECK(center.r > 220 && center.g < 35 && center.b < 35);
    NV_CHECK(corner.r > 220 && corner.g > 220 && corner.b < 35);
    gtk_window_destroy(GTK_WINDOW(window));
    spin();
  }
}

}  // namespace

void nv_test_gtk_box_shadow() {
  test_outset_blur_is_the_css_gaussian();
  test_outset_spread_keeps_sharp_corners_sharp();
  test_inset_shadow_paints_inside_the_padding_box();
  test_blend_backdrop_root_gradient_and_border_shape();
}
