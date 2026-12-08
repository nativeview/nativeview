// Standalone GTK4 showcase for `nativeview-svg` (`nv::svg_gtk`).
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

#include <nv/svg/gtk/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::svg::showcase;

using CairoSurfacePtr = std::unique_ptr<cairo_surface_t, decltype(&cairo_surface_destroy)>;
using CairoContextPtr = std::unique_ptr<cairo_t, decltype(&cairo_destroy)>;

std::vector<uint8_t> extract_surface_rgba(cairo_surface_t* surface, int width, int height) {
  std::vector<uint8_t> out(static_cast<size_t>(width) * static_cast<size_t>(height) * 4u);
  const unsigned char* data = cairo_image_surface_get_data(surface);
  const int stride = cairo_image_surface_get_stride(surface);
  for (int y = 0; y < height; ++y) {
    const auto* row = reinterpret_cast<const uint32_t*>(data + y * stride);
    for (int x = 0; x < width; ++x) {
      const uint32_t argb = row[x];
      const size_t dst = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
      out[dst + 0u] = static_cast<uint8_t>((argb >> 16u) & 0xFFu);
      out[dst + 1u] = static_cast<uint8_t>((argb >> 8u) & 0xFFu);
      out[dst + 2u] = static_cast<uint8_t>(argb & 0xFFu);
      out[dst + 3u] = static_cast<uint8_t>((argb >> 24u) & 0xFFu);
    }
  }
  return out;
}

std::vector<uint8_t> rasterize_cairo_svg(const sc::SceneParams& params, int width, int height) {
  if (width <= 0 || height <= 0) return {};
  const sc::EncodedPicture pic = sc::build_showcase_picture(params);
  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_CLEAR);
  cairo_paint(cr.get());
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_OVER);

  const sc::RectF fit = sc::compute_fit_rect(static_cast<float>(width), static_cast<float>(height), params.fit);
  cairo_translate(cr.get(), static_cast<double>(fit.x), static_cast<double>(fit.y));
  const bool drawn = nv::svg_gtk::render_svg_to_cairo(
      cr.get(), static_cast<double>(fit.w), static_cast<double>(fit.h), pic.bytes, sc::effective_tint(params.tint),
      params.rtl_mirror);
  cr.reset();
  cairo_surface_flush(surface.get());

  if (!drawn) return {};
  return extract_surface_rgba(surface.get(), width, height);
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
  sc::EncodedPicture picture{};
  GtkWidget* drawing_area = nullptr;
  GtkWidget* status_label = nullptr;
  GtkWidget* zoom_button = nullptr;
  GtkWidget* fit_button = nullptr;
  bool active = false;

  void rebuild() {
    picture = sc::build_showcase_picture(params);
    if (active && status_label != nullptr) {
      const std::string status = sc::format_status(params, picture);
      gtk_label_set_text(GTK_LABEL(status_label), status.c_str());
    }
  }

  void queue_redraw() {
    rebuild();
    if (active && drawing_area != nullptr) {
      gtk_widget_queue_draw(drawing_area);
    }
  }

  void teardown() noexcept {
    active = false;
    drawing_area = nullptr;
    status_label = nullptr;
    zoom_button = nullptr;
    fit_button = nullptr;
  }
};

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || width <= 0 || height <= 0) return;

  cairo_set_source_rgb(cr, 15.0 / 255.0, 23.0 / 255.0, 42.0 / 255.0);
  cairo_paint(cr);

  const sc::RectF fit =
      sc::compute_fit_rect(static_cast<float>(width), static_cast<float>(height), st->params.fit);
  cairo_set_source_rgb(cr, 22.0 / 255.0, 34.0 / 255.0, 56.0 / 255.0);
  cairo_rectangle(cr, fit.x, fit.y, fit.w, fit.h);
  cairo_fill(cr);

  cairo_set_source_rgba(cr, 148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0, 90.0 / 255.0);
  cairo_set_line_width(cr, 1.0);
  cairo_rectangle(cr, fit.x, fit.y, fit.w, fit.h);
  cairo_stroke(cr);

  cairo_save(cr);
  cairo_translate(cr, fit.x, fit.y);
  (void)nv::svg_gtk::render_svg_to_cairo(
      cr, static_cast<double>(fit.w), static_cast<double>(fit.h), st->picture.bytes,
      sc::effective_tint(st->params.tint), st->params.rtl_mirror);
  cairo_restore(cr);
}

