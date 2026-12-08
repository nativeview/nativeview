// Standalone GTK4 showcase for `nativeview-shader` (`nv::shader_gtk::GtkShaderPaintComponent`).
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

#include <nv/shader/gtk/paint_component.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::shader_cxx::showcase;

using CairoSurfacePtr = std::unique_ptr<cairo_surface_t, decltype(&cairo_surface_destroy)>;
using CairoContextPtr = std::unique_ptr<cairo_t, decltype(&cairo_destroy)>;

struct CairoRaster {
  int width = 0;
  int height = 0;
  std::vector<uint8_t> rgba;

  uint8_t alpha_at(int x, int y) const noexcept {
    if (rgba.empty() || x < 0 || y < 0 || x >= width || y >= height) return 0u;
    const size_t idx = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
    if (idx + 3u >= rgba.size()) return 0u;
    return rgba[idx + 3u];
  }
};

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

CairoRaster render_shader_cairo(nv::shader_gtk::GtkShaderPaintComponent& comp, sc::ShaderShowcaseSession& session,
                                const sc::SceneParams& params, int width, int height, bool full = false) {
  CairoRaster out{};
  if (width <= 0 || height <= 0 || !session.sync(comp, params, full)) return out;

  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return out;
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_CLEAR);
  cairo_paint(cr.get());
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_OVER);

  nv::gtk::GtkPaintContext ctx{cr.get()};
  const bool ok = comp.paint(
      ctx, session.node_id(), NvLayoutRect{0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height)});
  cr.reset();
  cairo_surface_flush(surface.get());

  if (ok) {
    out.width = width;
    out.height = height;
    out.rgba = extract_surface_rgba(surface.get(), width, height);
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
  GuiState() = default;
  nv::shader_gtk::GtkShaderPaintComponent component;
  sc::ShaderShowcaseSession session;
  sc::SceneParams params{};
  GtkWidget* drawing_area = nullptr;
  GtkWidget* status_label = nullptr;
  GtkWidget* curve_button = nullptr;
  guint anim_source_id = 0u;
  guint status_idle_id = 0u;
  std::string last_status_text;
  bool active = false;

  static gboolean on_status_idle(gpointer user_data) {
    auto* st = static_cast<GuiState*>(user_data);
    if (st == nullptr) return G_SOURCE_REMOVE;
    st->status_idle_id = 0u;
    st->update_status();
    return G_SOURCE_REMOVE;
  }

  void update_status() {
    if (!active || status_label == nullptr) return;
    const std::string status =
        sc::format_status(params, component.cached_surface_count(), component.cached_surface_bytes());
    if (status == last_status_text) return;
    last_status_text = status;
    gtk_label_set_text(GTK_LABEL(status_label), last_status_text.c_str());
  }

  void schedule_status_update() {
    if (!active || status_label == nullptr) return;
    const std::string status =
        sc::format_status(params, component.cached_surface_count(), component.cached_surface_bytes());
    if (status == last_status_text) return;
    if (status_idle_id == 0u) {
      status_idle_id = g_idle_add(on_status_idle, this);
    }
  }

  void sync_and_redraw(bool full = false) {
    (void)session.sync(component, params, full);
    update_status();
    if (active && drawing_area != nullptr) {
      gtk_widget_queue_draw(drawing_area);
    }
  }

  void stop_animation() noexcept {
    if (anim_source_id != 0u) {
      g_source_remove(anim_source_id);
      anim_source_id = 0u;
    }
  }

  void teardown() noexcept {
    active = false;
    stop_animation();
    if (status_idle_id != 0u) {
      g_source_remove(status_idle_id);
      status_idle_id = 0u;
    }
    last_status_text.clear();
    drawing_area = nullptr;
    status_label = nullptr;
    curve_button = nullptr;
    component.clear();
  }
};

gboolean on_anim_tick(gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !st->params.animate) {
    if (st != nullptr) st->anim_source_id = 0u;
    return G_SOURCE_REMOVE;
  }
  if (st->drawing_area != nullptr) {
    gtk_widget_queue_draw(st->drawing_area);
  }
  return G_SOURCE_CONTINUE;
}

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || width <= 0 || height <= 0) return;

  cairo_set_source_rgb(cr, 11.0 / 255.0, 17.0 / 255.0, 32.0 / 255.0);
  cairo_paint(cr);

  constexpr float kPad = 16.0f;
  const float w = std::max(1.0f, static_cast<float>(width) - kPad * 2.0f);
  const float h = std::max(1.0f, static_cast<float>(height) - kPad * 2.0f);
  nv::gtk::GtkPaintContext ctx{cr};
  (void)st->component.paint(ctx, st->session.node_id(), NvLayoutRect{kPad, kPad, w, h});
  st->schedule_status_update();
}

