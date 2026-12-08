// Standalone GTK4 showcase for `nativeview-charts` (`nv::charts_gtk`).
#include <algorithm>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <limits>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#include <cairo.h>
#include <gtk/gtk.h>

#include <nv/charts/gtk/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::charts::showcase;

using CairoSurfacePtr = std::unique_ptr<cairo_surface_t, decltype(&cairo_surface_destroy)>;
using CairoContextPtr = std::unique_ptr<cairo_t, decltype(&cairo_destroy)>;

std::vector<uint8_t> extract_surface_rgba(cairo_surface_t* surface, int width, int height) {
  if (surface == nullptr || width <= 0 || height <= 0) return {};
  if (cairo_surface_get_type(surface) != CAIRO_SURFACE_TYPE_IMAGE ||
      cairo_image_surface_get_format(surface) != CAIRO_FORMAT_ARGB32) {
    return {};
  }
  const unsigned char* data = cairo_image_surface_get_data(surface);
  const int surf_w = cairo_image_surface_get_width(surface);
  const int surf_h = cairo_image_surface_get_height(surface);
  const int stride = cairo_image_surface_get_stride(surface);
  if (data == nullptr || surf_w < width || surf_h < height || stride < 0 ||
      static_cast<size_t>(stride) < static_cast<size_t>(width) * 4u) {
    return {};
  }
  std::vector<uint8_t> out(static_cast<size_t>(width) * static_cast<size_t>(height) * 4u);
  for (int y = 0; y < height; ++y) {
    const unsigned char* row_bytes = data + static_cast<size_t>(y) * static_cast<size_t>(stride);
    for (int x = 0; x < width; ++x) {
      uint32_t argb = 0u;
      std::memcpy(&argb, row_bytes + static_cast<size_t>(x) * 4u, sizeof(argb));
      const uint8_t a = static_cast<uint8_t>((argb >> 24u) & 0xFFu);
      uint8_t r = static_cast<uint8_t>((argb >> 16u) & 0xFFu);
      uint8_t g = static_cast<uint8_t>((argb >> 8u) & 0xFFu);
      uint8_t b = static_cast<uint8_t>(argb & 0xFFu);
      if (a > 0u && a < 255u) {
        r = static_cast<uint8_t>(std::min<uint32_t>(255u, (static_cast<uint32_t>(r) * 255u + a / 2u) / a));
        g = static_cast<uint8_t>(std::min<uint32_t>(255u, (static_cast<uint32_t>(g) * 255u + a / 2u) / a));
        b = static_cast<uint8_t>(std::min<uint32_t>(255u, (static_cast<uint32_t>(b) * 255u + a / 2u) / a));
      }
      const size_t dst = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
      out[dst + 0u] = r;
      out[dst + 1u] = g;
      out[dst + 2u] = b;
      out[dst + 3u] = a;
    }
  }
  return out;
}

std::vector<uint8_t> rasterize_cairo_chart(const sc::ChartParams& params, int width, int height) {
  if (width <= 0 || height <= 0) return {};
  const sc::EncodedChartSpec spec = sc::build_showcase_spec(params);
  if (!nv::charts::validate_spec(spec.bytes).has_value()) return {};
  const nv::charts::ChartPalette palette = sc::resolve_palette(params.palette);

  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_CLEAR);
  cairo_paint(cr.get());
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_OVER);

  const bool drawn = nv::charts_gtk::render_chart_to_cairo(
      cr.get(), static_cast<double>(width), static_cast<double>(height), spec.bytes, palette);
  cr.reset();
  cairo_surface_flush(surface.get());
  if (!drawn) return {};
  return extract_surface_rgba(surface.get(), width, height);
}

struct GuiState {
  GuiState() = default;
  GuiState(const GuiState&) = delete;
  GuiState& operator=(const GuiState&) = delete;
  GuiState(GuiState&&) = delete;
  GuiState& operator=(GuiState&&) = delete;

  sc::ChartParams params{};
  sc::EncodedChartSpec encoded{};
  std::optional<nv::charts::ChartSpecModelView> decoded_spec;
  nv::charts::ChartLayoutCache layout_cache{};
  uint64_t spec_generation = 0u;
  GtkWidget* drawing_area = nullptr;
  GtkWidget* title_label = nullptr;
  GtkWidget* status_label = nullptr;
  GtkWidget* scale_button = nullptr;
  GtkWidget* update_button = nullptr;
  bool active = false;

  void rebuild_spec() {
    decoded_spec.reset();
    layout_cache.invalidate();
    encoded = sc::build_showcase_spec(params);
    decoded_spec = nv::charts::decode_spec_view(encoded.bytes);
    ++spec_generation;
    sync_labels();
  }

