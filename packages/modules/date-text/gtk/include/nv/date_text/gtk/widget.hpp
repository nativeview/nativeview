// Standalone GTK4 `DateTextWidget` backed by `nv::date_text_gtk::render_date_text_to_cairo` (zero `NvGtkHost` required).
#pragma once

#include <gtk/gtk.h>
#include <nv/date_text/paint_state.hpp>

#include <cstdint>
#include <optional>

namespace nv::date_text_gtk {

/// Standalone GTK4 widget rendering live countdowns, timers, relative durations, and UTC dates/times
/// via `GtkDrawingArea` + Cairo/Pango with automatic 1 Hz ticking for time-varying modes.
class DateTextWidget {
 public:
  DateTextWidget();
  ~DateTextWidget();

  DateTextWidget(const DateTextWidget&) = delete;
  DateTextWidget& operator=(const DateTextWidget&) = delete;

  /// Underlying `GtkWidget*` (`GtkDrawingArea`) to pack into any GTK4 container.
  [[nodiscard]] GtkWidget* widget() const noexcept { return area_; }

  /// Updates all date-text properties and queues a redraw if changed.
  void set_entry(const date_text::DateTextEntry& entry);

  /// Pins evaluation time to `epoch_s` (or `std::nullopt` to track the live wall clock).
  void set_fixed_now_epoch_s(std::optional<int64_t> epoch_s);

  /// Returns the current date-text entry.
  [[nodiscard]] const date_text::DateTextEntry& entry() const noexcept { return entry_; }

 private:
  void sync_timer();
  void stop_timer() noexcept;
  static void on_draw(GtkDrawingArea* area, cairo_t* cr, int width, int height, gpointer data);
  static gboolean on_tick(gpointer data);
  static void on_destroy(GtkWidget* widget, gpointer data);

  GtkWidget* area_ = nullptr;
  gulong destroy_handler_ = 0u;
  guint tick_source_ = 0u;
  date_text::DateTextEntry entry_{};
  std::optional<int64_t> fixed_now_epoch_s_;
};

}  // namespace nv::date_text_gtk
