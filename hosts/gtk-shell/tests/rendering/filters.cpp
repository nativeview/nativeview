// GTK4 `Visual::backdrop_filter` and CPU filter completeness (morphology, directional blur,
// drop-shadow spread), verified pixel-by-pixel through `gtk_widget_paintable_new` + GSK.
#include "../helpers.hpp"
#include <nv/gtk/internal.hpp>

#include <bit>
#include <cstring>
#include <memory>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

struct SurfaceUnref {
  void operator()(cairo_surface_t* s) const noexcept { cairo_surface_destroy(s); }
};

struct Px {
  uint8_t r, g, b, a;
};

struct StageSpec {
  uint32_t kind = 0u;
  float f[20]{};
  uint32_t color = 0u;
};

std::vector<uint8_t> encode_filter_stages(std::span<const StageSpec> stages) {
  std::vector<uint32_t> words;
  words.reserve(4u + stages.size() * 22u);
  words.push_back(0u);  // function_count
  words.push_back(static_cast<uint32_t>(stages.size()));
  words.push_back(4u);  // stage_offset
  words.push_back(0u);  // material_hint
  for (const StageSpec& s : stages) {
    words.push_back(s.kind);
    for (int k = 0; k < 20; ++k) words.push_back(std::bit_cast<uint32_t>(s.f[k]));
    words.push_back(s.color);
  }
  std::vector<uint8_t> bytes(words.size() * 4u);
  std::memcpy(bytes.data(), words.data(), bytes.size());
  return bytes;
}

Px sample(cairo_surface_t* s, int x, int y) {
  const unsigned char* data = cairo_image_surface_get_data(s);
  const int stride = cairo_image_surface_get_stride(s);
  const uint32_t p = *reinterpret_cast<const uint32_t*>(data + y * stride + x * 4);
  return {
      static_cast<uint8_t>((p >> 16u) & 0xFFu),
      static_cast<uint8_t>((p >> 8u) & 0xFFu),
      static_cast<uint8_t>(p & 0xFFu),
      static_cast<uint8_t>((p >> 24u) & 0xFFu),
  };
}

std::unique_ptr<cairo_surface_t, SurfaceUnref> snap_frame(NvGtkHost& host, uint32_t frame_id, int w, int h) {
  GtkWidget* window = present(host, w + 40, h + 40);
  spin();
  GtkWidget* frame = host.widget_for_node_id(frame_id);
  NV_CHECK(frame != nullptr);
  GdkPaintable* paintable = gtk_widget_paintable_new(frame);
  GtkSnapshot* snap = gtk_snapshot_new();
  gdk_paintable_snapshot(paintable, snap, w, h);
  GskRenderNode* node = gtk_snapshot_free_to_node(snap);
  NV_CHECK(node != nullptr);
  std::unique_ptr<cairo_surface_t, SurfaceUnref> surf(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, h));
  cairo_t* cr = cairo_create(surf.get());
  gsk_render_node_draw(node, cr);
  cairo_destroy(cr);
  cairo_surface_flush(surf.get());
  gsk_render_node_unref(node);
  g_object_unref(paintable);
  gtk_window_destroy(GTK_WINDOW(window));
  spin();
  return surf;
}

void place(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height, uint32_t bg) {
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
  if (bg != 0u) w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, bg);
}

void test_gtk_backdrop_filter_inverts_and_blurs() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  place(w, 2u, 0.0f, 0.0f, 200.0f, 100.0f, h::rgba(255, 255, 255));
  place(w, 3u, 0.0f, 0.0f, 100.0f, 100.0f, h::rgba(255, 0, 0));
  place(w, 4u, 100.0f, 0.0f, 100.0f, 100.0f, h::rgba(0, 0, 255));
  place(w, 5u, 20.0f, 20.0f, 60.0f, 60.0f, 0u);  // backdrop invert over red
  place(w, 6u, 80.0f, 20.0f, 60.0f, 60.0f, 0u);  // backdrop blur across red/blue seam
  StageSpec inv{};
  inv.kind = NV_FILTER_STAGE_MATRIX;
  const float m[20] = {-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0};
  std::memcpy(inv.f, m, sizeof(m));
  StageSpec blur{};
  blur.kind = NV_FILTER_STAGE_BLUR;
  blur.f[0] = 8.0f;
  w.define_resource(61u, h::kFilterListKind, encode_filter_stages(std::span(&inv, 1u)));
  w.define_resource(62u, h::kFilterListKind, encode_filter_stages(std::span(&blur, 1u)));
  w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKDROP_FILTER, 61u);
  w.set(6u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKDROP_FILTER, 62u);
  const uint32_t fk[] = {3u, 4u, 5u, 6u};
  w.set_children(2u, fk);
  const uint32_t rk[] = {2u};
  w.set_children(1u, rk);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto surf = snap_frame(host, 2u, 200, 100);
  const Px out_red = sample(surf.get(), 10, 50);
  const Px inv_px = sample(surf.get(), 50, 50);
  const Px seam_px = sample(surf.get(), 100, 50);
  NV_CHECK(out_red.r > 235 && out_red.g < 20 && out_red.b < 20);
  NV_CHECK(inv_px.r < 25 && inv_px.g > 230 && inv_px.b > 230);
  NV_CHECK(seam_px.r > 60 && seam_px.b > 60);
}

