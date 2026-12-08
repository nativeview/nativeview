// Standalone GTK4 showcase for `nativeview-charts` (`nv::charts_gtk`).
#include <array>
#include <cmath>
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
  std::vector<uint8_t> out(static_cast<size_t>(width) * static_cast<size_t>(height) * 4u);
  const unsigned char* data = cairo_image_surface_get_data(surface);
  const int stride = cairo_image_surface_get_stride(surface);
  for (int y = 0; y < height; ++y) {
    const auto* row = reinterpret_cast<const uint32_t*>(data + y * stride);
    for (int x = 0; x < width; ++x) {
      const uint32_t argb = row[x];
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

bool verify_distinct(const char* label, const std::vector<uint8_t>& a, const std::vector<uint8_t>& b,
                     size_t min_diff_pixels = 200u) {
  if (a.empty() || b.empty()) {
    std::cerr << "FAIL: empty buffer for " << label << "\n";
    return false;
  }
  const size_t diff = sc::count_differing_pixels(a, b);
  if (diff < min_diff_pixels) {
    std::cerr << "FAIL: insufficient pixel diff for " << label << " (diff=" << diff
              << ", required>=" << min_diff_pixels << ")\n";
    return false;
  }
  return true;
}

struct GuiState {
  sc::ChartParams params{};
  sc::EncodedChartSpec encoded{};
  std::optional<nv::charts::ChartSpecModelView> decoded_spec;
  nv::charts::ChartLayoutCache layout_cache{};
  uint64_t spec_generation = 0u;
  GtkWidget* drawing_area = nullptr;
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
    drawing_area = nullptr;
    status_label = nullptr;
    scale_button = nullptr;
    update_button = nullptr;
  }
};

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || cr == nullptr || width <= 0 || height <= 0 || !st->decoded_spec) return;
  const nv::charts::ChartPalette palette = sc::resolve_palette(st->params.palette);
  (void)nv::charts_gtk::render_chart_to_cairo(cr, static_cast<double>(width), static_cast<double>(height),
                                              *st->decoded_spec, palette, &st->layout_cache, st->spec_generation);
}

