// CSS `box-shadow` on the GTK host: emitted as GTK CSS, painted by GTK's own shadow render nodes
// (`gtk_snapshot_append_outset_shadow` / `_inset_shadow`), never host pixel code. The widget's
// snapshot is drawn through GSK and pinned against CSS semantics: a Gaussian of sigma = blur / 2,
// no shadow under the box, sharp corners stay sharp under spread, inset shadows inside the
// padding box only.
#include "../helpers.hpp"
#include <nv/gtk/internal.hpp>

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
  GskRenderNode* node = nullptr;
  for (int attempt = 0; attempt < 40 && node == nullptr; ++attempt) {
    if (attempt > 0) g_usleep(5000);
    while (g_main_context_iteration(nullptr, FALSE)) {}
    GtkSnapshot* snapshot = gtk_snapshot_new();
    gdk_paintable_snapshot(paintable, snapshot, size, size);
    node = gtk_snapshot_free_to_node(snapshot);
  }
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
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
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

  // 3) Opaque shaped parent with visible 6pt border + 12pt inset shadow + small blended child:
  //    deferred `paint_parent_blend_backdrop` must reconstruct the outer border box so `bw` is
  //    applied once (shadow sits at [102..113] immediately inside the [114..119] border, NOT double-
  //    inset to [96..107]), paint the inset shadow after the opaque background, and redraw on removal.
  {
    std::vector<uint8_t> rect;
    push_u32(rect, 2u);  // TAG_ROUNDED_POLYGON
    push_u32(rect, 4u);
    const float pts[4][2] = {{0.0f, 0.0f}, {1.0f, 0.0f}, {1.0f, 1.0f}, {0.0f, 1.0f}};
    for (const auto& pt : pts) {
      push_f32(rect, pt[0]); push_f32(rect, 0.0f);
      push_f32(rect, pt[1]); push_f32(rect, 0.0f);
      push_f32(rect, 0.0f);  push_f32(rect, 0.0f);
    }
    const h::BoxShadow inset_s[] = {{0.0f, 0.0f, 0.0f, 12.0f, h::rgba(0, 0, 0), true}};

    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.define_resource(62u, h::kBoxShapeKind, rect);
    w.define_resource(63u, h::kBoxShadowsKind, h::encode_box_shadows(inset_s));
    w.create(1u);
    w.create(kFrame);
    w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(static_cast<float>(kSize)));
    w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(static_cast<float>(kSize)));
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
    w.set_f32(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 6.0f);
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 200, 0));
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 62u);
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 63u);
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
    w.create(kCard);
    w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(20.0f));
    w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(20.0f));
    w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 0));
    w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_MIX_BLEND_MODE, NV_BLEND_MODE_MULTIPLY);
    const uint32_t frame_kids[] = {kCard};
    w.set_children(kFrame, frame_kids);
    const uint32_t root_kids[] = {kFrame};
    w.set_children(1u, root_kids);

    NvGtkHost host(GtkHostConfig{.width = static_cast<float>(kSize), .height = static_cast<float>(kSize)});
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* window = present(host, kSize, kSize);
    spin();
    NV_CHECK(host.widget_for_node_id(kFrame) != nullptr);
    const Raster r = snapshot_widget(host.root_widget(), kSize);
    const RgbPixel border_px = sample_surface(r.surface.get(), kSize - 3, 60);    // inside 6pt green border [114..119]
    const RgbPixel pad_edge = sample_surface(r.surface.get(), kSize - 8, 60);     // x=112: immediately inside padding edge [102..113]
    const RgbPixel shadow_in = sample_surface(r.surface.get(), kSize - 17, 60);   // x=103: inner side of 12pt inset shadow
    const RgbPixel clear_in = sample_surface(r.surface.get(), kSize - 21, 60);    // x=99: clear white (would be black if double-inset!)
    NV_CHECK(border_px.a > 240 && border_px.g > 180 && border_px.r < 25 && border_px.b < 25);
    NV_CHECK(pad_edge.a > 240 && pad_edge.r < 25 && pad_edge.g < 25 && pad_edge.b < 25);
    NV_CHECK(shadow_in.a > 240 && shadow_in.r < 25 && shadow_in.g < 25 && shadow_in.b < 25);
    NV_CHECK(clear_in.a > 240 && clear_in.r > 240 && clear_in.g > 240 && clear_in.b > 240);

    // Shadow-only invalidation on a blend host must redraw `frame` so the removed inset shadow clears.
    w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 0u);
    flush(host);
    spin();
    const Raster cleared = snapshot_widget(host.root_widget(), kSize);
    const RgbPixel pad_after = sample_surface(cleared.surface.get(), kSize - 8, 60);
    const RgbPixel border_after = sample_surface(cleared.surface.get(), kSize - 3, 60);
    NV_CHECK(pad_after.a > 240 && pad_after.r > 240 && pad_after.g > 240 && pad_after.b > 240);
    NV_CHECK(border_after.a > 240 && border_after.g > 180 && border_after.r < 25 && border_after.b < 25);
    gtk_window_destroy(GTK_WINDOW(window));
    spin();
  }
}

