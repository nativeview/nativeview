// Shared GTK4 helpers for standalone C++20 module showcases: the `GtkApplication` run loop,
// teardown signal handlers, GLib draining, log buffers, and Pango captions.
#pragma once

#include <gtk/gtk.h>
#include <pango/pangocairo.h>

#include <string>
#include <string_view>
#include <type_traits>

namespace nv::host::testing {

/// Dispatches every pending source of the default `GMainContext` without blocking.
inline void drain_glib_events() {
  while (g_main_context_iteration(nullptr, FALSE)) {
  }
}

/// Appends `line` plus a newline at the end of `buffer` (no-op when null).
inline void append_text_line(GtkTextBuffer* buffer, std::string_view line) {
  if (buffer == nullptr) return;
  GtkTextIter end{};
  gtk_text_buffer_get_end_iter(buffer, &end);
  const std::string text = std::string(line) + "\n";
  gtk_text_buffer_insert(buffer, &end, text.c_str(), static_cast<int>(text.size()));
}

/// [`append_text_line`] of `prefix` + `detail` that never throws.
inline void append_log_line(GtkTextBuffer* buffer, std::string_view prefix, const char* detail = nullptr) noexcept {
  try {
    std::string line(prefix);
    if (detail != nullptr) line += detail;
    append_text_line(buffer, line);
  } catch (...) {
  }
}

/// Draws `text` with its top-left at (`x`, `y`) in a `px`-sized sans-serif face of `weight` and
/// colour (`r`, `g`, `b`).
inline void draw_pango_caption(cairo_t* cr, double x, double y, std::string_view text, double px, PangoWeight weight,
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

/// Signal handler (`destroy`, `shutdown`, ...) calling `State::teardown()` on its user data.
template <class State>
void teardown_on_signal(gpointer, gpointer user_data) {
  if (auto* st = static_cast<State*>(user_data)) st->teardown();
}

/// `destroy` handler clearing `State::*Field` when it still points at the destroyed widget.
template <class State, GtkWidget* State::*Field>
void forget_on_destroy(GtkWidget* widget, gpointer user_data) {
  auto* st = static_cast<State*>(user_data);
  if (st != nullptr && st->*Field == widget) st->*Field = nullptr;
}

/// `toggled` handler assigning `State::params.*ParamField` from `g_object_get_data(btn, key)`
/// and queueing a redraw when the toggle button becomes active.
template <class State, auto ParamField>
inline void apply_enum_toggle(GtkToggleButton* btn, gpointer user_data, const char* key) {
  auto* st = static_cast<State*>(user_data);
  if (st == nullptr || !st->active || !gtk_toggle_button_get_active(btn)) return;
  using EnumT = std::remove_reference_t<decltype(st->params.*ParamField)>;
  st->params.*ParamField = static_cast<EnumT>(GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(btn), key)));
  st->queue_redraw();
}

/// `clicked` handler stepping `State::params.zoom_percent` through `next_zoom`, relabelling
/// `State::zoom_button` "Zoom: N%" and queueing a redraw.
template <class State>
void step_zoom_on_click(GtkButton*, gpointer user_data) {
  auto* st = static_cast<State*>(user_data);
  if (st == nullptr || !st->active) return;
  st->params.zoom_percent = decltype(st->params)::next_zoom(st->params.zoom_percent);
  if (st->zoom_button != nullptr) {
    const std::string label = "Zoom: " + std::to_string(st->params.zoom_percent) + "%";
    gtk_button_set_label(GTK_BUTTON(st->zoom_button), label.c_str());
  }
  st->queue_redraw();
}

/// Runs a non-unique `GtkApplication` `app_id` over one `State`: `on_activate` builds the window,
/// and `State::teardown()` runs on `shutdown` and again after the loop exits.
template <class State>
int run_gtk_showcase(const char* app_id, int argc, char** argv, void (*on_activate)(GtkApplication*, gpointer)) {
  State state{};
  GtkApplication* app = gtk_application_new(app_id, G_APPLICATION_NON_UNIQUE);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  g_signal_connect(app, "shutdown", G_CALLBACK(teardown_on_signal<State>), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  state.teardown();
  g_object_unref(app);
  return rc;
}

}  // namespace nv::host::testing
