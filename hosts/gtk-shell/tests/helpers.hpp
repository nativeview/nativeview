#pragma once

#include <nv/gtk/host.hpp>
#include <nv/gtk/internal.hpp>

#include <nv/host/testing/scratch_dir.hpp>
#include <nv/host/testing/scripted_app.hpp>
#if __has_include(<nv/text_input/hints.hpp>)
#include <nv/text_input/hints.hpp>
#endif

#include <cmath>
#include <cstdlib>
#include <iostream>
#include <string>

#define NV_CHECK(expr)                                                                         \
  do {                                                                                          \
    if (!(expr)) {                                                                              \
      std::cerr << "NV_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr << "\n"; \
      std::abort();                                                                             \
    }                                                                                           \
  } while (0)

namespace nv::gtk::test {

using host::testing::ScratchDir;
using host::testing::ScriptedApp;

inline bool approx(double a, double b, double eps = 1.5) { return std::fabs(a - b) <= eps; }

inline std::string label_text(GtkWidget* w) {
  return w != nullptr && GTK_IS_LABEL(w) ? std::string(gtk_label_get_text(GTK_LABEL(w))) : std::string();
}

inline int request_width(GtkWidget* w) {
  int width = -1;
  gtk_widget_get_size_request(w, &width, nullptr);
  return width;
}

inline int request_height(GtkWidget* w) {
  int height = -1;
  gtk_widget_get_size_request(w, nullptr, &height);
  return height;
}

/// Position of a child widget relative to `parent` via GTK4's real `gtk_widget_compute_point`.
inline std::pair<float, float> child_position(GtkWidget* parent, GtkWidget* child) {
  if (parent == nullptr || child == nullptr) return {0.0f, 0.0f};
  graphene_point_t zero = GRAPHENE_POINT_INIT(0.0f, 0.0f);
  graphene_point_t out{};
  if (gtk_widget_get_root(parent) == nullptr) {
    if (GTK_IS_FIXED(parent)) {
      float x = 0.0f;
      float y = 0.0f;
      if (GskTransform* tr = gtk_fixed_get_child_transform(GTK_FIXED(parent), child)) {
        gsk_transform_to_translate(tr, &x, &y);
        return {x, y};
      }
    }
    int rw = -1;
    int rh = -1;
    gtk_widget_get_size_request(parent, &rw, &rh);
    gtk_widget_allocate(parent, std::max(1, rw), std::max(1, rh), -1, nullptr);
  }
  if (gtk_widget_compute_point(child, parent, &zero, &out)) {
    return {out.x, out.y};
  }
  return {0.0f, 0.0f};
}

/// Shows `host` in a toplevel and spins the main loop until it is allocated (bounded).
inline GtkWidget* present(NvGtkHost& host, int width, int height) {
  GtkWidget* window = gtk_window_new();
  gtk_window_set_default_size(GTK_WINDOW(window), width, height);
  gtk_window_set_child(GTK_WINDOW(window), host.host_widget());
  gtk_window_present(GTK_WINDOW(window));
  for (int i = 0; i < 400 && gtk_widget_get_width(host.host_widget()) <= 0; ++i) {
    g_main_context_iteration(nullptr, FALSE);
  }
  return window;
}

inline void spin(int iterations = 50) {
  for (int i = 0; i < iterations; ++i) g_main_context_iteration(nullptr, FALSE);
}

/// Renders the `ScriptedApp`'s pending ops and mirrors them into widgets.
inline void flush(NvGtkHost& host) {
  (void)host.session().dispatch(ScriptedApp::flush_event(host.surface_id()));
  (void)host.pump();
}

/// Text node helper for scripted scenes.
inline void text_node(host::Nv02Writer& w, uint32_t id, std::string_view text) {
  w.create(id);
  (void)w.set_str(id, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, text);
}

/// Unwraps a `GtkScrolledWindow` (through its implicit `GtkViewport` and fading-edge bin) to its
/// inner `GtkFixed` content container.
inline GtkWidget* scroll_content(GtkWidget* scroll) noexcept {
  if (scroll == nullptr || !GTK_IS_SCROLLED_WINDOW(scroll)) return nullptr;
  GtkWidget* content = gtk_scrolled_window_get_child(GTK_SCROLLED_WINDOW(scroll));
  if (content != nullptr && GTK_IS_VIEWPORT(content)) {
    content = gtk_viewport_get_child(GTK_VIEWPORT(content));
  }
  if (content != nullptr && !GTK_IS_FIXED(content)) {
    content = gtk_widget_get_first_child(content);
  }
  return content;
}

}  // namespace nv::gtk::test
