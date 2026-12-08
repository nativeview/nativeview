// Standalone GTK4 showcase for `nativeview-canvas` (`nv::canvas_gtk`).
#include <array>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#include <cairo.h>
#include <gtk/gtk.h>

#include <nv/canvas/gtk/paint_component.hpp>
#include <nv/canvas/testing/parity_96x96.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::canvas::showcase;

using CairoSurfacePtr = std::unique_ptr<cairo_surface_t, decltype(&cairo_surface_destroy)>;
using CairoContextPtr = std::unique_ptr<cairo_t, decltype(&cairo_destroy)>;

struct CairoRaster {
  int width = 0;
  int height = 0;
  std::vector<uint8_t> rgba;  // unpremultiplied RGBA8888, tightly packed

  std::array<uint8_t, 4> pixel(int x, int y) const noexcept {
    if (rgba.empty() || x < 0 || y < 0 || x >= width || y >= height) return {0u, 0u, 0u, 0u};
    const size_t idx = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
    if (idx + 3u >= rgba.size()) return {0u, 0u, 0u, 0u};
    return {rgba[idx], rgba[idx + 1u], rgba[idx + 2u], rgba[idx + 3u]};
  }
};

std::vector<uint8_t> extract_unpremul_rgba(cairo_surface_t* surface, int width, int height) {
  std::vector<uint8_t> rgba(static_cast<size_t>(width) * static_cast<size_t>(height) * 4u);
  const unsigned char* data = cairo_image_surface_get_data(surface);
  const int stride = cairo_image_surface_get_stride(surface);
  for (int y = 0; y < height; ++y) {
    const auto* row = reinterpret_cast<const uint32_t*>(data + y * stride);
    for (int x = 0; x < width; ++x) {
      const uint32_t argb = row[x];
      const uint8_t a = static_cast<uint8_t>((argb >> 24u) & 0xFFu);
      const uint8_t r = static_cast<uint8_t>((argb >> 16u) & 0xFFu);
      const uint8_t g = static_cast<uint8_t>((argb >> 8u) & 0xFFu);
      const uint8_t b = static_cast<uint8_t>(argb & 0xFFu);
      const auto px = nv::canvas::testing::unpremul_rgba(r, g, b, a);
      const size_t dst = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
      rgba[dst] = px[0];
      rgba[dst + 1u] = px[1];
      rgba[dst + 2u] = px[2];
      rgba[dst + 3u] = px[3];
    }
  }
  return rgba;
}

CairoRaster rasterize_cairo(std::span<const uint8_t> bytes, int width, int height) {
  CairoRaster out{};
  if (width <= 0 || height <= 0) return out;
  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return out;
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  const nv::canvas::DrawListDecodeResult res =
      nv::canvas_gtk::render_draw_list_to_cairo(cr.get(), static_cast<double>(width), static_cast<double>(height), bytes);
  cr.reset();
  cairo_surface_flush(surface.get());

  if (res.ok()) {
    out.width = width;
    out.height = height;
    out.rgba = extract_unpremul_rgba(surface.get(), width, height);
  }
  return out;
}

bool verify_distinct(const char* label, const std::vector<uint8_t>& a, const std::vector<uint8_t>& b) {
  if (a.empty() || b.empty()) {
    std::cerr << "FAIL: empty buffer for " << label << "\n";
    return false;
  }
  if (sc::count_differing_pixels(a, b) == 0u) {
    std::cerr << "FAIL: buffers identical for " << label << "\n";
    return false;
  }
  return true;
}

struct GuiState {
  sc::SceneParams params{};
  sc::EncodedScene encoded{};
  GtkWidget* drawing_area = nullptr;
  GtkWidget* status_label = nullptr;
  GtkWidget* zoom_button = nullptr;
  guint status_idle_id = 0u;
  std::string last_status_text;
  bool active = false;

