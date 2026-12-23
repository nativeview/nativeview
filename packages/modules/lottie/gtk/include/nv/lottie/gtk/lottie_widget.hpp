// Standalone GTK4 Lottie widget (`nv::lottie_gtk::LottieWidget`) and shared Cairo command
// replay helper backed by `nv::lottie_cxx::LottiePlayer` with 0 Hz idle tick management.
#pragma once

#include <nv/lottie/player.hpp>

#include <cairo.h>
#include <gtk/gtk.h>

#include <cstdint>
#include <span>

namespace nv::lottie_gtk {

[[nodiscard]] bool paint_lottie_cairo(cairo_t* cr, const lottie_cxx::LottiePlayer& player,
                                      float x, float y, float width, float height) noexcept;

class LottieWidget final {
 public:
  LottieWidget();
  ~LottieWidget();

  LottieWidget(const LottieWidget&) = delete;
  LottieWidget& operator=(const LottieWidget&) = delete;
  LottieWidget(LottieWidget&&) = delete;
  LottieWidget& operator=(LottieWidget&&) = delete;

  [[nodiscard]] GtkWidget* widget() const noexcept { return area_; }
  [[nodiscard]] lottie_cxx::LottiePlayer& player() noexcept { return player_; }
  [[nodiscard]] const lottie_cxx::LottiePlayer& player() const noexcept { return player_; }

  bool set_asset(std::span<const uint8_t> bytes);
  void set_props(const lottie_cxx::LottieProps& props);
  void set_on_complete(lottie_cxx::LottiePlayer::CompleteCallback cb);
  void sync_tick() noexcept;

 private:
  static void on_draw(GtkDrawingArea* area, cairo_t* cr, int width, int height, gpointer data);
  static gboolean on_tick(GtkWidget* widget, GdkFrameClock* clock, gpointer data);
  static void on_destroy(GtkWidget* widget, gpointer data);
  void stop_tick() noexcept;

  lottie_cxx::LottiePlayer player_{};
  GtkWidget* area_ = nullptr;
  guint tick_id_ = 0u;
  gulong destroy_handler_ = 0u;
};

}  // namespace nv::lottie_gtk