  void sync_labels() {
    if (!active) return;
    if (title_label != nullptr) {
      gtk_label_set_text(GTK_LABEL(title_label), sc::kind_title(params.kind));
    }
    if (status_label != nullptr) {
      const std::string status = sc::format_status(params, encoded);
      gtk_label_set_text(GTK_LABEL(status_label), status.c_str());
    }
    if (scale_button != nullptr) {
      const std::string scale_lbl = sc::format_scale_label(params);
      gtk_button_set_label(GTK_BUTTON(scale_button), scale_lbl.c_str());
      gtk_widget_set_sensitive(scale_button, sc::is_cartesian(params.kind) ? TRUE : FALSE);
    }
    if (update_button != nullptr) {
      const std::string upd_lbl = "Update Data (#" + std::to_string(params.revision) + ")";
      gtk_button_set_label(GTK_BUTTON(update_button), upd_lbl.c_str());
    }
  }

  void apply_spec_change() {
    rebuild_spec();
    if (active && drawing_area != nullptr) {
      gtk_widget_queue_draw(drawing_area);
    }
  }

  void apply_palette_change() {
    sync_labels();
    if (active && drawing_area != nullptr) {
      gtk_widget_queue_draw(drawing_area);
    }
  }

  void teardown() noexcept {
    active = false;
    if (drawing_area != nullptr) {
      gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(drawing_area), nullptr, nullptr, nullptr);
    }
    drawing_area = nullptr;
    title_label = nullptr;
    status_label = nullptr;
    scale_button = nullptr;
    update_button = nullptr;
    decoded_spec.reset();
    layout_cache.invalidate();
  }
};

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || cr == nullptr || width <= 0 || height <= 0 || !st->decoded_spec) return;
  const nv::charts::ChartPalette palette = sc::resolve_palette(st->params.palette);
  (void)nv::charts_gtk::render_chart_to_cairo(cr, static_cast<double>(width), static_cast<double>(height),
                                              *st->decoded_spec, palette, &st->layout_cache, st->spec_generation);
}

std::vector<uint8_t> render_probe_on_draw(GtkDrawingArea* area, GuiState& probe, int width, int height) {
  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_CLEAR);
  cairo_paint(cr.get());
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_OVER);
  on_draw(area, cr.get(), width, height, &probe);
  cr.reset();
  cairo_surface_flush(surface.get());
  return extract_surface_rgba(surface.get(), width, height);
}

int run_self_test_impl() {
  constexpr int kW = static_cast<int>(sc::kChartWidth);
  constexpr int kH = static_cast<int>(sc::kChartHeight);

  // 1-4. Shared pixel assertions across all 7 kinds, Linear/Log10, 3 palettes, and live updates.
  if (!sc::run_shared_pixel_self_test(rasterize_cairo_chart)) return 1;

  // 5. Finite coordinate, degenerate dimension, and float-range guards.
  {
    const sc::EncodedChartSpec spec = sc::build_showcase_spec(sc::ChartParams{});
    CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32), &cairo_surface_destroy);
    CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
    const double nan = std::numeric_limits<double>::quiet_NaN();
    const double inf = std::numeric_limits<double>::infinity();
    const double huge = static_cast<double>(std::numeric_limits<float>::max()) * 2.0;
    if (nv::charts_gtk::render_chart_to_cairo(nullptr, 32.0, 32.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), nan, 32.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), 32.0, inf, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), 0.0, 32.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), 32.0, -4.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), huge, 32.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), 32.0, huge, spec.bytes, nv::charts::kDefaultDarkPalette)) {
      std::cerr << "FAIL: finite/degenerate/float-range guard accepted invalid input\n";
      return 1;
    }
  }

  // 6. Live on_draw callback offscreen + palette switch without spec rebuild + safe teardown.
  {
    GuiState probe{};
    probe.active = true;
    probe.rebuild_spec();
    const uint64_t gen_before = probe.spec_generation;
    const auto draw_dark = render_probe_on_draw(nullptr, probe, kW, kH);
    probe.params.palette = sc::PalettePreset::Light;
    probe.apply_palette_change();
    if (probe.spec_generation != gen_before) {
      std::cerr << "FAIL: palette switch unexpectedly rebuilt ChartSpec\n";
      return 1;
    }
    const auto draw_light = render_probe_on_draw(nullptr, probe, kW, kH);
    if (!sc::verify_distinct("on_draw Dark vs Light", draw_dark, draw_light)) return 1;

    probe.params.kind = nv::charts::ChartKind::Treemap;
    probe.apply_spec_change();
    const auto draw_tree = render_probe_on_draw(nullptr, probe, kW, kH);
    if (!sc::verify_distinct("on_draw Line vs Treemap", draw_light, draw_tree)) return 1;

    probe.teardown();
    const auto after_teardown = render_probe_on_draw(nullptr, probe, kW, kH);
    if (after_teardown.empty() || !std::all_of(after_teardown.begin(), after_teardown.end(), [](uint8_t b) {
          return b == 0u;
        })) {
      std::cerr << "FAIL: on_draw painted after teardown\n";
      return 1;
    }
  }

  bool widget_checked = false;
  if (gtk_init_check()) {
    GuiState probe{};
    probe.rebuild_spec();
    GtkWidget* area = gtk_drawing_area_new();
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), kW);
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), kH);
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, &probe, nullptr);
    g_object_ref_sink(area);
    probe.active = true;
    probe.drawing_area = area;
    const auto active_draw = render_probe_on_draw(GTK_DRAWING_AREA(area), probe, kW, kH);
    if (!sc::has_non_uniform_pixels(active_draw)) {
      std::cerr << "FAIL: gtk_init_check on_draw produced blank output while active\n";
      probe.teardown();
      g_object_unref(area);
      return 1;
    }
    probe.teardown();
    const auto after_teardown = render_probe_on_draw(GTK_DRAWING_AREA(area), probe, kW, kH);
    g_object_unref(area);
    if (after_teardown.empty() || !std::all_of(after_teardown.begin(), after_teardown.end(), [](uint8_t b) {
          return b == 0u;
        })) {
      std::cerr << "FAIL: gtk_init_check on_draw was not a no-op after teardown\n";
      return 1;
    }
    widget_checked = true;
  }

  std::cout << "PASS: charts_gtk_self_test (7 kinds, Linear/Log10, 3 palettes, live updates, guards, widget="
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

