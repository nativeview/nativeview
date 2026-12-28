// GTK4 `GtkEntry` / `GtkTextView` caret & selection bounding-rect measurement in host-surface
// logical coordinates for `TextInputEvent::SelectionRect`.
#pragma once

#include <nv/text_input/offsets.hpp>
#include <nv/text_input/rect.hpp>

#include <gtk/gtk.h>

#include <algorithm>
#include <cmath>
#include <limits>
#include <optional>
#include <string_view>

namespace nv::text_input_gtk {

/// Measures UTF-8 byte range `[lo_u8, hi_u8]` on `widget` (`GtkEntry` or `GtkTextView`) into
/// surface logical coordinates relative to `root_widget`.
[[nodiscard]] inline std::optional<nv::text_input::TextSelectionRect> measure_gtk_selection_rect(
    GtkWidget* widget, GtkWidget* root_widget, bool multiline, std::string_view displayed, uint32_t lo_u8,
    uint32_t hi_u8, bool composing, uint32_t query_gen) {
  if (widget == nullptr || root_widget == nullptr || !gtk_widget_get_mapped(widget)) return std::nullopt;
  graphene_rect_t bounds{};
  if (!gtk_widget_compute_bounds(widget, root_widget, &bounds)) return std::nullopt;
  const float fx = bounds.origin.x;
  const float fy = bounds.origin.y;
  const float fw = std::max(0.0f, bounds.size.width);
  const float fh = std::max(0.0f, bounds.size.height);
  const bool rtl = gtk_widget_get_direction(widget) == GTK_TEXT_DIR_RTL;
  const bool is_range = lo_u8 < hi_u8;
  const size_t lo_ch = nv::text_input::utf8_byte_to_char_index(displayed, lo_u8);
  const size_t hi_ch = nv::text_input::utf8_byte_to_char_index(displayed, hi_u8);

  if (multiline) {
    GtkTextView* tv = GTK_TEXT_VIEW(widget);
    GtkTextBuffer* buf = gtk_text_view_get_buffer(tv);
    GtkTextIter it0{}, it1{};
    gtk_text_buffer_get_iter_at_offset(buf, &it0, static_cast<int>(lo_ch));
    gtk_text_buffer_get_iter_at_offset(buf, &it1, static_cast<int>(hi_ch));
    const auto to_surface = [&](const GdkRectangle& loc, bool caret_min_w) {
      int wx = 0, wy = 0;
      gtk_text_view_buffer_to_window_coords(tv, GTK_TEXT_WINDOW_WIDGET, loc.x, loc.y, &wx, &wy);
      const float x0 = fx + static_cast<float>(wx);
      const float y0 = fy + static_cast<float>(wy);
      const float w = caret_min_w ? std::max(2.0f, static_cast<float>(loc.width))
                                  : std::max(0.0f, static_cast<float>(loc.width));
      return std::array<float, 4>{x0, y0, x0 + w, y0 + std::max(1.0f, static_cast<float>(loc.height))};
    };
    if (!is_range) {
      // Use insertion-cursor geometry rather than `get_iter_location` (which returns a glyph box).
      GdkRectangle strong{}, weak{};
      gtk_text_view_get_cursor_locations(tv, &it0, &strong, &weak);
      const auto c0 = to_surface(strong, true);
      return nv::text_input::finalize_selection_rect(c0[0], c0[1], c0[2] - c0[0], c0[3] - c0[1], fx, fy, fw, fh,
                                                     false, rtl, composing, query_gen);
    }
    // Union exclusive-end visual glyph boxes across `[it0, it1)` per display line (BiDi-aware,
    // never including the first unselected character at `it1`).
    float min_x = std::numeric_limits<float>::infinity(), min_y = std::numeric_limits<float>::infinity();
    float max_x = -std::numeric_limits<float>::infinity(), max_y = -std::numeric_limits<float>::infinity();
    const auto include_glyph = [&](const GtkTextIter& ch) {
      GdkRectangle loc{};
      gtk_text_view_get_iter_location(tv, &ch, &loc);
      const auto b = to_surface(loc, false);
      min_x = std::min(min_x, b[0]);
      max_x = std::max(max_x, b[2]);
      min_y = std::min(min_y, b[1]);
      max_y = std::max(max_y, b[3]);
    };
    GtkTextIter cur = it0;
    int budget = 512;
    for (int line_guard = 0; line_guard < 1024 && gtk_text_iter_compare(&cur, &it1) < 0; ++line_guard) {
      GtkTextIter seg_end = cur;
      gtk_text_view_forward_display_line_end(tv, &seg_end);
      if (gtk_text_iter_compare(&seg_end, &it1) > 0) seg_end = it1;
      if (gtk_text_iter_compare(&cur, &seg_end) < 0) {
        GtkTextIter ch = cur;
        if (budget > 0) {
          while (budget > 0 && gtk_text_iter_compare(&ch, &seg_end) < 0) {
            include_glyph(ch);
            --budget;
            if (!gtk_text_iter_forward_cursor_position(&ch)) break;
          }
        }
        if (gtk_text_iter_compare(&ch, &seg_end) < 0) {
          include_glyph(cur);
          GtkTextIter last = seg_end;
          if (gtk_text_iter_backward_char(&last) && gtk_text_iter_compare(&last, &cur) >= 0) include_glyph(last);
        }
      }
      if (gtk_text_iter_compare(&seg_end, &it1) >= 0) break;
      if (!gtk_text_view_forward_display_line(tv, &cur)) break;
    }
    if (!std::isfinite(min_x)) {
      GdkRectangle strong{}, weak{};
      gtk_text_view_get_cursor_locations(tv, &it0, &strong, &weak);
      const auto c0 = to_surface(strong, true);
      min_x = c0[0]; min_y = c0[1]; max_x = c0[2]; max_y = c0[3];
    }
    return nv::text_input::finalize_selection_rect(min_x, min_y, max_x - min_x, max_y - min_y, fx, fy, fw, fh, true,
                                                   rtl, composing, query_gen);
  }

  // Single-line `GtkEntry`: query public GTK4 `gtk_text_compute_cursor_extents` on the delegate
  // `GtkText` and map delegate coordinates directly into host-root surface space.
  GtkEditable* del = gtk_editable_get_delegate(GTK_EDITABLE(widget));
  if (del == nullptr || !GTK_IS_TEXT(del)) {
    return nv::text_input::finalize_selection_rect(fx, fy, 2.0f, fh, fx, fy, fw, fh, is_range, rtl, composing,
                                                   query_gen);
  }
  graphene_rect_t del_bounds{};
  const bool have_del = gtk_widget_compute_bounds(GTK_WIDGET(del), root_widget, &del_bounds);
  const float ox = have_del ? del_bounds.origin.x : fx;
  const float oy = have_del ? del_bounds.origin.y : fy;
  graphene_rect_t strong0{}, weak0{};
  gtk_text_compute_cursor_extents(GTK_TEXT(del), static_cast<gsize>(lo_ch), &strong0, &weak0);
  float rx0 = ox + strong0.origin.x;
  float ry0 = oy + strong0.origin.y;
  float rx1 = rx0 + std::max(2.0f, strong0.size.width);
  float ry1 = ry0 + std::max(1.0f, strong0.size.height);
  if (is_range) {
    graphene_rect_t strong1{}, weak1{};
    gtk_text_compute_cursor_extents(GTK_TEXT(del), static_cast<gsize>(hi_ch), &strong1, &weak1);
    const float ex0 = ox + strong1.origin.x;
    const float ey0 = oy + strong1.origin.y;
    const float ey1 = ey0 + std::max(1.0f, strong1.size.height);
    rx0 = std::min(rx0, ex0);
    rx1 = std::max(rx1, ex0);
    ry0 = std::min(ry0, ey0);
    ry1 = std::max(ry1, ey1);
  }
  return nv::text_input::finalize_selection_rect(rx0, ry0, rx1 - rx0, ry1 - ry0, fx, fy, fw, fh, is_range, rtl,
                                                 composing, query_gen);
}

}  // namespace nv::text_input_gtk
