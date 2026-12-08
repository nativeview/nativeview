// Standalone GTK4 showcase for `nativeview-gauge` (`nv::gauge_gtk`).
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <limits>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include <cairo.h>
#include <gtk/gtk.h>
#include <pango/pangocairo.h>

#include <nv/gauge/gtk/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::gauge::showcase;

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

std::vector<uint8_t> rasterize_cairo_gauge(const nv::gauge::GaugeEntry& entry, int width, int height) {
  if (width <= 0 || height <= 0) return {};
  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  cairo_set_source_rgb(cr.get(), sc::kPanelBgRgb[0] / 255.0, sc::kPanelBgRgb[1] / 255.0, sc::kPanelBgRgb[2] / 255.0);
  cairo_paint(cr.get());

  const bool drawn = nv::gauge_gtk::render_gauge_to_cairo(
      cr.get(), static_cast<double>(width), static_cast<double>(height), entry);
  cr.reset();
  cairo_surface_flush(surface.get());
  if (!drawn) return {};
  return extract_surface_rgba(surface.get(), width, height);
}

void draw_centered_caption(cairo_t* cr, double cx, double y, const std::string& text, double px, PangoWeight weight,
                           double r, double g, double b) noexcept {
  if (cr == nullptr || text.empty()) return;
  PangoLayout* layout = pango_cairo_create_layout(cr);
  PangoFontDescription* desc = pango_font_description_new();
  pango_font_description_set_family(desc, "sans-serif");
  pango_font_description_set_weight(desc, weight);
  pango_font_description_set_absolute_size(desc, px * PANGO_SCALE);
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));
  int tw = 0, th = 0;
  pango_layout_get_pixel_size(layout, &tw, &th);
  cairo_set_source_rgb(cr, r, g, b);
  cairo_move_to(cr, cx - static_cast<double>(tw) * 0.5, y);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(desc);
  g_object_unref(layout);
}

struct GuiState {
  sc::GaugeParams params{};
  GtkWidget* drawing_area = nullptr;
  GtkWidget* status_label = nullptr;
  GtkWidget* range_button = nullptr;
  GtkWidget* capacity_button = nullptr;
  bool active = false;

  void sync_labels() {
    if (!active) return;
    if (status_label != nullptr) {
      const std::string status = sc::format_status(params);
      gtk_label_set_text(GTK_LABEL(status_label), status.c_str());
    }
    if (range_button != nullptr) {
      const std::string lbl = std::string("Range: ") + sc::range_label(params.range);
      gtk_button_set_label(GTK_BUTTON(range_button), lbl.c_str());
    }
    if (capacity_button != nullptr) {
      gtk_button_set_label(GTK_BUTTON(capacity_button), params.capacity_style ? "Style: Capacity" : "Style: Standard");
    }
  }

  void queue_redraw() {
    sync_labels();
    if (active && drawing_area != nullptr) {
      gtk_widget_queue_draw(drawing_area);
    }
  }