  static gboolean on_status_idle(gpointer user_data) {
    auto* st = static_cast<GuiState*>(user_data);
    if (st == nullptr) return G_SOURCE_REMOVE;
    st->status_idle_id = 0u;
    st->update_status_now();
    return G_SOURCE_REMOVE;
  }

  void rebuild_encoded(float width, float height) {
    encoded = sc::build_showcase_draw_list(width, height, params);
  }

  void update_status_now() {
    if (!active || status_label == nullptr) return;
    const std::string status = sc::format_status(params, encoded);
    if (status == last_status_text) return;
    last_status_text = status;
    gtk_label_set_text(GTK_LABEL(status_label), last_status_text.c_str());
  }

  void schedule_status_update() {
    if (!active || status_label == nullptr) return;
    const std::string status = sc::format_status(params, encoded);
    if (status == last_status_text) return;
    if (status_idle_id == 0u) {
      status_idle_id = g_idle_add(on_status_idle, this);
    }
  }

  void refresh(float width, float height) {
    rebuild_encoded(width, height);
    update_status_now();
  }

  void queue_redraw() {
    if (!active || drawing_area == nullptr) return;
    const int w = gtk_widget_get_width(drawing_area);
    const int h = gtk_widget_get_height(drawing_area);
    refresh(w > 1 ? static_cast<float>(w) : sc::kCanvasWidth, h > 1 ? static_cast<float>(h) : sc::kCanvasHeight);
    gtk_widget_queue_draw(drawing_area);
  }

  void teardown() noexcept {
    active = false;
    if (status_idle_id != 0u) {
      g_source_remove(status_idle_id);
      status_idle_id = 0u;
    }
    last_status_text.clear();
    drawing_area = nullptr;
    status_label = nullptr;
    zoom_button = nullptr;
  }
};

void on_resize(GtkDrawingArea*, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || width <= 0 || height <= 0) return;
  st->rebuild_encoded(static_cast<float>(width), static_cast<float>(height));
  st->schedule_status_update();
}

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || width <= 0 || height <= 0) return;
  if (st->encoded.bytes.empty()) {
    st->rebuild_encoded(static_cast<float>(width), static_cast<float>(height));
    st->schedule_status_update();
  }
  (void)nv::canvas_gtk::render_draw_list_to_cairo(
      cr, static_cast<double>(width), static_cast<double>(height), st->encoded.bytes);
}