void on_kind_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.kind = static_cast<nv::charts::ChartKind>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-kind")));
  st->apply_spec_change();
}

void on_palette_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.palette =
      static_cast<sc::PalettePreset>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-palette")));
  st->apply_palette_change();
}

void on_scale_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !sc::is_cartesian(st->params.kind)) return;
  st->params.y_scale = st->params.y_scale == nv::charts::AxisScale::Linear ? nv::charts::AxisScale::Log10
                                                                           : nv::charts::AxisScale::Linear;
  st->apply_spec_change();
}

void on_update_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  ++st->params.revision;
  st->apply_spec_change();
}

void on_drawing_area_destroy(GtkWidget* area, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st != nullptr && st->drawing_area == area) {
    st->drawing_area = nullptr;
  }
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
  gtk_window_set_title(GTK_WINDOW(window), "NV Charts GTK4 Showcase");
  gtk_window_set_default_size(GTK_WINDOW(window), 820, 480);

  GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
  gtk_widget_set_margin_top(root, 8);
  gtk_widget_set_margin_bottom(root, 8);
  gtk_widget_set_margin_start(root, 8);
  gtk_widget_set_margin_end(root, 8);

  // Row 1: All 7 ChartKind toggle buttons.
  GtkWidget* kind_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(kind_row), gtk_label_new("Kind:"));
  GtkToggleButton* kind_group = nullptr;
  for (const nv::charts::ChartKind kind : sc::kAllChartKinds) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::kind_label(kind));
    if (kind_group == nullptr) {
      kind_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), kind_group);
    }
    if (kind == st->params.kind) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-kind", GUINT_TO_POINTER(static_cast<unsigned int>(kind)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_kind_toggled), st);
    gtk_box_append(GTK_BOX(kind_row), btn);
  }
  gtk_box_append(GTK_BOX(root), kind_row);

  // Row 2: Palette toggle buttons + Y-Axis scale + live data update.
  GtkWidget* ctrl_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(ctrl_row), gtk_label_new("Palette:"));
  GtkToggleButton* palette_group = nullptr;
  for (const sc::PalettePreset preset : sc::kAllPalettes) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::palette_label(preset));
    if (palette_group == nullptr) {
      palette_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), palette_group);
    }
    if (preset == st->params.palette) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-palette", GUINT_TO_POINTER(static_cast<unsigned int>(preset)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_palette_toggled), st);
    gtk_box_append(GTK_BOX(ctrl_row), btn);
  }

  GtkWidget* scale_btn = gtk_button_new_with_label("Y-Axis: Linear");
  st->scale_button = scale_btn;
  g_signal_connect(scale_btn, "clicked", G_CALLBACK(on_scale_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), scale_btn);

  GtkWidget* update_btn = gtk_button_new_with_label("Update Data (#0)");
  st->update_button = update_btn;
  g_signal_connect(update_btn, "clicked", G_CALLBACK(on_update_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), update_btn);
  gtk_box_append(GTK_BOX(root), ctrl_row);

  GtkWidget* title = gtk_label_new(sc::kind_title(st->params.kind));
  gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
  st->title_label = title;
  gtk_box_append(GTK_BOX(root), title);

  GtkWidget* area = gtk_drawing_area_new();
  gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kChartWidth));
  gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kChartHeight));
  gtk_widget_set_hexpand(area, TRUE);
  gtk_widget_set_vexpand(area, TRUE);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, st, nullptr);
  g_signal_connect(area, "destroy", G_CALLBACK(on_drawing_area_destroy), st);
  st->drawing_area = area;
  gtk_box_append(GTK_BOX(root), area);

  GtkWidget* status = gtk_label_new("");
  gtk_label_set_xalign(GTK_LABEL(status), 0.0f);
  st->status_label = status;
  gtk_box_append(GTK_BOX(root), status);

  st->active = true;
  st->rebuild_spec();

  g_signal_connect(root, "destroy", G_CALLBACK(on_window_destroy), st);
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
  GtkApplication* app = gtk_application_new("io.github.nativeview.charts.gtk", G_APPLICATION_NON_UNIQUE);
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