void test_gtk_morphology_directional_blur_and_spread_shadow() {
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  place(w, 2u, 0.0f, 0.0f, 240.0f, 100.0f, h::rgba(255, 255, 255));
  place(w, 3u, 20.0f, 30.0f, 40.0f, 40.0f, h::rgba(255, 0, 0));   // dilate rx=6, ry=0
  place(w, 4u, 100.0f, 30.0f, 40.0f, 40.0f, h::rgba(0, 180, 0));  // directional blur 0 deg
  place(w, 5u, 180.0f, 30.0f, 40.0f, 40.0f, h::rgba(255, 0, 0));  // drop-shadow spread +6 blue

  StageSpec dil{};
  dil.kind = NV_FILTER_STAGE_MORPHOLOGY;
  dil.f[0] = 0.0f; dil.f[1] = 6.0f; dil.f[2] = 0.0f;
  StageSpec db{};
  db.kind = NV_FILTER_STAGE_DIRECTIONAL_BLUR;
  db.f[0] = 6.0f; db.f[1] = 0.0f;
  StageSpec sh{};
  sh.kind = NV_FILTER_STAGE_DROP_SHADOW;
  sh.f[0] = 0.0f; sh.f[1] = 0.0f; sh.f[2] = 0.0f; sh.f[3] = 6.0f;
  sh.color = h::rgba(0, 0, 255);

  w.define_resource(71u, h::kFilterListKind, encode_filter_stages(std::span(&dil, 1u)));
  w.define_resource(72u, h::kFilterListKind, encode_filter_stages(std::span(&db, 1u)));
  w.define_resource(73u, h::kFilterListKind, encode_filter_stages(std::span(&sh, 1u)));
  w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_FILTER, 71u);
  w.set(4u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_FILTER, 72u);
  w.set(5u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_FILTER, 73u);
  const uint32_t fk[] = {3u, 4u, 5u};
  w.set_children(2u, fk);
  const uint32_t rk[] = {2u};
  w.set_children(1u, rk);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto surf = snap_frame(host, 2u, 240, 100);

  // Dilate rx=6 expands red at x=16, y=50; leaves y=26 white.
  const Px dil_x = sample(surf.get(), 16, 50);
  const Px dil_y = sample(surf.get(), 40, 26);
  NV_CHECK(dil_x.r > 220 && dil_x.g < 40);
  NV_CHECK(dil_y.r > 235 && dil_y.g > 235 && dil_y.b > 235);

  // Directional blur 0 deg spills green horizontally at x=96, y=50; stays white vertically at x=120, y=26.
  const Px db_x = sample(surf.get(), 96, 50);
  const Px db_y = sample(surf.get(), 120, 26);
  NV_CHECK(db_x.g > db_x.r + 15);
  NV_CHECK(db_y.r > 235 && db_y.g > 235 && db_y.b > 235);

  // Drop-shadow spread +6 draws blue halo at x=176, y=50 while keeping center red.
  const Px sh_halo = sample(surf.get(), 176, 50);
  const Px sh_fg = sample(surf.get(), 200, 50);
  NV_CHECK(sh_halo.b > 200 && sh_halo.r < 40);
  NV_CHECK(sh_fg.r > 220 && sh_fg.b < 40);
}

}  // namespace

int main() {
  gtk_init();
  test_gtk_backdrop_filter_inverts_and_blurs();
  test_gtk_morphology_directional_blur_and_spread_shadow();
  std::printf("nv_gtk_filters_test: all checks passed\n");
  return 0;
}