int run_self_test_impl() {
  constexpr int kW = 320;
  constexpr int kH = 140;

  // 1. Validate all 4 scenes and verify distinct non-empty Cairo pixel buffers.
  std::array<std::vector<uint8_t>, 4> scene_buffers{};
  for (size_t i = 0u; i < sc::kAllScenes.size(); ++i) {
    sc::SceneParams p{};
    p.scene = sc::kAllScenes[i];
    const sc::EncodedPicture pic = sc::build_showcase_picture(p);
    const nv::svg::picture::DecodeResult validated = nv::svg::picture::validate(pic.bytes);
    if (!validated.ok() || validated.ops_decoded != pic.op_count || !nv::svg::validated_header(pic.bytes).has_value()) {
      std::cerr << "FAIL: invalid nv.res.svg_picture payload for scene " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
    scene_buffers[i] = rasterize_cairo_svg(p, kW, kH);
    if (sc::count_non_zero_bytes(scene_buffers[i]) == 0u) {
      std::cerr << "FAIL: blank Cairo buffer for scene " << sc::scene_label(p.scene) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < scene_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < scene_buffers.size(); ++j) {
      if (!verify_distinct("scene pair", scene_buffers[i], scene_buffers[j])) return 1;
    }
  }

  // 2. Verify all 4 tints produce distinct non-empty pixel buffers.
  std::array<std::vector<uint8_t>, 4> tint_buffers{};
  for (size_t i = 0u; i < sc::kAllTints.size(); ++i) {
    sc::SceneParams p{};
    p.scene = sc::SvgScene::IconsTint;
    p.tint = sc::kAllTints[i];
    tint_buffers[i] = rasterize_cairo_svg(p, kW, kH);
    if (sc::count_non_zero_bytes(tint_buffers[i]) == 0u) {
      std::cerr << "FAIL: blank Cairo buffer for tint " << sc::tint_label(p.tint) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < tint_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < tint_buffers.size(); ++j) {
      if (!verify_distinct("tint pair", tint_buffers[i], tint_buffers[j])) return 1;
    }
  }

  // 3. Verify zoom (75%, 100%, 125%) and fit (Wide, Square, Letterbox) visibly change output.
  sc::SceneParams z75{};
  z75.zoom_percent = 75u;
  sc::SceneParams z100{};
  sc::SceneParams z125{};
  z125.zoom_percent = 125u;
  const auto px_z75 = rasterize_cairo_svg(z75, kW, kH);
  const auto px_z100 = rasterize_cairo_svg(z100, kW, kH);
  const auto px_z125 = rasterize_cairo_svg(z125, kW, kH);
  if (!verify_distinct("Zoom 75% vs 100%", px_z75, px_z100) ||
      !verify_distinct("Zoom 100% vs 125%", px_z100, px_z125)) {
    return 1;
  }

  sc::SceneParams fit_sq{};
  fit_sq.fit = sc::FitMode::Square;
  sc::SceneParams fit_lb{};
  fit_lb.fit = sc::FitMode::Letterbox;
  if (!verify_distinct("Fit Wide vs Square", px_z100, rasterize_cairo_svg(fit_sq, kW, kH)) ||
      !verify_distinct("Fit Wide vs Letterbox", px_z100, rasterize_cairo_svg(fit_lb, kW, kH))) {
    return 1;
  }

  // 4. Verify horizontal pixel symmetry flip for RTL mirroring.
  sc::SceneParams rtl_ltr{};
  rtl_ltr.scene = sc::SvgScene::RtlMirroring;
  rtl_ltr.rtl_mirror = false;
  sc::SceneParams rtl_mirrored = rtl_ltr;
  rtl_mirrored.rtl_mirror = true;
  const auto px_ltr = rasterize_cairo_svg(rtl_ltr, kW, kH);
  const auto px_rtl = rasterize_cairo_svg(rtl_mirrored, kW, kH);
  if (!verify_distinct("RTL LTR vs Mirrored", px_ltr, px_rtl)) return 1;
  std::string failure;
  if (!sc::verify_horizontal_mirror_flip(px_ltr, px_rtl, kW, kH, &failure)) {
    std::cerr << "FAIL: RTL horizontal mirror symmetry failed: " << failure << "\n";
    return 1;
  }

  // 5. Verify live on_draw callback directly onto an offscreen Cairo surface across two distinct scenes,
  // plus construct GtkDrawingArea when display is present.
  {
    constexpr int kStageW = static_cast<int>(sc::kStageWidth);
    constexpr int kStageH = static_cast<int>(sc::kStageHeight);
    GuiState probe_state{};
    auto render_on_draw = [&](sc::SvgScene scene) -> std::vector<uint8_t> {
      probe_state.params.scene = scene;
      probe_state.rebuild();
      CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kStageW, kStageH),
                              &cairo_surface_destroy);
      if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
      CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
      on_draw(nullptr, cr.get(), kStageW, kStageH, &probe_state);
      cr.reset();
      cairo_surface_flush(surface.get());
      return extract_surface_rgba(surface.get(), kStageW, kStageH);
    };
    const std::vector<uint8_t> draw_a = render_on_draw(sc::kAllScenes[0]);
    const std::vector<uint8_t> draw_b = render_on_draw(sc::kAllScenes[1]);
    if (sc::count_non_zero_bytes(draw_a) == 0u || sc::count_non_zero_bytes(draw_b) == 0u) {
      std::cerr << "FAIL: on_draw produced blank output\n";
      return 1;
    }
    if (!verify_distinct("on_draw scene A vs B", draw_a, draw_b)) return 1;
  }

  bool widget_checked = false;
  if (gtk_init_check()) {
    GuiState probe_state{};
    probe_state.rebuild();
    GtkWidget* area = gtk_drawing_area_new();
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageWidth));
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageHeight));
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, &probe_state, nullptr);
    g_object_ref_sink(area);
    g_object_unref(area);
    widget_checked = true;
  }

  std::cout << "PASS: svg_gtk_self_test (4 scenes, 4 tints, zoom/fit, RTL horizontal symmetry, widget="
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
  st->params.scene = static_cast<sc::SvgScene>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-scene")));
  st->queue_redraw();
}