  void teardown() noexcept {
    active = false;
    drawing_area = nullptr;
    status_label = nullptr;
    range_button = nullptr;
    capacity_button = nullptr;
  }
};

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || cr == nullptr || width <= 0 || height <= 0) return;

  const double w = static_cast<double>(width);
  const double h = static_cast<double>(height);
  const double pad = 8.0;
  const double pw = std::max(1.0, w - pad * 2.0);
  const double ph = std::max(1.0, h - pad * 2.0);

  cairo_set_source_rgb(cr, sc::kPanelBgRgb[0] / 255.0, sc::kPanelBgRgb[1] / 255.0, sc::kPanelBgRgb[2] / 255.0);
  cairo_rectangle(cr, pad, pad, pw, ph);
  cairo_fill(cr);

  cairo_set_source_rgb(cr, 51.0 / 255.0, 65.0 / 255.0, 85.0 / 255.0);
  cairo_set_line_width(cr, 1.0);
  cairo_rectangle(cr, pad, pad, pw, ph);
  cairo_stroke(cr);

  const double left_cx = pad + pw * 0.28;
  const double right_cx = pad + pw * 0.70;
  const double cy = pad + ph * 0.5;

  const double circ_x = left_cx - static_cast<double>(sc::kCircularSize) * 0.5;
  const double circ_y = cy - static_cast<double>(sc::kCircularSize) * 0.5 - 8.0;
  const nv::gauge::GaugeEntry circ_entry = sc::build_entry(st->params, true);
  cairo_save(cr);
  cairo_translate(cr, circ_x, circ_y);
  (void)nv::gauge_gtk::render_gauge_to_cairo(cr, sc::kCircularSize, sc::kCircularSize, circ_entry);
  cairo_restore(cr);

  const double lin_x = right_cx - static_cast<double>(sc::kLinearWidth) * 0.5;
  const double lin_y = cy - static_cast<double>(sc::kLinearHeight) * 0.5;
  const nv::gauge::GaugeEntry lin_entry = sc::build_entry(st->params, false);
  cairo_save(cr);
  cairo_translate(cr, lin_x, lin_y);
  (void)nv::gauge_gtk::render_gauge_to_cairo(cr, sc::kLinearWidth, sc::kLinearHeight, lin_entry);
  cairo_restore(cr);

  const std::string lin_header =
      std::string(sc::range_metric_label(st->params.range)) + " - " + sc::format_value(st->params.range, st->params.step);
  draw_centered_caption(cr, right_cx, lin_y - 24.0, lin_header, 13.0, PANGO_WEIGHT_SEMIBOLD, 226.0 / 255.0,
                        232.0 / 255.0, 240.0 / 255.0);
  draw_centered_caption(cr, left_cx, circ_y + sc::kCircularSize + 8.0,
                        st->params.capacity_style ? "CircularCapacity" : "Circular", 12.0, PANGO_WEIGHT_NORMAL,
                        148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0);
  draw_centered_caption(cr, right_cx, lin_y + sc::kLinearHeight + 10.0,
                        st->params.capacity_style ? "LinearCapacity" : "Linear", 12.0, PANGO_WEIGHT_NORMAL,
                        148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0);
}

bool check_fill_track_ocean(const char* prefix, const sc::GaugeParams& base, bool capacity_style) {
  constexpr int kLinW = static_cast<int>(sc::kLinearWidth);
  constexpr int kLinH = static_cast<int>(sc::kLinearHeight);
  constexpr int kCircS = static_cast<int>(sc::kCircularSize);
  constexpr int kLinY = kLinH / 2;
  constexpr int kCircMid = kCircS / 2;
  constexpr int kCircRightX = kCircS - 6;
  constexpr int kCircLeftX = 6;

  auto render_step = [&](sc::GaugeStep step) {
    sc::GaugeParams p = base;
    p.step = step;
    p.capacity_style = capacity_style;
    return std::pair{
        rasterize_cairo_gauge(sc::build_entry(p, false), kLinW, kLinH),
        rasterize_cairo_gauge(sc::build_entry(p, true), kCircS, kCircS),
    };
  };

  const auto [lin0, circ0] = render_step(sc::GaugeStep::P0);
  const auto [lin50, circ50] = render_step(sc::GaugeStep::P50);
  const auto [lin100, circ100] = render_step(sc::GaugeStep::P100);

  if (sc::count_differing_pixels(lin0, lin50) == 0u || sc::count_differing_pixels(lin50, lin100) == 0u ||
      sc::count_differing_pixels(circ0, circ50) == 0u || sc::count_differing_pixels(circ50, circ100) == 0u) {
    std::cerr << "FAIL: " << prefix << " 0%/50%/100% frames did not differ\n";
    return false;
  }

  const auto l0_l = sc::sample_rgb(lin0, kLinW, kLinH, 40, kLinY);
  const auto l0_r = sc::sample_rgb(lin0, kLinW, kLinH, 240, kLinY);
  const auto c0_r = sc::sample_rgb(circ0, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c0_l = sc::sample_rgb(circ0, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l0_l[2] < 120u && l0_r[2] < 120u && c0_r[2] < 120u && c0_l[2] < 120u)) {
    std::cerr << "FAIL: " << prefix << " 0% should show dim track on both halves\n";
    return false;
  }

  const auto l50_l = sc::sample_rgb(lin50, kLinW, kLinH, 40, kLinY);
  const auto l50_r = sc::sample_rgb(lin50, kLinW, kLinH, 240, kLinY);
  const auto c50_r = sc::sample_rgb(circ50, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c50_l = sc::sample_rgb(circ50, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l50_l[2] > 200u && l50_l[1] > 160u && l50_r[2] < 120u && c50_r[2] > 200u && c50_r[1] > 160u &&
        c50_l[2] < 120u)) {
    std::cerr << "FAIL: " << prefix << " 50% fill/track split mismatch\n";
    return false;
  }

  const auto l100_l = sc::sample_rgb(lin100, kLinW, kLinH, 40, kLinY);
  const auto l100_r = sc::sample_rgb(lin100, kLinW, kLinH, 240, kLinY);
  const auto c100_r = sc::sample_rgb(circ100, kCircS, kCircS, kCircRightX, kCircMid);
  const auto c100_l = sc::sample_rgb(circ100, kCircS, kCircS, kCircLeftX, kCircMid);
  if (!(l100_l[2] > 200u && l100_r[2] > 200u && c100_r[2] > 200u && c100_l[2] > 200u)) {
    std::cerr << "FAIL: " << prefix << " 100% should fill both halves\n";
    return false;
  }
  return true;
}