std::vector<uint8_t> make_rect_box_shape() {
  std::vector<uint8_t> out;
  push_u32(out, 2u);  // TAG_ROUNDED_POLYGON
  push_u32(out, 4u);
  const float pts[4][2] = {{0.0f, 0.0f}, {1.0f, 0.0f}, {1.0f, 1.0f}, {0.0f, 1.0f}};
  for (const auto& pt : pts) {
    push_f32(out, pt[0]); push_f32(out, 0.0f);
    push_f32(out, pt[1]); push_f32(out, 0.0f);
    push_f32(out, 0.0f);  push_f32(out, 0.0f);
  }
  return out;
}

std::vector<uint8_t> make_diamond_box_shape() {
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

Raster render_shape_shadows_on_white(int w, int h, const graphene_rect_t& box, std::span<const uint8_t> shape,
                                     std::span<const h::BoxShadow> shadows, float bw, bool inset, bool use_cairo) {
  GtkSnapshot* snapshot = gtk_snapshot_new();
  const graphene_rect_t full = GRAPHENE_RECT_INIT(0.0f, 0.0f, static_cast<float>(w), static_cast<float>(h));
  const GdkRGBA white{1.0f, 1.0f, 1.0f, 1.0f};
  gtk_snapshot_append_color(snapshot, &white, &full);
  if (use_cairo) {
    gtk_internal::paint_box_shape_shadows_cairo(snapshot, shape, shadows, box, bw, inset);
  } else {
    GtkNodeView v{};
    v.border_shape_bytes.assign(shape.begin(), shape.end());
    v.box_shadows.assign(shadows.begin(), shadows.end());
    gtk_internal::paint_box_shape_shadows(snapshot, v, box, bw, inset);
  }
  GskRenderNode* node = gtk_snapshot_free_to_node(snapshot);
  NV_CHECK(node != nullptr);
  Raster raster{std::unique_ptr<cairo_surface_t, SurfaceUnref>(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, h))};
  cairo_t* cr = cairo_create(raster.surface.get());
  gsk_render_node_draw(node, cr);
  cairo_destroy(cr);
  cairo_surface_flush(raster.surface.get());
  gsk_render_node_unref(node);
  return raster;
}