int run_self_test_impl() {
  constexpr int kW = static_cast<int>(sc::kCanvasWidth);
  constexpr int kH = static_cast<int>(sc::kCanvasHeight);

  // 1. Validate all 4 showcase scenes and rasterize distinct non-empty Cairo image buffers.
  std::array<CairoRaster, 4> scene_rasters{};
  for (size_t i = 0u; i < sc::kAllScenes.size(); ++i) {
    sc::SceneParams p{};
    p.scene = sc::kAllScenes[i];
    const sc::EncodedScene encoded = sc::build_showcase_draw_list(sc::kCanvasWidth, sc::kCanvasHeight, p);
    const nv::canvas::DrawListDecodeResult validated = nv::canvas::validate_draw_list(encoded.bytes);
    if (!validated.ok() || validated.ops_decoded != encoded.op_count) {
      std::cerr << "FAIL: validate_draw_list failed for scene " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
    scene_rasters[i] = rasterize_cairo(encoded.bytes, kW, kH);
    if (sc::count_non_zero_bytes(scene_rasters[i].rgba) == 0u) {
      std::cerr << "FAIL: blank Cairo buffer for " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < scene_rasters.size(); ++i) {
    for (size_t j = i + 1u; j < scene_rasters.size(); ++j) {
      if (!verify_distinct("scene pair", scene_rasters[i].rgba, scene_rasters[j].rgba)) return 1;
    }
  }

  // 2. Verify palette, clip mask, zoom, and phase step visibly change rendered Cairo pixels.
  auto raster_params = [](const sc::SceneParams& p) -> std::vector<uint8_t> {
    const sc::EncodedScene enc = sc::build_showcase_draw_list(sc::kCanvasWidth, sc::kCanvasHeight, p);
    return rasterize_cairo(enc.bytes, kW, kH).rgba;
  };

  sc::SceneParams base{};
  const std::vector<uint8_t> ocean = raster_params(base);

  sc::SceneParams sunset = base;
  sunset.palette = sc::ShowcasePalette::Sunset;
  const std::vector<uint8_t> sunset_px = raster_params(sunset);

  sc::SceneParams forest = base;
  forest.palette = sc::ShowcasePalette::Forest;
  const std::vector<uint8_t> forest_px = raster_params(forest);

  if (!verify_distinct("Ocean vs Sunset", ocean, sunset_px) ||
      !verify_distinct("Ocean vs Forest", ocean, forest_px) ||
      !verify_distinct("Sunset vs Forest", sunset_px, forest_px)) {
    return 1;
  }

  sc::SceneParams clipped = base;
  clipped.clip_enabled = true;
  if (!verify_distinct("Clip Mask off vs on", ocean, raster_params(clipped))) return 1;

  sc::SceneParams zoom75 = base;
  zoom75.zoom_percent = 75u;
  sc::SceneParams zoom125 = base;
  zoom125.zoom_percent = 125u;
  const std::vector<uint8_t> z75_px = raster_params(zoom75);
  const std::vector<uint8_t> z125_px = raster_params(zoom125);
  if (!verify_distinct("Zoom 75% vs 100%", z75_px, ocean) ||
      !verify_distinct("Zoom 100% vs 125%", ocean, z125_px) ||
      !verify_distinct("Zoom 75% vs 125%", z75_px, z125_px)) {
    return 1;
  }

  sc::SceneParams stepped = base;
  stepped.phase_step = 1u;
  if (!verify_distinct("Step Frame 0 vs 1", ocean, raster_params(stepped))) return 1;

  // 3. Verify all 12 canonical 96x96 parity probes via single-source fixture.
  const std::vector<uint8_t> parity_bytes = nv::canvas::testing::build_canonical_parity_96x96();
  if (parity_bytes.size() != nv::canvas::testing::kParityByteLen) {
    std::cerr << "FAIL: canonical parity byte length mismatch\n";
    return 1;
  }
  const CairoRaster parity_raster =
      rasterize_cairo(parity_bytes, nv::canvas::testing::kParityWidth, nv::canvas::testing::kParityHeight);
  if (parity_raster.rgba.empty() || parity_raster.width < nv::canvas::testing::kParityWidth ||
      parity_raster.height < nv::canvas::testing::kParityHeight) {
    std::cerr << "FAIL: rasterize_cairo returned empty canonical parity raster\n";
    return 1;
  }
  std::string failure;
  if (!nv::canvas::testing::verify_canonical_parity_96x96(
          [&](int x, int y) { return parity_raster.pixel(x, y); }, &failure)) {
    std::cerr << "FAIL: canonical parity_96x96 probe failed: " << failure << "\n";
    return 1;
  }

  // Also verify the top-left 96x96 of the showcase Parity 96x96 scene satisfies all 12 probes.
  sc::SceneParams parity_scene_params{};
  parity_scene_params.scene = sc::CanvasScene::Parity96;
  const sc::EncodedScene parity_scene =
      sc::build_showcase_draw_list(sc::kCanvasWidth, sc::kCanvasHeight, parity_scene_params);
  const CairoRaster parity_stage = rasterize_cairo(parity_scene.bytes, kW, kH);
  if (parity_stage.rgba.empty() || parity_stage.width < nv::canvas::testing::kParityWidth ||
      parity_stage.height < nv::canvas::testing::kParityHeight) {
    std::cerr << "FAIL: rasterize_cairo returned empty showcase parity raster\n";
    return 1;
  }
  if (!nv::canvas::testing::verify_canonical_parity_96x96(
          [&](int x, int y) { return parity_stage.pixel(x, y); }, &failure)) {
    std::cerr << "FAIL: showcase Parity 96x96 probe failed: " << failure << "\n";
    return 1;
  }

  // 4. Verify live on_draw callback directly onto an offscreen Cairo surface across two distinct scenes,
  // plus construct GtkDrawingArea when a display is available.
  {
    GuiState probe_state{};
    auto render_on_draw = [&](sc::CanvasScene scene, bool prebuild) -> std::vector<uint8_t> {
      probe_state.params.scene = scene;
      if (prebuild) {
        probe_state.rebuild_encoded(static_cast<float>(kW), static_cast<float>(kH));
      } else {
        probe_state.encoded = {};
      }
      CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kW, kH), &cairo_surface_destroy);
      if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
      CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
      on_draw(nullptr, cr.get(), kW, kH, &probe_state);
      cr.reset();
      cairo_surface_flush(surface.get());
      return extract_unpremul_rgba(surface.get(), kW, kH);
    };
    const std::vector<uint8_t> draw_a = render_on_draw(sc::kAllScenes[0], false);
    const std::vector<uint8_t> draw_b = render_on_draw(sc::kAllScenes[1], true);
    if (sc::count_non_zero_bytes(draw_a) == 0u || sc::count_non_zero_bytes(draw_b) == 0u) {
      std::cerr << "FAIL: on_draw produced blank output\n";
      return 1;
    }
    if (!verify_distinct("on_draw scene A vs B", draw_a, draw_b)) return 1;
  }

  bool widget_checked = false;
  if (gtk_init_check()) {
    GuiState probe_state{};
    GtkWidget* area = gtk_drawing_area_new();
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), kW);
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), kH);
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, &probe_state, nullptr);
    g_signal_connect(area, "resize", G_CALLBACK(on_resize), &probe_state);
    g_object_ref_sink(area);
    g_object_unref(area);
    probe_state.teardown();
    widget_checked = true;
  }

  std::cout << "PASS: canvas_gtk_self_test (4 scenes, 3 palettes, clip/zoom/step, 12 parity probes, widget="
            << (widget_checked ? "checked" : "headless") << ")\n";
  return 0;
}