int run_self_test_impl() {
  constexpr int kLinW = static_cast<int>(sc::kLinearWidth);
  constexpr int kLinH = static_cast<int>(sc::kLinearHeight);
  constexpr int kCircS = static_cast<int>(sc::kCircularSize);
  constexpr int kLinY = kLinH / 2;
  constexpr int kCircMid = kCircS / 2;
  constexpr int kCircRightX = kCircS - 6;
  constexpr int kCircLeftX = 6;

  // 1. Verify normalization across all 5 steps for both 0..100 and -20..120 ranges.
  for (const sc::GaugeStep step : sc::kAllSteps) {
    for (const sc::GaugeRange range : {sc::GaugeRange::Percent, sc::GaugeRange::Thermal}) {
      const auto [lo, hi] = sc::range_bounds(range);
      const float got = nv::gauge::normalize_fraction(sc::value_for(range, step), lo, hi);
      if (std::fabs(got - sc::step_fraction(step)) > 1e-5f) {
        std::cerr << "FAIL: normalize_fraction mismatch for " << sc::range_label(range) << " " << sc::step_label(step)
                  << "\n";
        return 1;
      }
    }
  }

  // 2. Verify 0%/50%/100% fill/track pixel differences for Standard AND Capacity styles.
  sc::GaugeParams ocean_base{};
  ocean_base.tint = sc::GaugeTint::Ocean;
  if (!check_fill_track_ocean("Standard", ocean_base, false)) return 1;
  if (!check_fill_track_ocean("Capacity", ocean_base, true)) return 1;

  // 3. Verify explicit tints (Emerald, Amber) vs Inherited (tint = nullopt -> warm gold text_color).
  {
    sc::GaugeParams p_em{};
    p_em.step = sc::GaugeStep::P100;
    p_em.tint = sc::GaugeTint::Emerald;
    const auto lin_em = rasterize_cairo_gauge(sc::build_entry(p_em, false), kLinW, kLinH);
    const auto circ_em = rasterize_cairo_gauge(sc::build_entry(p_em, true), kCircS, kCircS);
    const auto em_l = sc::sample_rgb(lin_em, kLinW, kLinH, 40, kLinY);
    const auto em_c = sc::sample_rgb(circ_em, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(em_l[1] > 160u && em_l[0] < 50u && em_l[1] > em_l[2] + 30u && em_c[1] > 160u && em_c[0] < 50u)) {
      std::cerr << "FAIL: Emerald tint did not render green-dominant fill\n";
      return 1;
    }

    sc::GaugeParams p_am = p_em;
    p_am.tint = sc::GaugeTint::Amber;
    const auto lin_am = rasterize_cairo_gauge(sc::build_entry(p_am, false), kLinW, kLinH);
    const auto circ_am = rasterize_cairo_gauge(sc::build_entry(p_am, true), kCircS, kCircS);
    const auto am_l = sc::sample_rgb(lin_am, kLinW, kLinH, 40, kLinY);
    const auto am_c = sc::sample_rgb(circ_am, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(am_l[0] > 210u && am_l[1] > 90u && am_l[1] < 150u && am_l[2] < 50u && am_c[0] > 210u && am_c[2] < 50u)) {
      std::cerr << "FAIL: Amber tint did not render orange-dominant fill\n";
      return 1;
    }

    sc::GaugeParams p_inh = p_em;
    p_inh.tint = sc::GaugeTint::Inherited;
    const nv::gauge::GaugeEntry lin_inh_entry = sc::build_entry(p_inh, false);
    const nv::gauge::GaugeEntry circ_inh_entry = sc::build_entry(p_inh, true);
    if (lin_inh_entry.tint.has_value() || circ_inh_entry.tint.has_value()) {
      std::cerr << "FAIL: Inherited mode must leave GaugeEntry::tint unset\n";
      return 1;
    }
    const auto lin_inh = rasterize_cairo_gauge(lin_inh_entry, kLinW, kLinH);
    const auto circ_inh = rasterize_cairo_gauge(circ_inh_entry, kCircS, kCircS);
    const auto inh_l = sc::sample_rgb(lin_inh, kLinW, kLinH, 40, kLinY);
    const auto inh_c = sc::sample_rgb(circ_inh, kCircS, kCircS, kCircRightX, kCircMid);
    if (!(inh_l[0] > 220u && inh_l[1] > 180u && inh_l[2] < 60u && inh_c[0] > 220u && inh_c[1] > 180u &&
          inh_c[2] < 60u)) {
      std::cerr << "FAIL: Inherited mode did not render inherited warm gold color\n";
      return 1;
    }
  }

  // 4. Verify custom thermal -20..120 bounds across P0 (-20°C), P50 (50°C vs 50% text delta), and P100 (120°C).
  {
    sc::GaugeParams p_pct50{};
    p_pct50.step = sc::GaugeStep::P50;
    p_pct50.range = sc::GaugeRange::Percent;
    p_pct50.tint = sc::GaugeTint::Inherited;
    sc::GaugeParams p_th50 = p_pct50;
    p_th50.range = sc::GaugeRange::Thermal;

    const auto circ_pct50 = rasterize_cairo_gauge(sc::build_entry(p_pct50, true), kCircS, kCircS);
    const auto circ_th50 = rasterize_cairo_gauge(sc::build_entry(p_th50, true), kCircS, kCircS);
    if (sc::count_differing_pixels(circ_pct50, circ_th50) == 0u) {
      std::cerr << "FAIL: switching 50% -> 50C at identical tint did not update centered circular value_text\n";
      return 1;
    }

    sc::GaugeParams p_th0 = p_th50;
    p_th0.step = sc::GaugeStep::P0;
    const auto lin_th0 = rasterize_cairo_gauge(sc::build_entry(p_th0, false), kLinW, kLinH);
    const auto circ_th0 = rasterize_cairo_gauge(sc::build_entry(p_th0, true), kCircS, kCircS);
    if (!(sc::sample_rgb(lin_th0, kLinW, kLinH, 40, kLinY)[0] < 120u &&
          sc::sample_rgb(circ_th0, kCircS, kCircS, kCircRightX, kCircMid)[0] < 120u)) {
      std::cerr << "FAIL: thermal -20C (0%) must remain dim track\n";
      return 1;
    }

    sc::GaugeParams p_th100 = p_th50;
    p_th100.step = sc::GaugeStep::P100;
    const auto lin_th100 = rasterize_cairo_gauge(sc::build_entry(p_th100, false), kLinW, kLinH);
    const auto circ_th100 = rasterize_cairo_gauge(sc::build_entry(p_th100, true), kCircS, kCircS);
    const auto th100_l = sc::sample_rgb(lin_th100, kLinW, kLinH, 240, kLinY);
    const auto th100_c = sc::sample_rgb(circ_th100, kCircS, kCircS, kCircLeftX, kCircMid);
    if (!(th100_l[0] > 220u && th100_l[1] > 180u && th100_l[2] < 60u && th100_c[0] > 220u && th100_c[1] > 180u &&
          th100_c[2] < 60u)) {
      std::cerr << "FAIL: thermal 120C (100%) must fill both gauges with inherited gold\n";
      return 1;
    }
  }

  // 5. Finite coordinate / degenerate dimension / invalid-bound guards.
  {
    const nv::gauge::GaugeEntry entry = sc::build_entry(sc::GaugeParams{}, true);
    CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32), &cairo_surface_destroy);
    CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
    const double nan_d = std::numeric_limits<double>::quiet_NaN();
    const double inf_d = std::numeric_limits<double>::infinity();
    if (nv::gauge_gtk::render_gauge_to_cairo(nullptr, 32.0, 32.0, entry) ||
        nv::gauge_gtk::render_gauge_to_cairo(cr.get(), nan_d, 32.0, entry) ||
        nv::gauge_gtk::render_gauge_to_cairo(cr.get(), 32.0, inf_d, entry) ||
        nv::gauge_gtk::render_gauge_to_cairo(cr.get(), 0.0, 32.0, entry) ||
        nv::gauge_gtk::render_gauge_to_cairo(cr.get(), 32.0, -4.0, entry)) {
      std::cerr << "FAIL: render_gauge_to_cairo accepted invalid input\n";
      return 1;
    }
  }

  // 6. Live on_draw offscreen surface verification + safe GtkDrawingArea creation/teardown.
  {
    constexpr int kStageW = static_cast<int>(sc::kStageWidth);
    constexpr int kStageH = static_cast<int>(sc::kStageHeight);
    GuiState probe{};
    auto render_on_draw = [&]() -> std::vector<uint8_t> {
      CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kStageW, kStageH),
                              &cairo_surface_destroy);
      if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
      CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
      on_draw(nullptr, cr.get(), kStageW, kStageH, &probe);
      cr.reset();
      cairo_surface_flush(surface.get());
      return extract_surface_rgba(surface.get(), kStageW, kStageH);
    };
    const auto frame_a = render_on_draw();
    probe.params.step = sc::GaugeStep::P100;
    probe.params.range = sc::GaugeRange::Thermal;
    probe.params.tint = sc::GaugeTint::Inherited;
    probe.params.capacity_style = true;
    const auto frame_b = render_on_draw();
    if (!sc::has_non_uniform_pixels(frame_a) || !sc::has_non_uniform_pixels(frame_b) ||
        sc::count_differing_pixels(frame_a, frame_b) == 0u) {
      std::cerr << "FAIL: on_draw did not produce distinct non-blank frames\n";
      return 1;
    }
    probe.teardown();
  }

  bool widget_checked = false;
  if (gtk_init_check()) {
    GuiState probe{};
    GtkWidget* area = gtk_drawing_area_new();
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageWidth));
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageHeight));
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, &probe, nullptr);
    g_object_ref_sink(area);
    probe.teardown();
    g_object_unref(area);
    widget_checked = true;
  }

  std::cout << "PASS: gauge_gtk_self_test (0/50/100% fill+track, capacity, -20..120C, explicit+inherited tints, widget="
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

