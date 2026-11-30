// GTK host `nve.svg`: the shared cross-host fixture painted through cairo paths (fill rules, true
// quadratic / cubic curves, round strokes, meet aspect, tint, hostile payloads) and live `nve.svg`
// nodes (`GtkDrawingArea`, picture bytes, tint / republish redraws, no spurious redraws, detach).
#include "gtk_test_helpers.hpp"

#include <nve_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nve::gtk;
using namespace nve::gtk::test;
namespace fixture = nve::svg::fixture;
namespace h = nve::host;

/// Renders `bytes` into a fresh `w x h` ARGB32 surface and returns a straight-RGBA sampler.
struct Surface {
  cairo_surface_t* s;
  bool drawn;

  Surface(int w, int hgt, std::span<const uint8_t> bytes, std::optional<uint32_t> tint)
      : s(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, hgt)) {
    cairo_t* cr = cairo_create(s);
    drawn = render_svg_to_cairo(cr, w, hgt, bytes, tint);
    cairo_destroy(cr);
    cairo_surface_flush(s);
  }
  ~Surface() { cairo_surface_destroy(s); }

  fixture::Rgba8 operator()(int x, int y) const {
    const unsigned char* row = cairo_image_surface_get_data(s) + y * cairo_image_surface_get_stride(s);
    const uint32_t argb = *reinterpret_cast<const uint32_t*>(row + x * 4);  // premultiplied
    const uint32_t a = argb >> 24u;
    const auto un = [a](uint32_t c) { return static_cast<uint8_t>(a == 0u ? 0u : c * 255u / a); };
    return {un((argb >> 16u) & 0xFFu), un((argb >> 8u) & 0xFFu), un(argb & 0xFFu), static_cast<uint8_t>(a)};
  }
};

void test_cairo_fixture() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const Surface square(100, 100, bytes, std::nullopt);
  NVE_CHECK(square.drawn);
  NVE_CHECK(fixture::check_pixels(square, 0, false, "cairo 100x100") == 0);
  const Surface wide(200, 100, bytes, std::nullopt);
  NVE_CHECK(fixture::check_pixels(wide, 50, false, "cairo 200x100") == 0);
  NVE_CHECK(wide(20, 20).a == 0u && wide(180, 20).a == 0u);
  const uint32_t tint = fixture::tint();
  const Surface tinted(100, 100, bytes, tint);
  NVE_CHECK(fixture::check_pixels(tinted, 0, true, "cairo tint") == 0);
  const Surface doubled(200, 200, bytes, std::nullopt);  // strokes scale with the picture
  // The untinted `currentColor` stroke: black at 60 % (alpha 153).
  NVE_CHECK(fixture::near_rgba8(doubled(50, 117), {0u, 0u, 0u, 153u}) && doubled(50, 127).a == 0u);

  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 77u;
  for (const std::vector<uint8_t>& bad :
       {std::vector<uint8_t>{}, std::vector<uint8_t>(bytes.begin(), bytes.end() - 4), unknown}) {
    const Surface s(20, 20, bad, std::nullopt);
    NVE_CHECK(!s.drawn && s(10, 10).a == 0u);
  }
  NVE_CHECK(!render_svg_to_cairo(nullptr, 10.0, 10.0, bytes, std::nullopt));
}

void test_svg_nodes() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  w.set(kSvg, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_WIDTH, h::length_points(100.0f));
  w.set(kSvg, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  w.define_resource(5u, nve::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NveGtkHost host;
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* area = host.widget_for_node_id(kSvg);
  NVE_CHECK(area != nullptr && GTK_IS_DRAWING_AREA(area));
  NVE_CHECK(gtk_drawing_area_get_content_width(GTK_DRAWING_AREA(area)) == 100);
  const auto shown = host.svg_for_node_id(kSvg);
  NVE_CHECK(std::ranges::equal(shown.first, bytes) && !shown.second);
  NVE_CHECK(host.canvas_redraw_count_for_node_id(kSvg) == 1u);

  // Unrelated change: no redraw.
  w.set(kSvg, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NVE_CHECK(host.canvas_redraw_count_for_node_id(kSvg) == 1u);
  // Tint: one redraw, painted in the tint.
  const uint32_t tint = fixture::tint();
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_TINT, tint);
  flush(host);
  NVE_CHECK(host.canvas_redraw_count_for_node_id(kSvg) == 2u);
  const auto tinted = host.svg_for_node_id(kSvg);
  NVE_CHECK(tinted.second == tint);
  const Surface px(100, 100, tinted.first, tinted.second);
  NVE_CHECK(fixture::check_pixels(px, 0, true, "gtk node tint") == 0);
  // Same id republished with new bytes: one redraw with them.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nve::svg::kSvgPictureKind, broken);
  flush(host);
  NVE_CHECK(host.canvas_redraw_count_for_node_id(kSvg) == 3u);
  NVE_CHECK(std::ranges::equal(host.svg_for_node_id(kSvg).first, broken));
  NVE_CHECK(host.widget_for_node_id(kSvg) == area);
  // Detaching the svg row turns the node back into a plain view.
  w.detach(kSvg, NVE_TABLE_SVG_DESC);
  flush(host);
  NVE_CHECK(GTK_IS_FIXED(host.widget_for_node_id(kSvg)) && host.svg_for_node_id(kSvg).first.empty());
}

}  // namespace

void nve_test_gtk_svg() {
  test_cairo_fixture();
  test_svg_nodes();
}
