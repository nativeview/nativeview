// GTK host `nv.svg`: zero-plugin no-op check plus (when `NV_MOD_SVG` is linked) the shared
// cross-host fixture painted through cairo paths and live `nv.svg` nodes painted inside
// `GtkFixed::snapshot` (`GTK_IS_FIXED`, zero `GtkDrawingArea`, tint / republish redraws, detach).
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/svg/svg.hpp>
#include <nv/svg/testing/illustration_fixture.hpp>
#include <nv/svg/testing/native_fixture.hpp>

#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace fixture = nv::svg::fixture;
namespace h = nv::host;

struct Surface {
  cairo_surface_t* s;
  bool drawn = false;

  Surface(int w, int hgt) : s(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, hgt)) {}
  ~Surface() { cairo_surface_destroy(s); }

  fixture::Rgba8 operator()(int x, int y) const {
    const unsigned char* row = cairo_image_surface_get_data(s) + y * cairo_image_surface_get_stride(s);
    const uint32_t argb = *reinterpret_cast<const uint32_t*>(row + x * 4);  // premultiplied
    const uint32_t a = argb >> 24u;
    const auto un = [a](uint32_t c) { return static_cast<uint8_t>(a == 0u ? 0u : c * 255u / a); };
    return {un((argb >> 16u) & 0xFFu), un((argb >> 8u) & 0xFFu), un(argb & 0xFFu), static_cast<uint8_t>(a)};
  }
};

void test_svg_zero_plugin_noop() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(100.0f));
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NvGtkHost host;  // zero plugins registered
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* widget = host.widget_for_node_id(kSvg);
  NV_CHECK(widget != nullptr && gtk_internal::is_paint_fixed(widget) && !GTK_IS_FIXED(widget) && !GTK_IS_DRAWING_AREA(widget));
  NV_CHECK(host.component_redraw_count_for_node_id(kSvg) == 0u);
  Surface surf(100, 100);
  cairo_t* cr = cairo_create(surf.s);
  NV_CHECK(!host.paint_node_to_cairo(kSvg, cr, 100.0, 100.0));
  cairo_destroy(cr);
}

#if NV_MOD_SVG
Surface paint_direct(int w, int hgt, std::span<const uint8_t> bytes, std::optional<uint32_t> tint) {
  Surface out(w, hgt);
  cairo_t* cr = cairo_create(out.s);
  out.drawn = nv::svg_gtk::render_svg_to_cairo(cr, w, hgt, bytes, tint);
  cairo_destroy(cr);
  cairo_surface_flush(out.s);
  return out;
}

Surface paint_host_node(const NvGtkHost& host, uint32_t node_id, int w, int hgt) {
  Surface out(w, hgt);
  cairo_t* cr = cairo_create(out.s);
  out.drawn = host.paint_node_to_cairo(node_id, cr, w, hgt);
  cairo_destroy(cr);
  cairo_surface_flush(out.s);
  return out;
}

void test_cairo_fixture() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const Surface square = paint_direct(100, 100, bytes, std::nullopt);
  NV_CHECK(square.drawn);
  NV_CHECK(fixture::check_pixels(square, 0, false, "cairo 100x100") == 0);
  const Surface wide = paint_direct(200, 100, bytes, std::nullopt);
  NV_CHECK(fixture::check_pixels(wide, 50, false, "cairo 200x100") == 0);
  NV_CHECK(wide(20, 20).a == 0u && wide(180, 20).a == 0u);
  const uint32_t tint = fixture::tint();
  const Surface tinted = paint_direct(100, 100, bytes, tint);
  NV_CHECK(fixture::check_pixels(tinted, 0, true, "cairo tint") == 0);
  const Surface doubled = paint_direct(200, 200, bytes, std::nullopt);  // strokes scale with the picture
  NV_CHECK(fixture::near_rgba8(doubled(50, 117), {0u, 0u, 0u, 153u}) && doubled(50, 127).a == 0u);

  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 77u;
  for (const std::vector<uint8_t>& bad :
       {std::vector<uint8_t>{}, std::vector<uint8_t>(bytes.begin(), bytes.end() - 4), unknown}) {
    const Surface s = paint_direct(20, 20, bad, std::nullopt);
    NV_CHECK(!s.drawn && s(10, 10).a == 0u);
  }
  NV_CHECK(!nv::svg_gtk::render_svg_to_cairo(nullptr, 10.0, 10.0, bytes, std::nullopt));
}