void test_box_shape_shadows_cairo_fallback() {
  const std::vector<uint8_t> rect = make_rect_box_shape();
  const std::vector<uint8_t> diamond = make_diamond_box_shape();
  const graphene_rect_t card = GRAPHENE_RECT_INIT(kInset, kInset, kInset, kInset);

  // 1) Outset blurred shadow matches exact CSS Gaussian (sigma = blur / 2), zero inside the shape.
  {
    const h::BoxShadow s[] = {{0.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), false}};
    const Raster r = render_shape_shadows_on_white(kSize, kSize, card, rect, s, 0.0f, false, true);
    for (const int x : {39, 37, 35, 33, 31, 28}) {
      const double expected = phi(-(kInset - (x + 0.5)) / 4.0);
      NV_CHECK(approx(r.coverage(x, 60), expected, 0.04));
    }
    NV_CHECK(r.coverage(20, 60) < 0.01);
    for (const int x : {40, 45, 60, 79}) NV_CHECK(r.coverage(x, 60) < 0.01);
  }

  // 2) Outset sharp shadow (blur = 0) with offset & positive spread keeps corners sharp; huge negative spread collapses.
  {
    const h::BoxShadow s[] = {{3.0f, 2.0f, 0.0f, 6.0f, h::rgba(0, 0, 0), false}};
    const Raster r = render_shape_shadows_on_white(kSize, kSize, card, rect, s, 0.0f, false, true);
    NV_CHECK(r.coverage(37, 36) > 0.95 && r.coverage(88, 87) > 0.95);
    NV_CHECK(r.coverage(36, 36) < 0.05 && r.coverage(89, 87) < 0.05);
    NV_CHECK(r.coverage(60, 60) < 0.01);

    const h::BoxShadow collapsed[] = {{0.0f, 0.0f, 0.0f, -30.0f, h::rgba(0, 0, 0), false},
                                      {0.0f, 0.0f, 8.0f, -30.0f, h::rgba(0, 0, 0), false}};
    const Raster empty = render_shape_shadows_on_white(kSize, kSize, card, rect, collapsed, 0.0f, false, true);
    NV_CHECK(empty.coverage(38, 60) < 0.01 && empty.coverage(60, 60) < 0.01);
  }

  // 3) Inset sharp, blurred, border-width-clipped, collapsed-hole, and negative-spread shadows.
  {
    const h::BoxShadow sharp[] = {{2.0f, 0.0f, 0.0f, 5.0f, h::rgba(0, 0, 0), true}};
    const Raster r = render_shape_shadows_on_white(kSize, kSize, card, rect, sharp, 0.0f, true, true);
    NV_CHECK(r.coverage(40, 60) > 0.95 && r.coverage(46, 60) > 0.95 && r.coverage(77, 60) > 0.95);
    NV_CHECK(r.coverage(47, 60) < 0.05 && r.coverage(76, 60) < 0.05);
    NV_CHECK(r.coverage(39, 60) < 0.01 && r.coverage(80, 60) < 0.01);

    const h::BoxShadow blurred[] = {{0.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), true}};
    const Raster b = render_shape_shadows_on_white(kSize, kSize, card, rect, blurred, 0.0f, true, true);
    for (const int x : {40, 42, 44, 47}) {
      const double expected = phi(-((x + 0.5) - kInset) / 4.0);
      NV_CHECK(approx(b.coverage(x, 60), expected, 0.05));
    }
    NV_CHECK(b.coverage(39, 60) < 0.01 && b.coverage(80, 60) < 0.01);

    // Border width bw = 6 clips inset shadow strictly inside [46..74].
    const Raster bw_r = render_shape_shadows_on_white(kSize, kSize, card, rect, blurred, 6.0f, true, true);
    NV_CHECK(bw_r.coverage(42, 60) < 0.01 && bw_r.coverage(46, 60) > 0.35 && bw_r.coverage(76, 60) < 0.01);

    // Huge positive spread collapses the hole -> solid shadow inside padding box.
    const h::BoxShadow solid_in[] = {{0.0f, 0.0f, 8.0f, 30.0f, h::rgba(0, 0, 0), true}};
    const Raster sr = render_shape_shadows_on_white(kSize, kSize, card, rect, solid_in, 4.0f, true, true);
    NV_CHECK(sr.coverage(60, 60) > 0.95 && sr.coverage(42, 60) < 0.01);

    // Negative spread pushes the hole outside the box -> edge coverage stays low.
    const h::BoxShadow neg_in[] = {{0.0f, 0.0f, 8.0f, -12.0f, h::rgba(0, 0, 0), true}};
    const Raster nr = render_shape_shadows_on_white(kSize, kSize, card, rect, neg_in, 0.0f, true, true);
    NV_CHECK(nr.coverage(40, 60) < 0.05 && nr.coverage(60, 60) < 0.01);
  }

  // 4) Non-rectangular diamond `border_shape`: pixel parity between Cairo (<4.10) and GSK (>=4.10).
  {
    const graphene_rect_t dbox = GRAPHENE_RECT_INIT(30.0f, 30.0f, 60.0f, 60.0f);
    const h::BoxShadow outer[] = {{4.0f, 4.0f, 10.0f, 2.0f, h::rgba(0, 0, 0, 180), false}};
    const Raster cairo_out = render_shape_shadows_on_white(kSize, kSize, dbox, diamond, outer, 0.0f, false, true);
    const Raster gsk_out = render_shape_shadows_on_white(kSize, kSize, dbox, diamond, outer, 0.0f, false, false);
    NV_CHECK(cairo_out.coverage(60, 60) < 0.01);   // inside diamond stays clear
    NV_CHECK(cairo_out.coverage(82, 78) > 0.25);   // visible outside bottom-right sloped edge
    double max_diff_out = 0.0;
    for (int y = 0; y < kSize; ++y) {
      for (int x = 0; x < kSize; ++x) {
        max_diff_out = std::max(max_diff_out, std::fabs(cairo_out.coverage(x, y) - gsk_out.coverage(x, y)));
      }
    }
    NV_CHECK(max_diff_out <= 0.08);

    const h::BoxShadow inner[] = {{2.0f, 2.0f, 8.0f, 0.0f, h::rgba(0, 0, 0, 200), true}};
    const Raster cairo_in = render_shape_shadows_on_white(kSize, kSize, dbox, diamond, inner, 0.0f, true, true);
    const Raster gsk_in = render_shape_shadows_on_white(kSize, kSize, dbox, diamond, inner, 0.0f, true, false);
    NV_CHECK(cairo_in.coverage(10, 10) < 0.01);   // outside diamond stays clear
    NV_CHECK(cairo_in.coverage(48, 48) > 0.15);   // visible inside top-left sloped edge
    double max_diff_in = 0.0;
    for (int y = 0; y < kSize; ++y) {
      for (int x = 0; x < kSize; ++x) {
        max_diff_in = std::max(max_diff_in, std::fabs(cairo_in.coverage(x, y) - gsk_in.coverage(x, y)));
      }
    }
    NV_CHECK(max_diff_in <= 0.10);
  }

  // 5) Large offset outer shadow (`offset_x = 1500px`): tight cast-centered raster bounds must
  //    preserve full sharpness and exact CSS Gaussian profile (sigma = 4) without downscaling.
  {
    const graphene_rect_t far_left = GRAPHENE_RECT_INIT(-1460.0f, kInset, kInset, kInset);
    const h::BoxShadow far_shadow[] = {{1500.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), false}};
    const Raster r = render_shape_shadows_on_white(kSize, kSize, far_left, rect, far_shadow, 0.0f, false, true);
    for (const int x : {39, 37, 35, 33, 31, 28}) {
      const double expected = phi(-(kInset - (x + 0.5)) / 4.0);
      NV_CHECK(approx(r.coverage(x, 60), expected, 0.04));
    }
    NV_CHECK(r.coverage(60, 60) > 0.95);  // center of shifted shadow is fully opaque (box is off-screen at -1460)
  }

  // 5b) Wide acute diamond (`240 x 60`, positive spread 10, blur 2): miter tips extend ~41.2 pt
  //     horizontally (past `2 * spread = 20`); exact resolved cast bounds must not crop either tip
  //     on either Cairo (<4.10) or GSK (>=4.10).
  {
    const graphene_rect_t wide_d = GRAPHENE_RECT_INIT(60.0f, 60.0f, 240.0f, 60.0f);
    const h::BoxShadow acute[] = {{0.0f, 0.0f, 2.0f, 10.0f, h::rgba(0, 0, 0), false}};
    for (const bool use_cairo : {true, false}) {
      const Raster r = render_shape_shadows_on_white(360, 180, wide_d, diamond, acute, 0.0f, false, use_cairo);
      NV_CHECK(r.coverage(180, 90) < 0.01);  // interior of diamond stays clear
      NV_CHECK(r.coverage(24, 90) > 0.50);   // 36 pt left of tip (well past 2*spread = 20)
      NV_CHECK(r.coverage(336, 90) > 0.50);  // 36 pt right of tip
    }
  }

  // 6) Stacking order (first shadow on top) & extreme aspect / degenerate boxes.
  {
    const h::BoxShadow stacked[] = {{0.0f, 0.0f, 0.0f, 6.0f, h::rgba(255, 0, 0), false},
                                    {0.0f, 0.0f, 0.0f, 6.0f, h::rgba(0, 0, 255), false}};
    const Raster r = render_shape_shadows_on_white(kSize, kSize, card, rect, stacked, 0.0f, false, true);
    const RgbPixel px = sample_surface(r.surface.get(), 37, 60);
    NV_CHECK(px.r > 230 && px.b < 20);
  }
  {
    const h::BoxShadow s[] = {{0.0f, 0.0f, 6.0f, 0.0f, h::rgba(0, 0, 0), false}};
    // Wide pill, tall pill, 1x1, and 0x40/40x0 degenerate boxes must never crash.
    (void)render_shape_shadows_on_white(240, 60, GRAPHENE_RECT_INIT(20.0f, 20.0f, 200.0f, 20.0f), rect, s, 0.0f, false, true);
    (void)render_shape_shadows_on_white(60, 240, GRAPHENE_RECT_INIT(20.0f, 20.0f, 20.0f, 200.0f), rect, s, 0.0f, false, true);
    (void)render_shape_shadows_on_white(20, 20, GRAPHENE_RECT_INIT(10.0f, 10.0f, 1.0f, 1.0f), rect, s, 0.0f, false, true);
    const Raster zero =
        render_shape_shadows_on_white(40, 40, GRAPHENE_RECT_INIT(10.0f, 10.0f, 0.0f, 20.0f), rect, s, 0.0f, false, true);
    NV_CHECK(zero.coverage(10, 20) < 0.01);
  }
}