int run_self_test() noexcept {
  try {
    return run_self_test_impl();
  } catch (const std::exception& err) {
    std::cerr << "FAIL: unexpected exception: " << err.what() << "\n";
    return 1;
  } catch (...) {
    std::cerr << "FAIL: unexpected unknown exception\n";
    return 1;
  }
}

void on_scene_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  const auto scene = static_cast<sc::CanvasScene>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-scene")));
  st->params.scene = scene;
  st->queue_redraw();
}

void on_palette_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  const auto palette =
      static_cast<sc::ShowcasePalette>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-palette")));
  st->params.palette = palette;
  st->queue_redraw();
}

void on_zoom_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.zoom_percent = sc::SceneParams::next_zoom(st->params.zoom_percent);
  if (st->zoom_button != nullptr) {
    const std::string label = "Zoom: " + std::to_string(st->params.zoom_percent) + "%";
    gtk_button_set_label(GTK_BUTTON(st->zoom_button), label.c_str());
  }
  st->queue_redraw();
}

void on_clip_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.clip_enabled = gtk_toggle_button_get_active(btn) != FALSE;
  st->queue_redraw();
}

void on_step_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  ++st->params.phase_step;
  st->queue_redraw();
}

void on_window_destroy(GtkWidget*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st != nullptr) st->teardown();
}

