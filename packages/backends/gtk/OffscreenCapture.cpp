// Headless GTK4 offscreen PNG capture via `GtkSnapshot` + `GskCairoRenderer` +
// `cairo_surface_write_to_png` with zero visible mapped window.
#include <nv/gtk/offscreen_capture.hpp>

#include <nv/host/launch_options.hpp>

#include <cairo.h>
#include <gsk/gsk.h>

#include <algorithm>
#include <cstdint>
#include <string>
#include <vector>

namespace nv::gtk {

namespace {

bool fail_gtk_capture(std::string* out_error, std::string msg) {
  if (out_error != nullptr) *out_error = std::move(msg);
  return false;
}

/// Allocates `widget` and its children synchronously without mapping a toplevel window.
void allocate_offscreen_tree(GtkWidget* widget, int width, int height) {
  if (widget == nullptr) return;
  int min_w = 0, nat_w = 0, min_h = 0, nat_h = 0;
  gtk_widget_measure(widget, GTK_ORIENTATION_HORIZONTAL, -1, &min_w, &nat_w, nullptr, nullptr);
  gtk_widget_measure(widget, GTK_ORIENTATION_VERTICAL, width, &min_h, &nat_h, nullptr, nullptr);
  gtk_widget_allocate(widget, width, height, -1, nullptr);
}

}  // namespace

bool capture_host_to_png(NvGtkHost& host, int width_dips, int height_dips, float scale,
                         std::string_view out_png_path, std::string* out_error) {
  if (out_png_path.empty()) return fail_gtk_capture(out_error, "empty PNG output path");
  uint32_t px_w = 0u;
  uint32_t px_h = 0u;
  if (!nv::host::resolve_screenshot_px(width_dips, height_dips, scale, px_w, px_h)) {
    return fail_gtk_capture(out_error, "screenshot pixel size must be 1..16384 px");
  }

  host.set_surface_size(static_cast<float>(width_dips), static_cast<float>(height_dips), scale);
  (void)host.pump();

  GtkWidget* host_widget = host.host_widget();
  if (host_widget == nullptr) return fail_gtk_capture(out_error, "host widget is null");

  // Attach to a temporary realized-only `GtkWindow` (never presented or shown: `visible=0,
  // mapped=0`, zero visible OS window) so GTK4 provides a valid `GtkRoot`/CSS context while
  // mapping only `host_widget` for `gtk_widget_snapshot_child`.
  GtkWidget* prev_parent = gtk_widget_get_parent(host_widget);
  GtkWidget* offscreen_win = nullptr;
  GtkWidget* snapshot_parent = prev_parent;
  bool mapped_by_capture = false;
  if (prev_parent == nullptr) {
    offscreen_win = gtk_window_new();
    gtk_window_set_decorated(GTK_WINDOW(offscreen_win), FALSE);
    gtk_window_set_default_size(GTK_WINDOW(offscreen_win), width_dips, height_dips);
    gtk_widget_set_size_request(host_widget, width_dips, height_dips);
    gtk_window_set_child(GTK_WINDOW(offscreen_win), host_widget);
    gtk_widget_realize(offscreen_win);
    if (!gtk_widget_get_mapped(host_widget)) {
      gtk_widget_map(host_widget);
      mapped_by_capture = true;
    }
    snapshot_parent = offscreen_win;
    allocate_offscreen_tree(host_widget, width_dips, height_dips);
  } else {
    if (!gtk_widget_get_mapped(host_widget)) {
      gtk_widget_map(host_widget);
      mapped_by_capture = true;
    }
    allocate_offscreen_tree(host_widget, width_dips, height_dips);
  }

  GtkSnapshot* snapshot = gtk_snapshot_new();
  gtk_widget_snapshot_child(snapshot_parent, host_widget, snapshot);
  GskRenderNode* raw_node = gtk_snapshot_free_to_node(snapshot);

  if (mapped_by_capture && gtk_widget_get_mapped(host_widget)) {
    gtk_widget_unmap(host_widget);
  }
  if (offscreen_win != nullptr) {
    gtk_window_set_child(GTK_WINDOW(offscreen_win), nullptr);
    gtk_widget_set_size_request(host_widget, -1, -1);
    gtk_window_destroy(GTK_WINDOW(offscreen_win));
  }

  cairo_surface_t* surface =
      cairo_image_surface_create(CAIRO_FORMAT_ARGB32, static_cast<int>(px_w), static_cast<int>(px_h));
  if (cairo_surface_status(surface) != CAIRO_STATUS_SUCCESS) {
    if (raw_node != nullptr) gsk_render_node_unref(raw_node);
    cairo_surface_destroy(surface);
    return fail_gtk_capture(out_error, "cairo_image_surface_create failed");
  }

  if (raw_node != nullptr) {
    const float sx = static_cast<float>(px_w) / static_cast<float>(width_dips);
    const float sy = static_cast<float>(px_h) / static_cast<float>(height_dips);
    GskTransform* tr = gsk_transform_scale(nullptr, sx, sy);
    GskRenderNode* scaled_node = gsk_transform_node_new(raw_node, tr);
    gsk_transform_unref(tr);

    bool rendered_via_gsk = false;
    if (GskRenderer* renderer = gsk_cairo_renderer_new(); renderer != nullptr) {
      GError* gerr = nullptr;
      if (gsk_renderer_realize(renderer, nullptr, &gerr)) {
        const graphene_rect_t vp =
            GRAPHENE_RECT_INIT(0.0f, 0.0f, static_cast<float>(px_w), static_cast<float>(px_h));
        if (GdkTexture* tex = gsk_renderer_render_texture(renderer, scaled_node, &vp); tex != nullptr) {
          cairo_surface_flush(surface);
          unsigned char* dst = cairo_image_surface_get_data(surface);
          const int stride = cairo_image_surface_get_stride(surface);
          if (dst != nullptr &&
              gdk_texture_get_width(tex) == static_cast<int>(px_w) &&
              gdk_texture_get_height(tex) == static_cast<int>(px_h) &&
              stride >= static_cast<int>(px_w) * 4) {
            gdk_texture_download(tex, dst, static_cast<gsize>(stride));
            cairo_surface_mark_dirty(surface);
            rendered_via_gsk = true;
          }
          g_object_unref(tex);
        }
        gsk_renderer_unrealize(renderer);
      } else if (gerr != nullptr) {
        g_error_free(gerr);
      }
      g_object_unref(renderer);
    }

    if (!rendered_via_gsk) {
      cairo_t* cr = cairo_create(surface);
      cairo_scale(cr, static_cast<double>(sx), static_cast<double>(sy));
      gsk_render_node_draw(raw_node, cr);
      cairo_destroy(cr);
      cairo_surface_flush(surface);
    }

    gsk_render_node_unref(scaled_node);
    gsk_render_node_unref(raw_node);
  }

  const std::string path_str(out_png_path);
  const cairo_status_t st = cairo_surface_write_to_png(surface, path_str.c_str());
  cairo_surface_destroy(surface);
  if (st != CAIRO_STATUS_SUCCESS) {
    return fail_gtk_capture(out_error,
                            std::string("cairo_surface_write_to_png failed: ") + cairo_status_to_string(st));
  }
  return true;
}

}  // namespace nv::gtk