void test_box_shape_radial_gradient_ellipse() {
  std::vector<uint8_t> radial;
  push_u32(radial, 2u);    // TAG_RADIAL
  push_f32(radial, 0.5f);  // center_x
  push_f32(radial, 0.5f);  // center_y
  push_f32(radial, 1.0f);  // radius
  push_u32(radial, 2u);    // 2 stops
  push_f32(radial, 0.0f);
  push_u32(radial, h::rgba(255, 0, 0));
  push_f32(radial, 1.0f);
  push_u32(radial, h::rgba(0, 0, 255));

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.define_resource(70u, h::kBackgroundFillKind, radial);
  w.define_resource(71u, h::kBoxShapeKind, make_diamond_box_shape());
  w.create(1u);
  w.create(kFrame);
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(240.0f));
  w.set(kFrame, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(60.0f));
  w.set(kFrame, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.create(kCard);
  w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(240.0f));
  w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(60.0f));
  w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND_FILL, 70u);
  w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 71u);
  const uint32_t frame_kids[] = {kCard};
  w.set_children(kFrame, frame_kids);
  const uint32_t root_kids[] = {kFrame};
  w.set_children(1u, root_kids);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 260, 80);
  spin();
  GtkWidget* frame = host.widget_for_node_id(kFrame);
  NV_CHECK(frame != nullptr);
  // Snapshot the parent frame so `NvGtkMaskFixed` paints `kCard`'s shaped radial gradient before snapshotting `kCard`.
  GdkPaintable* paintable = gtk_widget_paintable_new(frame);
  GtkSnapshot* snapshot = gtk_snapshot_new();
  gdk_paintable_snapshot(paintable, snapshot, 240, 60);
  GskRenderNode* node = gtk_snapshot_free_to_node(snapshot);
  NV_CHECK(node != nullptr);
  Raster r{std::unique_ptr<cairo_surface_t, SurfaceUnref>(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 240, 60))};
  cairo_t* cr = cairo_create(r.surface.get());
  gsk_render_node_draw(node, cr);
  cairo_destroy(cr);
  cairo_surface_flush(r.surface.get());
  gsk_render_node_unref(node);
  g_object_unref(paintable);

  const RgbPixel center = sample_surface(r.surface.get(), 120, 30);
  const RgbPixel half_h = sample_surface(r.surface.get(), 180, 30);  // cx + 0.5 * rx (rx = 120)
  const RgbPixel half_v = sample_surface(r.surface.get(), 120, 45);  // cy + 0.5 * ry (ry = 30)
  const RgbPixel corner = sample_surface(r.surface.get(), 4, 4);     // outside diamond -> white frame
  NV_CHECK(center.r > 240 && center.b < 15);
  NV_CHECK(std::abs(half_h.r - 128) <= 10 && std::abs(half_v.r - 128) <= 10);
  NV_CHECK(std::abs(half_h.r - half_v.r) <= 8 && std::abs(half_h.b - half_v.b) <= 8);
  NV_CHECK(corner.r > 240 && corner.g > 240 && corner.b > 240);
  gtk_window_destroy(GTK_WINDOW(window));
  spin();
}