int run_self_test_impl() {
  constexpr int kW = 96;
  constexpr int kH = 64;

  nv::shader_gtk::GtkShaderPaintComponent comp;
  sc::ShaderShowcaseSession session;

  // 1. Verify all 5 presets paint distinct non-empty pixel buffers.
  std::array<std::vector<uint8_t>, 5> preset_buffers{};
  for (size_t i = 0u; i < sc::kAllPresets.size(); ++i) {
    sc::SceneParams p{};
    p.preset = sc::kAllPresets[i];
    p.clip_to_bounds = false;
    const CairoRaster r = render_shader_cairo(comp, session, p, kW, kH, i == 0u);
    if (r.rgba.empty() || sc::count_non_zero_bytes(r.rgba) == 0u) {
      std::cerr << "FAIL: blank Cairo pixels for preset " << sc::preset_label(p.preset) << "\n";
      return 1;
    }
    preset_buffers[i] = r.rgba;
  }
  for (size_t i = 0u; i < preset_buffers.size(); ++i) {
    for (size_t j = i + 1u; j < preset_buffers.size(); ++j) {
      if (!verify_distinct("preset pair", preset_buffers[i], preset_buffers[j])) return 1;
    }
  }

  // 2. Verify palette and iTime mutations visibly change rendered pixels.
  sc::SceneParams base{};
  base.preset = nv::shader_cxx::ShaderPreset::MeshGradient;
  base.clip_to_bounds = false;
  base.time_s = 0.0f;
  const auto oceanic = render_shader_cairo(comp, session, base, kW, kH);

  sc::SceneParams sunset = base;
  sunset.palette = sc::ShaderPalette::Sunset;
  const auto sunset_r = render_shader_cairo(comp, session, sunset, kW, kH);

  sc::SceneParams emerald = base;
  emerald.palette = sc::ShaderPalette::Emerald;
  const auto emerald_r = render_shader_cairo(comp, session, emerald, kW, kH);

  if (!verify_distinct("Oceanic vs Sunset", oceanic.rgba, sunset_r.rgba) ||
      !verify_distinct("Oceanic vs Emerald", oceanic.rgba, emerald_r.rgba) ||
      !verify_distinct("Sunset vs Emerald", sunset_r.rgba, emerald_r.rgba)) {
    return 1;
  }

  sc::SceneParams later = base;
  later.time_s = 1.25f;
  const auto later_r = render_shader_cairo(comp, session, later, kW, kH);
  if (!verify_distinct("iTime 0.0s vs 1.25s", oceanic.rgba, later_r.rgba)) return 1;

  // 3. Verify rounded (Circular) and G2 Continuous clipping masks corners while unclipped fills corners.
  if (oceanic.rgba.empty() || oceanic.alpha_at(0, 0) != 255u) {
    std::cerr << "FAIL: unclipped corner should be opaque\n";
    return 1;
  }

  sc::SceneParams circular = base;
  circular.clip_to_bounds = true;
  circular.corner_curve = NV_CORNER_CURVE_CIRCULAR;
  circular.border_radius = 20.0f;
  const auto circ_r = render_shader_cairo(comp, session, circular, kW, kH);
  if (circ_r.rgba.empty() || circ_r.alpha_at(0, 0) != 0u || circ_r.alpha_at(kW / 2, kH / 2) != 255u) {
    std::cerr << "FAIL: circular clip did not mask corner cleanly\n";
    return 1;
  }

  sc::SceneParams continuous = circular;
  continuous.corner_curve = NV_CORNER_CURVE_CONTINUOUS;
  const auto cont_r = render_shader_cairo(comp, session, continuous, kW, kH);
  if (cont_r.rgba.empty() || cont_r.alpha_at(0, 0) != 0u || cont_r.alpha_at(kW / 2, kH / 2) != 255u) {
    std::cerr << "FAIL: continuous clip did not mask corner cleanly\n";
    return 1;
  }
  if (!verify_distinct("Circular vs Continuous corner clip", circ_r.rgba, cont_r.rgba)) return 1;

  // 4. Verify cache eviction on memory pressure and clear().
  if (comp.cached_surface_count() == 0u) {
    std::cerr << "FAIL: expected cached surfaces before memory pressure\n";
    return 1;
  }
  comp.on_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  if (comp.cached_surface_count() != 0u || comp.cached_surface_bytes() != 0u) {
    std::cerr << "FAIL: on_memory_pressure(BACKGROUND) did not evict cached surfaces\n";
    return 1;
  }
  comp.clear();
  {
    CairoSurfacePtr surf(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kW, kH), &cairo_surface_destroy);
    if (!surf || cairo_surface_status(surf.get()) != CAIRO_STATUS_SUCCESS) {
      std::cerr << "FAIL: could not create Cairo surface for clear() check\n";
      return 1;
    }
    CairoContextPtr cr(cairo_create(surf.get()), &cairo_destroy);
    nv::gtk::GtkPaintContext ctx{cr.get()};
    const bool painted =
        comp.paint(ctx, session.node_id(), NvLayoutRect{0.0f, 0.0f, static_cast<float>(kW), static_cast<float>(kH)});
    if (painted) {
      std::cerr << "FAIL: paint should return false after clear()\n";
      return 1;
    }
  }

  // 5. Verify live on_draw callback directly onto an offscreen Cairo surface across two distinct presets,
  // plus construct GtkDrawingArea when display is present.
  {
    constexpr int kStageW = static_cast<int>(sc::kStageWidth);
    constexpr int kStageH = static_cast<int>(sc::kStageHeight);
    GuiState probe_state{};
    auto render_on_draw = [&](nv::shader_cxx::ShaderPreset preset, bool full) -> std::vector<uint8_t> {
      probe_state.params.preset = preset;
      if (!probe_state.session.sync(probe_state.component, probe_state.params, full)) return {};
      CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kStageW, kStageH),
                              &cairo_surface_destroy);
      if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
      CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
      on_draw(nullptr, cr.get(), kStageW, kStageH, &probe_state);
      cr.reset();
      cairo_surface_flush(surface.get());
      return extract_surface_rgba(surface.get(), kStageW, kStageH);
    };
    const std::vector<uint8_t> draw_a = render_on_draw(sc::kAllPresets[0], true);
    const std::vector<uint8_t> draw_b = render_on_draw(sc::kAllPresets[1], false);
    probe_state.teardown();
    if (sc::count_non_zero_bytes(draw_a) == 0u || sc::count_non_zero_bytes(draw_b) == 0u) {
      std::cerr << "FAIL: on_draw produced blank output\n";
      return 1;
    }
    if (!verify_distinct("on_draw preset A vs B", draw_a, draw_b)) return 1;
  }

  bool widget_checked = false;
  if (gtk_init_check()) {
    GuiState probe_state{};
    (void)probe_state.session.sync(probe_state.component, probe_state.params, true);
    GtkWidget* area = gtk_drawing_area_new();
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageWidth));
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kStageHeight));
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, &probe_state, nullptr);
    g_object_ref_sink(area);
    g_object_unref(area);
    probe_state.teardown();
    widget_checked = true;
  }

  std::cout << "PASS: shader_gtk_self_test (5 presets, 3 palettes, iTime, circular/continuous clip, cache eviction, "
               "widget="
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