void on_tint_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.tint = static_cast<sc::ShowcaseTint>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-tint")));
  st->queue_redraw();
}

void on_rtl_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.rtl_mirror = gtk_toggle_button_get_active(btn) != FALSE;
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

void on_fit_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.fit = sc::next_fit(st->params.fit);
  if (st->fit_button != nullptr) {
    const std::string label = std::string("Fit: ") + sc::fit_label(st->params.fit);
    gtk_button_set_label(GTK_BUTTON(st->fit_button), label.c_str());
  }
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
  gtk_window_set_title(GTK_WINDOW(window), "NV SVG GTK4 Showcase");
  gtk_window_set_default_size(GTK_WINDOW(window), 780, 480);

  GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
  gtk_widget_set_margin_top(root, 8);
  gtk_widget_set_margin_bottom(root, 8);
  gtk_widget_set_margin_start(root, 8);
  gtk_widget_set_margin_end(root, 8);

  // Scene selector row.
  GtkWidget* scene_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(scene_row), gtk_label_new("Scene:"));
  GtkToggleButton* scene_group = nullptr;
  for (sc::SvgScene scene : sc::kAllScenes) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::scene_label(scene));
    if (scene_group == nullptr) {
      scene_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), scene_group);
    }
    if (scene == st->params.scene) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-scene", GUINT_TO_POINTER(static_cast<unsigned int>(scene)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_scene_toggled), st);
    gtk_box_append(GTK_BOX(scene_row), btn);
  }
  gtk_box_append(GTK_BOX(root), scene_row);

  // Tint + RTL/Zoom/Fit controls row.
  GtkWidget* ctrl_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(ctrl_row), gtk_label_new("Tint:"));
  GtkToggleButton* tint_group = nullptr;
  for (sc::ShowcaseTint tint : sc::kAllTints) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::tint_label(tint));
    if (tint_group == nullptr) {
      tint_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), tint_group);
    }
    if (tint == st->params.tint) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-tint", GUINT_TO_POINTER(static_cast<unsigned int>(tint)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_tint_toggled), st);
    gtk_box_append(GTK_BOX(ctrl_row), btn);
  }

  GtkWidget* rtl_btn = gtk_toggle_button_new_with_label("RTL Mirror");
  g_signal_connect(rtl_btn, "toggled", G_CALLBACK(on_rtl_toggled), st);
  gtk_box_append(GTK_BOX(ctrl_row), rtl_btn);

  GtkWidget* zoom_btn = gtk_button_new_with_label("Zoom: 100%");
  st->zoom_button = zoom_btn;
  g_signal_connect(zoom_btn, "clicked", G_CALLBACK(on_zoom_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), zoom_btn);

  GtkWidget* fit_btn = gtk_button_new_with_label("Fit: Wide");
  st->fit_button = fit_btn;
  g_signal_connect(fit_btn, "clicked", G_CALLBACK(on_fit_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), fit_btn);
  gtk_box_append(GTK_BOX(root), ctrl_row);

  GtkWidget* area = gtk_drawing_area_new();
  gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageWidth));
  gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageHeight));
  gtk_widget_set_hexpand(area, TRUE);
  gtk_widget_set_vexpand(area, TRUE);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, st, nullptr);
  st->drawing_area = area;
  gtk_box_append(GTK_BOX(root), area);

  GtkWidget* status = gtk_label_new("");
  gtk_label_set_xalign(GTK_LABEL(status), 0.0f);
  st->status_label = status;
  gtk_box_append(GTK_BOX(root), status);

  st->active = true;
  st->rebuild();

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
  GtkApplication* app = gtk_application_new("io.github.nativeview.svg.gtk", G_APPLICATION_NON_UNIQUE);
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