std::vector<uint8_t> make_star_path_shape(bool non_zero) {
  std::vector<uint8_t> out;
  push_u32(out, non_zero ? NV_BOX_SHAPE_TAG_PATH_NONZERO : 7u);
  push_u32(out, 6u);
  const float pts[5][2] = {{50.0f, 0.0f}, {80.0f, 100.0f}, {0.0f, 38.0f}, {100.0f, 38.0f}, {20.0f, 100.0f}};
  for (int i = 0; i < 5; ++i) {
    push_u32(out, i == 0 ? 0u : 1u);
    push_f32(out, 0.0f); push_f32(out, pts[i][0]);
    push_f32(out, 0.0f); push_f32(out, pts[i][1]);
  }
  push_u32(out, 4u);
  return out;
}

void test_box_shape_shadows_nonzero_vs_evenodd_star() {
  const auto nz = make_star_path_shape(true), eo = make_star_path_shape(false);
  const graphene_rect_t box = GRAPHENE_RECT_INIT(20.0f, 20.0f, 100.0f, 100.0f);
  const h::BoxShadow outer_sharp[] = {{24.0f, 0.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false}};
  const h::BoxShadow outer_blur[] = {{24.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), false}};
  const h::BoxShadow inset_same[] = {{4.0f, 0.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), true}};
  const h::BoxShadow inset_far[] = {{60.0f, 0.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), true}};
  for (const bool use_cairo : {true, false}) {
    // Center (70, 72) is winding 2: excluded from NonZero outer shadow, visible in EvenOdd hole.
    const Raster nz_os = render_shape_shadows_on_white(160, 140, box, nz, outer_sharp, 0.0f, false, use_cairo);
    const Raster eo_os = render_shape_shadows_on_white(160, 140, box, eo, outer_sharp, 0.0f, false, use_cairo);
    NV_CHECK(nz_os.coverage(70, 72) < 0.02);
    NV_CHECK(eo_os.coverage(70, 72) > 0.90);
    const Raster nz_ob = render_shape_shadows_on_white(160, 140, box, nz, outer_blur, 0.0f, false, use_cairo);
    const Raster eo_ob = render_shape_shadows_on_white(160, 140, box, eo, outer_blur, 0.0f, false, use_cairo);
    NV_CHECK(nz_ob.coverage(70, 72) < 0.02);
    NV_CHECK(eo_ob.coverage(70, 72) > 0.50);
    // Inset shadow: center stays clear when inside shifted NonZero hole, fills when hole moves away.
    const Raster nz_is = render_shape_shadows_on_white(160, 140, box, nz, inset_same, 0.0f, true, use_cairo);
    NV_CHECK(nz_is.coverage(70, 72) < 0.02);
    const Raster nz_if = render_shape_shadows_on_white(160, 140, box, nz, inset_far, 0.0f, true, use_cairo);
    const Raster eo_if = render_shape_shadows_on_white(160, 140, box, eo, inset_far, 0.0f, true, use_cairo);
    NV_CHECK(nz_if.coverage(70, 72) > 0.90);
    NV_CHECK(eo_if.coverage(70, 72) < 0.02);
  }
}

}  // namespace

void nv_test_gtk_box_shadow() {
  test_outset_blur_is_the_css_gaussian();
  test_outset_spread_keeps_sharp_corners_sharp();
  test_inset_shadow_paints_inside_the_padding_box();
  test_blend_backdrop_root_gradient_and_border_shape();
  test_box_shape_shadows_cairo_fallback();
  test_box_shape_radial_gradient_ellipse();
  test_box_shape_shadows_nonzero_vs_evenodd_star();
}
