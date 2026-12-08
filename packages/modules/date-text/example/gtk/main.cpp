// Standalone GTK4 showcase for `nativeview-date-text` (`nv::date_text_gtk`).
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <limits>
#include <memory>
#include <string>
#include <vector>

#include <cairo.h>
#include <gtk/gtk.h>
#include <pango/pangocairo.h>

#include <nv/date_text/gtk/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::date_text::showcase;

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

std::vector<uint8_t> rasterize_cairo_date_text(const nv::date_text::DateTextEntry& entry, int64_t now_epoch_s,
                                               int width, int height) {
  if (width <= 0 || height <= 0) return {};
  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  cairo_set_source_rgb(cr.get(), sc::kPanelBgRgb[0] / 255.0, sc::kPanelBgRgb[1] / 255.0, sc::kPanelBgRgb[2] / 255.0);
  cairo_paint(cr.get());

  const bool drawn = nv::date_text_gtk::render_date_text_to_cairo(
      cr.get(), static_cast<double>(width), static_cast<double>(height), entry, now_epoch_s);
  cr.reset();
  cairo_surface_flush(surface.get());
  if (!drawn) return {};
  return extract_surface_rgba(surface.get(), width, height);
}

void draw_left_caption(cairo_t* cr, double x, double y, const std::string& text, double px, PangoWeight weight,
                       double r, double g, double b) noexcept {
  if (cr == nullptr || text.empty()) return;
  PangoLayout* layout = pango_cairo_create_layout(cr);
  PangoFontDescription* desc = pango_font_description_new();
  pango_font_description_set_family(desc, "sans-serif");
  pango_font_description_set_weight(desc, weight);
  pango_font_description_set_absolute_size(desc, px * PANGO_SCALE);
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));
  cairo_set_source_rgb(cr, r, g, b);
  cairo_move_to(cr, x, y);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(desc);
  g_object_unref(layout);
}

struct GuiState {
  GuiState() = default;
  GuiState(const GuiState&) = delete;
  GuiState& operator=(const GuiState&) = delete;
  GuiState(GuiState&&) = delete;
  GuiState& operator=(GuiState&&) = delete;

  sc::DateTextParams params{};
  GtkWidget* drawing_area = nullptr;
  GtkWidget* desc_label = nullptr;
  GtkWidget* status_label = nullptr;
  bool active = false;