void on_preset_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.preset =
      static_cast<nv::shader_cxx::ShaderPreset>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-preset")));
  st->sync_and_redraw();
}

void on_palette_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  st->params.palette =
      static_cast<sc::ShaderPalette>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), "nv-palette")));
  st->sync_and_redraw();
}

void on_step_time(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.time_s += 0.25f;
  st->sync_and_redraw();
}

void on_reset_time(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.time_s = 0.0f;
  st->sync_and_redraw();
}

void on_animate_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.animate = gtk_toggle_button_get_active(btn) != FALSE;
  if (st->params.animate) {
    if (st->anim_source_id == 0u) {
      st->anim_source_id = g_timeout_add(33u, on_anim_tick, st);
    }
  } else {
    st->stop_animation();
  }
  st->sync_and_redraw();
}

void on_clip_toggled(GtkToggleButton* btn, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.clip_to_bounds = gtk_toggle_button_get_active(btn) != FALSE;
  st->sync_and_redraw();
}

void on_curve_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.corner_curve = st->params.corner_curve == NV_CORNER_CURVE_CONTINUOUS ? NV_CORNER_CURVE_CIRCULAR
                                                                                  : NV_CORNER_CURVE_CONTINUOUS;
  if (st->curve_button != nullptr) {
    const std::string label = std::string("Curve: ") + sc::corner_curve_label(st->params.corner_curve);
    gtk_button_set_label(GTK_BUTTON(st->curve_button), label.c_str());
  }
  st->sync_and_redraw();
}