int run_self_test_impl() {
  constexpr int kW = static_cast<int>(sc::kChartWidth);
  constexpr int kH = static_cast<int>(sc::kChartHeight);

  // 1. Validate and rasterize all 7 ChartKinds and assert pairwise distinct non-blank pixels.
  std::array<std::vector<uint8_t>, 7u> kind_buffers{};
  for (size_t i = 0u; i < sc::kAllChartKinds.size(); ++i) {
    sc::ChartParams p{};
    p.kind = sc::kAllChartKinds[i];
    const sc::EncodedChartSpec spec = sc::build_showcase_spec(p);
    if (!nv::charts::validate_spec(spec.bytes).has_value() || !nv::charts::decode_spec_view(spec.bytes).has_value()) {
      std::cerr << "FAIL: invalid ChartSpec for kind " << sc::kind_label(p.kind) << "\n";
      return 1;
    }
    kind_buffers[i] = rasterize_cairo_chart(p, kW, kH);
    if (!sc::has_non_uniform_pixels(kind_buffers[i])) {
      std::cerr << "FAIL: uniform/blank Cairo output for kind " << sc::kind_label(p.kind) << "\n";
      return 1;
    }
  }
  for (size_t i = 0u; i < kind_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < kind_buffers.size(); ++j) {
      const std::string label =
          std::string(sc::kind_label(sc::kAllChartKinds[i])) + " vs " + sc::kind_label(sc::kAllChartKinds[j]);
      if (!verify_distinct(label.c_str(), kind_buffers[i], kind_buffers[j])) return 1;
    }
  }

  // 2. Verify Linear vs Log10 visibly transforms all 4 Cartesian kinds and round-trips cleanly.
  constexpr std::array<nv::charts::ChartKind, 4u> kCartesianKinds = {
      nv::charts::ChartKind::Line,
      nv::charts::ChartKind::Area,
      nv::charts::ChartKind::Bar,
      nv::charts::ChartKind::StackedBar,
  };
  for (const nv::charts::ChartKind kind : kCartesianKinds) {
    sc::ChartParams lin{};
    lin.kind = kind;
    lin.y_scale = nv::charts::AxisScale::Linear;
    sc::ChartParams log = lin;
    log.y_scale = nv::charts::AxisScale::Log10;
    const auto px_lin = rasterize_cairo_chart(lin, kW, kH);
    const auto px_log = rasterize_cairo_chart(log, kW, kH);
    const std::string label = std::string(sc::kind_label(kind)) + " Linear vs Log10";
    if (!verify_distinct(label.c_str(), px_lin, px_log)) return 1;
    const auto px_restored = rasterize_cairo_chart(lin, kW, kH);
    if (px_restored != px_lin) {
      std::cerr << "FAIL: Linear round-trip mismatch for " << sc::kind_label(kind) << "\n";
      return 1;
    }
  }

  // 3. Verify Dark, Light, and Ocean palettes produce distinct outputs and expected background RGB channels.
  sc::ChartParams p_dark{};
  sc::ChartParams p_light{};
  p_light.palette = sc::PalettePreset::Light;
  sc::ChartParams p_ocean{};
  p_ocean.palette = sc::PalettePreset::Ocean;
  const auto px_dark = rasterize_cairo_chart(p_dark, kW, kH);
  const auto px_light = rasterize_cairo_chart(p_light, kW, kH);
  const auto px_ocean = rasterize_cairo_chart(p_ocean, kW, kH);
  if (!verify_distinct("Dark vs Light", px_dark, px_light) ||
      !verify_distinct("Dark vs Ocean", px_dark, px_ocean) ||
      !verify_distinct("Light vs Ocean", px_light, px_ocean)) {
    return 1;
  }
  const auto dark_bg = sc::sample_rgb(px_dark, kW, kH, kW - 8, 8);
  const auto light_bg = sc::sample_rgb(px_light, kW, kH, kW - 8, 8);
  const auto ocean_bg = sc::sample_rgb(px_ocean, kW, kH, kW - 8, 8);
  if (!(dark_bg[0] < 30u && dark_bg[1] < 30u && dark_bg[2] < 35u)) {
    std::cerr << "FAIL: Dark palette background out of range\n";
    return 1;
  }
  if (!(light_bg[0] > 235u && light_bg[1] > 235u && light_bg[2] > 235u)) {
    std::cerr << "FAIL: Light palette background out of range\n";
    return 1;
  }
  if (!(ocean_bg[2] > ocean_bg[0] + 15u)) {
    std::cerr << "FAIL: Ocean palette background not blue-tinted\n";
    return 1;
  }

  // 4. Verify deterministic live data update (rev 0 -> 1) visibly changes Line, Treemap, and Heatmap.
  constexpr std::array<nv::charts::ChartKind, 3u> kUpdateKinds = {
      nv::charts::ChartKind::Line,
      nv::charts::ChartKind::Treemap,
      nv::charts::ChartKind::Heatmap,
  };
  for (const nv::charts::ChartKind kind : kUpdateKinds) {
    sc::ChartParams rev0{};
    rev0.kind = kind;
    sc::ChartParams rev1 = rev0;
    rev1.revision = 1u;
    const std::string label = std::string(sc::kind_label(kind)) + " rev0 vs rev1";
    if (!verify_distinct(label.c_str(), rasterize_cairo_chart(rev0, kW, kH), rasterize_cairo_chart(rev1, kW, kH))) {
      return 1;
    }
  }

  // 5. Finite coordinate and degenerate dimension guards.
  {
    const sc::EncodedChartSpec spec = sc::build_showcase_spec(sc::ChartParams{});
    CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32), &cairo_surface_destroy);
    CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
    const double nan = std::numeric_limits<double>::quiet_NaN();
    const double inf = std::numeric_limits<double>::infinity();
    if (nv::charts_gtk::render_chart_to_cairo(nullptr, 32.0, 32.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), nan, 32.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), 32.0, inf, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), 0.0, 32.0, spec.bytes, nv::charts::kDefaultDarkPalette) ||
        nv::charts_gtk::render_chart_to_cairo(cr.get(), 32.0, -4.0, spec.bytes, nv::charts::kDefaultDarkPalette)) {
      std::cerr << "FAIL: finite/degenerate coordinate guard accepted invalid input\n";
      return 1;
    }
  }

  // 6. Live on_draw callback offscreen + palette switch without spec rebuild + safe GtkDrawingArea teardown.
  {
    GuiState probe{};
    probe.rebuild_spec();
    const uint64_t gen_before = probe.spec_generation;
    auto render_on_draw = [&]() -> std::vector<uint8_t> {
      CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kW, kH), &cairo_surface_destroy);
      if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
      CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
      on_draw(nullptr, cr.get(), kW, kH, &probe);
      cr.reset();
      cairo_surface_flush(surface.get());
      return extract_surface_rgba(surface.get(), kW, kH);
    };
    const auto draw_dark = render_on_draw();
    probe.params.palette = sc::PalettePreset::Light;
    probe.apply_palette_change();
    if (probe.spec_generation != gen_before) {
      std::cerr << "FAIL: palette switch unexpectedly rebuilt ChartSpec\n";
      return 1;
    }
    const auto draw_light = render_on_draw();
    if (!verify_distinct("on_draw Dark vs Light", draw_dark, draw_light)) return 1;

    probe.params.kind = nv::charts::ChartKind::Treemap;
    probe.apply_spec_change();
    const auto draw_tree = render_on_draw();
    if (!verify_distinct("on_draw Line vs Treemap", draw_light, draw_tree)) return 1;
    probe.teardown();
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
    probe.teardown();
    g_object_unref(area);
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

  GtkWidget* area = gtk_drawing_area_new();
  gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kChartWidth));
  gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kChartHeight));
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
  st->rebuild_spec();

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