  void sync_labels() {
    if (!active) return;
    if (desc_label != nullptr) {
      gtk_label_set_text(GTK_LABEL(desc_label), sc::mode_description(params.mode));
    }
    if (status_label != nullptr) {
      const std::string status = sc::format_status(params);
      gtk_label_set_text(GTK_LABEL(status_label), status.c_str());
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
    if (drawing_area != nullptr) {
      gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(drawing_area), nullptr, nullptr, nullptr);
    }
    drawing_area = nullptr;
    desc_label = nullptr;
    status_label = nullptr;
  }
};

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || cr == nullptr || width <= 0 || height <= 0) return;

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

  const int64_t now_epoch_s = st->params.anchor_epoch_s();

  // Primary framed DateText card.
  const double card_x = pad + 14.0;
  const double card_y = pad + 14.0;
  const double card_w = std::max(120.0, pw - 28.0);
  const double card_h = 116.0;
  cairo_set_source_rgb(cr, sc::kCardBgRgb[0] / 255.0, sc::kCardBgRgb[1] / 255.0, sc::kCardBgRgb[2] / 255.0);
  cairo_rectangle(cr, card_x, card_y, card_w, card_h);
  cairo_fill(cr);
  cairo_set_source_rgb(cr, 51.0 / 255.0, 65.0 / 255.0, 85.0 / 255.0);
  cairo_set_line_width(cr, 1.0);
  cairo_rectangle(cr, card_x, card_y, card_w, card_h);
  cairo_stroke(cr);

  const double prim_x = card_x + 14.0;
  const double prim_y = card_y + 10.0;
  const double prim_w = std::min(static_cast<double>(sc::kStageWidth), std::max(40.0, card_w - 28.0));
  const double prim_h = static_cast<double>(sc::kStageHeight);
  const nv::date_text::DateTextEntry prim_entry = sc::build_entry(st->params, st->params.mode, true);
  cairo_save(cr);
  cairo_translate(cr, prim_x, prim_y);
  (void)nv::date_text_gtk::render_date_text_to_cairo(cr, prim_w, prim_h, prim_entry, now_epoch_s);
  cairo_restore(cr);

  draw_left_caption(cr, prim_x, prim_y + prim_h + 8.0, sc::format_stage_metadata(st->params), 11.0,
                    PANGO_WEIGHT_NORMAL, 148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0);

  // 6-mode live comparison strip.
  const double strip_y = card_y + card_h + 14.0;
  const double gap = 8.0;
  const double item_w = std::max(48.0, (card_w - gap * 5.0) / 6.0);
  const double item_h = std::max(58.0, pad + ph - 14.0 - strip_y);

  for (size_t i = 0u; i < sc::kAllModes.size(); ++i) {
    const nv::date_text::DateTextMode item = sc::kAllModes[i];
    const bool selected = item == st->params.mode;
    const double ix = card_x + static_cast<double>(i) * (item_w + gap);

    cairo_set_source_rgb(cr, sc::kCardBgRgb[0] / 255.0, sc::kCardBgRgb[1] / 255.0, sc::kCardBgRgb[2] / 255.0);
    cairo_rectangle(cr, ix, strip_y, item_w, item_h);
    cairo_fill(cr);

    if (selected) {
      cairo_set_source_rgb(cr, 56.0 / 255.0, 189.0 / 255.0, 248.0 / 255.0);
      cairo_set_line_width(cr, 1.5);
    } else {
      cairo_set_source_rgb(cr, 51.0 / 255.0, 65.0 / 255.0, 85.0 / 255.0);
      cairo_set_line_width(cr, 1.0);
    }
    cairo_rectangle(cr, ix, strip_y, item_w, item_h);
    cairo_stroke(cr);

    draw_left_caption(cr, ix + 8.0, strip_y + 8.0, sc::mode_label(item), 11.0, PANGO_WEIGHT_SEMIBOLD,
                      selected ? 56.0 / 255.0 : 148.0 / 255.0, selected ? 189.0 / 255.0 : 163.0 / 255.0,
                      selected ? 248.0 / 255.0 : 184.0 / 255.0);

    const nv::date_text::DateTextEntry item_entry = sc::build_entry(st->params, item, false);
    cairo_save(cr);
    cairo_translate(cr, ix + 8.0, strip_y + 28.0);
    (void)nv::date_text_gtk::render_date_text_to_cairo(cr, std::max(16.0, item_w - 16.0),
                                                       std::max(18.0, item_h - 36.0), item_entry, now_epoch_s);
    cairo_restore(cr);
  }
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
  constexpr int kCanvasW = static_cast<int>(sc::kCanvasWidth);
  constexpr int kCanvasH = static_cast<int>(sc::kCanvasHeight);

  // 1-5. Shared formatting + pixel assertions across all 6 modes, 5 presets, 3 UTC epochs (incl. pre-1970), nudges.
  if (!sc::run_shared_pixel_self_test(rasterize_cairo_date_text)) return 1;

  // 6. Cairo render_date_text_to_cairo and GtkDateTextPaintComponent NaN/Inf/FLT_MAX bounds guards.
  {
    const nv::date_text::DateTextEntry entry =
        sc::build_entry(sc::DateTextParams{}, nv::date_text::DateTextMode::Timer, true);
    CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 32, 32), &cairo_surface_destroy);
    CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
    const double nan_d = std::numeric_limits<double>::quiet_NaN();
    const double inf_d = std::numeric_limits<double>::infinity();
    const double huge_d = static_cast<double>(std::numeric_limits<float>::max()) * 2.0;
    if (nv::date_text_gtk::render_date_text_to_cairo(nullptr, 32.0, 32.0, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), nan_d, 32.0, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), 32.0, nan_d, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), inf_d, 32.0, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), 32.0, -inf_d, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), 0.0, 32.0, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), 32.0, -4.0, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), huge_d, 32.0, entry, sc::kReferenceEpochS) ||
        nv::date_text_gtk::render_date_text_to_cairo(cr.get(), 32.0, huge_d, entry, sc::kReferenceEpochS)) {
      std::cerr << "FAIL: render_date_text_to_cairo accepted invalid input\n";
      return 1;
    }
    auto component = nv::date_text_gtk::make_date_text_paint_component();
    nv::gtk::GtkPaintContext ctx{};
    ctx.cr = cr.get();
    const float nan_f = std::numeric_limits<float>::quiet_NaN();
    const float inf_f = std::numeric_limits<float>::infinity();
    if (component->paint(ctx, 1u, NvLayoutRect{nan_f, 0.0f, 32.0f, 32.0f}) ||
        component->paint(ctx, 1u, NvLayoutRect{0.0f, inf_f, 32.0f, 32.0f}) ||
        cairo_status(cr.get()) != CAIRO_STATUS_SUCCESS) {
      std::cerr << "FAIL: GtkDateTextPaintComponent::paint poisoned cairo context or accepted non-finite offset\n";
      return 1;
    }
  }

  // 7. Live on_draw offscreen surface verification + post-teardown no-op check.
  {
    GuiState probe{};
    probe.active = true;
    const auto frame_a = render_probe_on_draw(nullptr, probe, kCanvasW, kCanvasH);
    probe.params.mode = nv::date_text::DateTextMode::Date;
    probe.params.preset = sc::TimestampPreset::RecentPast;
    probe.params.epoch = sc::EpochPreset::Pre1970;
    probe.params.nudge_s = sc::kNudgeStepS;
    const auto frame_b = render_probe_on_draw(nullptr, probe, kCanvasW, kCanvasH);
    if (!sc::verify_distinct("on_draw state update", frame_a, frame_b)) return 1;

    probe.teardown();
    const auto after_teardown = render_probe_on_draw(nullptr, probe, kCanvasW, kCanvasH);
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
    GtkWidget* area = gtk_drawing_area_new();
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), kCanvasW);
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), kCanvasH);
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, &probe, nullptr);
    g_object_ref_sink(area);
    probe.active = true;
    probe.drawing_area = area;
    const auto active_draw = render_probe_on_draw(GTK_DRAWING_AREA(area), probe, kCanvasW, kCanvasH);
    if (active_draw.empty() || !sc::has_non_uniform_pixels(active_draw)) {
      std::cerr << "FAIL: gtk_init_check on_draw produced blank output while active\n";
      probe.teardown();
      g_object_unref(area);
      return 1;
    }
    probe.teardown();
    const auto after_teardown = render_probe_on_draw(GTK_DRAWING_AREA(area), probe, kCanvasW, kCanvasH);
    g_object_unref(area);
    if (after_teardown.empty() || !std::all_of(after_teardown.begin(), after_teardown.end(), [](uint8_t b) {
          return b == 0u;
        })) {
      std::cerr << "FAIL: gtk_init_check on_draw was not a no-op after teardown\n";
      return 1;
    }
    widget_checked = true;
  }

  std::cout << "PASS: date_text_gtk_self_test (6 modes, 5 presets, 3 UTC epochs incl. pre-1970, nudges, bounds, widget="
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