void test_svg_nodes() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(100.0f));
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* area = host.widget_for_node_id(kSvg);
  NV_CHECK(area != nullptr && gtk_internal::is_paint_fixed(area) && !GTK_IS_FIXED(area) && !GTK_IS_DRAWING_AREA(area));
  NV_CHECK(request_width(area) == 100 && request_height(area) == 100);
  NV_CHECK(host.component_redraw_count_for_node_id(kSvg) == 1u);
  const Surface initial = paint_host_node(host, kSvg, 100, 100);
  NV_CHECK(initial.drawn && fixture::check_pixels(initial, 0, false, "gtk node initial") == 0);

  // Unrelated change: no redraw.
  w.set(kSvg, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kSvg) == 1u);
  // Tint: one redraw, painted in the tint.
  const uint32_t tint = fixture::tint();
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_TINT, tint);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kSvg) == 2u);
  const Surface px = paint_host_node(host, kSvg, 100, 100);
  NV_CHECK(px.drawn && fixture::check_pixels(px, 0, true, "gtk node tint") == 0);
  // Same id republished with broken bytes: one redraw, paints nothing.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nv::svg::kSvgPictureKind, broken);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kSvg) == 3u);
  NV_CHECK(!paint_host_node(host, kSvg, 100, 100).drawn);
  NV_CHECK(host.widget_for_node_id(kSvg) == area);
  // Detaching the svg row leaves the plain GtkFixed view with no active paint.
  w.detach(kSvg, NV_TABLE_SVG_DESC);
  flush(host);
  NV_CHECK(host.widget_for_node_id(kSvg) == area && gtk_internal::is_paint_fixed(area));
  NV_CHECK(!paint_host_node(host, kSvg, 100, 100).drawn);
}

/// Exercises `NvGtkPaintFixed::snapshot` directly via `gtk_snapshot_new()` and verifies that
/// padded `node.content` insets translate and clip Cairo to the inner content rect.
void test_gtk_snapshot_with_padding_insets() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(120.0f));
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(120.0f));
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_LEFT, h::length_points(10.0f));
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(10.0f));
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_RIGHT, h::length_points(10.0f));
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_BOTTOM, h::length_points(10.0f));
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* area = host.widget_for_node_id(kSvg);
  NV_CHECK(area != nullptr && gtk_internal::is_paint_fixed(area));
  gtk_widget_allocate(area, 120, 120, -1, nullptr);
  GtkSnapshot* snap = gtk_snapshot_new();
  GTK_WIDGET_GET_CLASS(area)->snapshot(area, snap);
  GskRenderNode* rn = gtk_snapshot_free_to_node(snap);
  NV_CHECK(rn != nullptr);
  Surface surf(120, 120);
  cairo_t* cr = cairo_create(surf.s);
  gsk_render_node_draw(rn, cr);
  cairo_destroy(cr);
  cairo_surface_flush(surf.s);
  gsk_render_node_unref(rn);

  // Outer 10px padding band stays transparent; 100x100 SVG content sits at (10, 10).
  NV_CHECK(surf(5, 5).a == 0u && surf(115, 115).a == 0u);
  const auto shifted = [&](int x, int y) { return surf(x + 10, y + 10); };
  NV_CHECK(fixture::check_pixels(shifted, 0, false, "gtk snapshot padded 100x100") == 0);
}

void test_cairo_illustration_subset() {
  const Surface grad = paint_direct(100, 100, fixture::linear_and_radial_gradient_bytes(), std::nullopt);
  NV_CHECK(grad.drawn);
  NV_CHECK(grad(2, 20).r >= 240u && grad(2, 20).b <= 15u);
  NV_CHECK(std::abs(int(grad(50, 20).r) - 128) <= 8 && std::abs(int(grad(50, 20).b) - 128) <= 8);
  NV_CHECK(grad(98, 20).b >= 240u && grad(98, 20).r <= 15u);
  NV_CHECK(grad(50, 77).g >= 240u && grad(50, 77).r <= 15u);
  NV_CHECK(grad(50, 95).r >= 230u && grad(50, 95).g >= 230u);

  const Surface dash = paint_direct(100, 100, fixture::dashed_stroke_bytes(), std::nullopt);
  NV_CHECK(dash.drawn);
  NV_CHECK(dash(10, 20).r >= 250u && dash(30, 20).a == 0u && dash(50, 20).r >= 250u);
  NV_CHECK(dash(10, 50).a == 0u && dash(30, 50).g >= 250u);
  NV_CHECK(dash(10, 80).b >= 250u && dash(30, 80).b >= 250u);

  const Surface clip = paint_direct(100, 100, fixture::evenodd_clip_bytes(), std::nullopt);
  NV_CHECK(clip.drawn);
  NV_CHECK(clip(20, 20).r >= 250u && clip(50, 50).a == 0u && clip(95, 95).a == 0u && clip(4, 4).b >= 250u);

  const Surface op = paint_direct(100, 100, fixture::isolated_opacity_layer_bytes(), std::nullopt);
  NV_CHECK(op.drawn);
  NV_CHECK(std::abs(int(op(50, 50).a) - 128) <= 4 && std::abs(int(op(20, 20).a) - 128) <= 4);

  const Surface fx = paint_direct(200, 100, fixture::blur_and_shadow_bytes(), std::nullopt);
  NV_CHECK(fx.drawn);
  NV_CHECK(fx(50, 50).b >= 240u && fx(73, 50).a > 15u && fx(73, 50).a < 230u && fx(5, 5).a == 0u);
  NV_CHECK(fx(140, 40).r >= 245u && fx(165, 65).g >= 200u && fx(165, 65).a >= 150u && fx(114, 14).a == 0u);
}
#endif

}  // namespace

void nv_test_gtk_svg() {
  test_svg_zero_plugin_noop();
#if NV_MOD_SVG
  test_cairo_fixture();
  test_cairo_illustration_subset();
  test_svg_nodes();
  test_gtk_snapshot_with_padding_insets();
#endif
}