void on_activate(GtkApplication* app, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (app == nullptr || st == nullptr) return;
  if (GtkWindow* existing = gtk_application_get_active_window(app)) {
    gtk_window_present(existing);
    return;
  }

  st->teardown();

  GtkWidget* window = gtk_application_window_new(app);
  gtk_window_set_title(GTK_WINDOW(window), "NV Canvas GTK4 Showcase");
  gtk_window_set_default_size(GTK_WINDOW(window), 760, 460);

  GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
  gtk_widget_set_margin_top(root, 8);
  gtk_widget_set_margin_bottom(root, 8);
  gtk_widget_set_margin_start(root, 8);
  gtk_widget_set_margin_end(root, 8);

  // Scene selector row.
  GtkWidget* scene_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(scene_row), gtk_label_new("Scene:"));
  GtkToggleButton* scene_group = nullptr;
  for (sc::CanvasScene scene : sc::kAllScenes) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::scene_label(scene));
    if (scene_group == nullptr) {
      scene_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), scene_group);
    }
    if (scene == st->params.scene) {
      gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    }
    g_object_set_data(G_OBJECT(btn), "nv-scene", GUINT_TO_POINTER(static_cast<unsigned int>(scene)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_scene_toggled), st);
    gtk_box_append(GTK_BOX(scene_row), btn);
  }
  gtk_box_append(GTK_BOX(root), scene_row);

  // Palette + interactive controls row.
  GtkWidget* ctrl_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(ctrl_row), gtk_label_new("Palette:"));
  GtkToggleButton* palette_group = nullptr;
  for (sc::ShowcasePalette palette : sc::kAllPalettes) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::palette_label(palette));
    if (palette_group == nullptr) {
      palette_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), palette_group);
    }
    if (palette == st->params.palette) {
      gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    }
    g_object_set_data(G_OBJECT(btn), "nv-palette", GUINT_TO_POINTER(static_cast<unsigned int>(palette)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_palette_toggled), st);
    gtk_box_append(GTK_BOX(ctrl_row), btn);
  }

  GtkWidget* zoom_btn = gtk_button_new_with_label("Zoom: 100%");
  st->zoom_button = zoom_btn;
  g_signal_connect(zoom_btn, "clicked", G_CALLBACK(on_zoom_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), zoom_btn);

  GtkWidget* clip_btn = gtk_toggle_button_new_with_label("Clip Mask");
  g_signal_connect(clip_btn, "toggled", G_CALLBACK(on_clip_toggled), st);
  gtk_box_append(GTK_BOX(ctrl_row), clip_btn);

  GtkWidget* step_btn = gtk_button_new_with_label("Step Frame (+1)");
  g_signal_connect(step_btn, "clicked", G_CALLBACK(on_step_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), step_btn);
  gtk_box_append(GTK_BOX(root), ctrl_row);

  GtkWidget* area = gtk_drawing_area_new();
  gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kCanvasWidth));
  gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kCanvasHeight));
  gtk_widget_set_hexpand(area, TRUE);
  gtk_widget_set_vexpand(area, TRUE);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, st, nullptr);
  g_signal_connect(area, "resize", G_CALLBACK(on_resize), st);
  st->drawing_area = area;
  gtk_box_append(GTK_BOX(root), area);

  GtkWidget* status = gtk_label_new("");
  gtk_label_set_xalign(GTK_LABEL(status), 0.0f);
  st->status_label = status;
  gtk_box_append(GTK_BOX(root), status);

  st->active = true;
  st->refresh(sc::kCanvasWidth, sc::kCanvasHeight);

  g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);
  gtk_window_set_child(GTK_WINDOW(window), root);
  gtk_window_present(GTK_WINDOW(window));
}

void on_app_shutdown(GApplication*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st != nullptr) st->teardown();
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app = gtk_application_new("io.github.nativeview.canvas.gtk", G_APPLICATION_NON_UNIQUE);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  g_signal_connect(app, "shutdown", G_CALLBACK(on_app_shutdown), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  state.teardown();
  g_object_unref(app);
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_self_test();
    }
  }
  return run_gui(argc, argv);
}