void on_mode_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.mode =
      static_cast<nv::date_text::DateTextMode>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-mode")));
  st->queue_redraw();
}

void on_preset_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.preset =
      static_cast<sc::TimestampPreset>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-preset")));
  st->params.nudge_s = 0;
  st->queue_redraw();
}

void on_epoch_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.epoch = static_cast<sc::EpochPreset>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-epoch")));
  st->params.nudge_s = 0;
  st->queue_redraw();
}

void on_nudge_minus_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.nudge_s = sc::saturating_sub(st->params.nudge_s, sc::kNudgeStepS);
  st->queue_redraw();
}

void on_nudge_plus_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.nudge_s = sc::saturating_add(st->params.nudge_s, sc::kNudgeStepS);
  st->queue_redraw();
}

void on_nudge_reset_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.nudge_s = 0;
  st->queue_redraw();
}

void on_drawing_area_destroy(GtkWidget* area, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st != nullptr && st->drawing_area == area) {
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), nullptr, nullptr, nullptr);
    st->drawing_area = nullptr;
  }
}

void on_container_destroy(GtkWidget*, gpointer user_data) {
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
  gtk_window_set_title(GTK_WINDOW(window), "NV DateText GTK4 Showcase");
  gtk_window_set_default_size(GTK_WINDOW(window), 840, 440);

  GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
  gtk_widget_set_margin_top(root, 8);
  gtk_widget_set_margin_bottom(root, 8);
  gtk_widget_set_margin_start(root, 8);
  gtk_widget_set_margin_end(root, 8);

  GtkWidget* desc = gtk_label_new(sc::mode_description(st->params.mode));
  gtk_label_set_xalign(GTK_LABEL(desc), 0.0f);
  st->desc_label = desc;
  gtk_box_append(GTK_BOX(root), desc);

  // Row 1: All 6 DateTextMode toggle buttons.
  GtkWidget* mode_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(mode_row), gtk_label_new("Mode:"));
  GtkToggleButton* mode_group = nullptr;
  for (const nv::date_text::DateTextMode mode : sc::kAllModes) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::mode_label(mode));
    if (mode_group == nullptr) {
      mode_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), mode_group);
    }
    if (mode == st->params.mode) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-mode", GUINT_TO_POINTER(static_cast<unsigned int>(mode)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_mode_toggled), st);
    gtk_box_append(GTK_BOX(mode_row), btn);
  }
  gtk_box_append(GTK_BOX(root), mode_row);

  // Row 2: All 5 timestamp presets.
  GtkWidget* preset_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(preset_row), gtk_label_new("Preset:"));
  GtkToggleButton* preset_group = nullptr;
  for (const sc::TimestampPreset preset : sc::kAllPresets) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::preset_label(preset));
    if (preset_group == nullptr) {
      preset_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), preset_group);
    }
    if (preset == st->params.preset) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-preset", GUINT_TO_POINTER(static_cast<unsigned int>(preset)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_preset_toggled), st);
    gtk_box_append(GTK_BOX(preset_row), btn);
  }
  gtk_box_append(GTK_BOX(root), preset_row);

  // Row 3: 3 UTC reference epochs + target nudge buttons (-60s, +60s, Reset).
  GtkWidget* epoch_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(epoch_row), gtk_label_new("UTC Epoch:"));
  GtkToggleButton* epoch_group = nullptr;
  for (const sc::EpochPreset epoch : sc::kAllEpochs) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::epoch_label(epoch));
    if (epoch_group == nullptr) {
      epoch_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), epoch_group);
    }
    if (epoch == st->params.epoch) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-epoch", GUINT_TO_POINTER(static_cast<unsigned int>(epoch)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_epoch_toggled), st);
    gtk_box_append(GTK_BOX(epoch_row), btn);
  }

  GtkWidget* minus_btn = gtk_button_new_with_label("-60s");
  GtkWidget* plus_btn = gtk_button_new_with_label("+60s");
  GtkWidget* reset_btn = gtk_button_new_with_label("Reset");
  g_signal_connect(minus_btn, "clicked", G_CALLBACK(on_nudge_minus_clicked), st);
  g_signal_connect(plus_btn, "clicked", G_CALLBACK(on_nudge_plus_clicked), st);
  g_signal_connect(reset_btn, "clicked", G_CALLBACK(on_nudge_reset_clicked), st);
  gtk_box_append(GTK_BOX(epoch_row), minus_btn);
  gtk_box_append(GTK_BOX(epoch_row), plus_btn);
  gtk_box_append(GTK_BOX(epoch_row), reset_btn);
  gtk_box_append(GTK_BOX(root), epoch_row);

  GtkWidget* area = gtk_drawing_area_new();
  gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kCanvasWidth));
  gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kCanvasHeight));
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
  st->sync_labels();

  // Connect destroy on window, root, and drawing_area so sibling pointers never dangle during GtkWindow::dispose.
  g_signal_connect(window, "destroy", G_CALLBACK(on_container_destroy), st);
  g_signal_connect(root, "destroy", G_CALLBACK(on_container_destroy), st);
  gtk_window_set_child(GTK_WINDOW(window), root);
  gtk_window_present(GTK_WINDOW(window));
}

void on_app_shutdown(GApplication*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st != nullptr) st->teardown();
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app = gtk_application_new("io.github.nativeview.date_text.gtk", G_APPLICATION_NON_UNIQUE);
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