void on_trim_cache(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active) return;
  st->component.on_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  st->update_status();
  if (st->drawing_area != nullptr) gtk_widget_queue_draw(st->drawing_area);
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
  gtk_window_set_title(GTK_WINDOW(window), "NV Shader GTK4 Showcase");
  gtk_window_set_default_size(GTK_WINDOW(window), 780, 480);

  GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
  gtk_widget_set_margin_top(root, 8);
  gtk_widget_set_margin_bottom(root, 8);
  gtk_widget_set_margin_start(root, 8);
  gtk_widget_set_margin_end(root, 8);

  // Preset selector row.
  GtkWidget* preset_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(preset_row), gtk_label_new("Preset:"));
  GtkToggleButton* preset_group = nullptr;
  for (nv::shader_cxx::ShaderPreset preset : sc::kAllPresets) {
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

  // Palette + time + clip + cache controls row.
  GtkWidget* ctrl_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
  gtk_box_append(GTK_BOX(ctrl_row), gtk_label_new("Palette:"));
  GtkToggleButton* palette_group = nullptr;
  for (sc::ShaderPalette palette : sc::kAllPalettes) {
    GtkWidget* btn = gtk_toggle_button_new_with_label(sc::palette_label(palette));
    if (palette_group == nullptr) {
      palette_group = GTK_TOGGLE_BUTTON(btn);
    } else {
      gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), palette_group);
    }
    if (palette == st->params.palette) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), TRUE);
    g_object_set_data(G_OBJECT(btn), "nv-palette", GUINT_TO_POINTER(static_cast<unsigned int>(palette)));
    g_signal_connect(btn, "toggled", G_CALLBACK(on_palette_toggled), st);
    gtk_box_append(GTK_BOX(ctrl_row), btn);
  }

  GtkWidget* step_btn = gtk_button_new_with_label("iTime +0.25s");
  g_signal_connect(step_btn, "clicked", G_CALLBACK(on_step_time), st);
  gtk_box_append(GTK_BOX(ctrl_row), step_btn);

  GtkWidget* reset_btn = gtk_button_new_with_label("Reset iTime");
  g_signal_connect(reset_btn, "clicked", G_CALLBACK(on_reset_time), st);
  gtk_box_append(GTK_BOX(ctrl_row), reset_btn);

  GtkWidget* anim_btn = gtk_toggle_button_new_with_label("Animate");
  g_signal_connect(anim_btn, "toggled", G_CALLBACK(on_animate_toggled), st);
  gtk_box_append(GTK_BOX(ctrl_row), anim_btn);

  GtkWidget* clip_btn = gtk_toggle_button_new_with_label("Clip to Bounds");
  gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(clip_btn), st->params.clip_to_bounds ? TRUE : FALSE);
  g_signal_connect(clip_btn, "toggled", G_CALLBACK(on_clip_toggled), st);
  gtk_box_append(GTK_BOX(ctrl_row), clip_btn);

  GtkWidget* curve_btn = gtk_button_new_with_label("Curve: Continuous");
  st->curve_button = curve_btn;
  g_signal_connect(curve_btn, "clicked", G_CALLBACK(on_curve_clicked), st);
  gtk_box_append(GTK_BOX(ctrl_row), curve_btn);

  GtkWidget* trim_btn = gtk_button_new_with_label("Trim Cache");
  g_signal_connect(trim_btn, "clicked", G_CALLBACK(on_trim_cache), st);
  gtk_box_append(GTK_BOX(ctrl_row), trim_btn);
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
  st->sync_and_redraw(true);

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
  GtkApplication* app = gtk_application_new("io.github.nativeview.shader.gtk", G_APPLICATION_NON_UNIQUE);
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