void on_step_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.step = static_cast<sc::GaugeStep>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-step")));
  st->queue_redraw();
}

void on_tint_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.tint = static_cast<sc::GaugeTint>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-tint")));
  st->queue_redraw();
}

void on_range_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.range = sc::toggle_range(st->params.range);
  st->queue_redraw();
}

void on_capacity_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.capacity_style = !st->params.capacity_style;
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
  gtk_window_set_title(GTK_WINDOW(window), "NV Gauge GTK4 Showcase");
  gtk_window_set_default_size(GTK_WINDOW(window), 680, 380);

  GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
  gtk_widget_set_margin_top(root, 8);
  gtk_widget_set_margin_bottom(root, 8);
  gtk_widget_set_margin_start(root, 8);
  gtk_widget_set_margin_end(root, 8);

  // Row 1: Discrete fill percentage steps (0% .. 100%).
  GtkWidget* step_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(step_row), gtk_label_new("Step:"));
  GtkToggleButton* step_group = nullptr;
  for (const sc::GaugeStep step : sc::kAllSteps) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::step_label(step));
    if (step_group == nullptr) {
      step_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), step_group);
    }
    if (step == st->params.step) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-step", GUINT_TO_POINTER(static_cast<unsigned int>(step)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_step_toggled), st);
    gtk_box_append(GTK_BOX(step_row), btn);
  }
  gtk_box_append(GTK_BOX(root), step_row);

  // Row 2: Tint presets + Range toggle + Capacity style toggle.
  GtkWidget* ctrl_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(ctrl_row), gtk_label_new("Tint:"));
  GtkToggleButton* tint_group = nullptr;
  for (const sc::GaugeTint tint : sc::kAllTints) {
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

  GtkWidget* range_btn = gtk_button_new_with_label("Range: 0..100 (%)");
  st->range_button = range_btn;
  g_signal_connect(range_btn, "clicked", G_CALLBACK(on_range_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), range_btn);

  GtkWidget* capacity_btn = gtk_button_new_with_label("Style: Standard");
  st->capacity_button = capacity_btn;
  g_signal_connect(capacity_btn, "clicked", G_CALLBACK(on_capacity_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), capacity_btn);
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
  st->sync_labels();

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
  GtkApplication* app = gtk_application_new("io.github.nativeview.gauge.gtk", G_APPLICATION_NON_UNIQUE);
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
