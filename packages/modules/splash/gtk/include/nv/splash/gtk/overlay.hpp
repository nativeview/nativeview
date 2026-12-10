// GTK4 `GtkOverlay` / `GtkBox` splash screen adapter driving `NvSplashLinuxHost`.
#pragma once

#include <nv/splash/linux/core.h>

#include <cstdint>
#include <string>

#if defined(NV_HAVE_GTK4) && NV_HAVE_GTK4
#include <gtk/gtk.h>
#elif !defined(NV_HAVE_GTK4) && defined(__has_include)
#if __has_include(<gtk/gtk.h>)
#define NV_HAVE_GTK4 1
#include <gtk/gtk.h>
#else
#define NV_HAVE_GTK4 0
#endif
#else
#define NV_HAVE_GTK4 0
#endif

namespace nv::splash::gtk_host {

struct GtkSplashConfig {
  uint32_t background_rgba = 0xFFFFFFFFu;
  uint32_t dark_background_rgba = 0x000000FFu;
  uint32_t image_width_dp = NV_DEFAULT_IMAGE_WIDTH_DP;
  bool hold_manual = false;
  std::string image_path;
  std::string dark_image_path;
};

#if NV_HAVE_GTK4

/// Attaches a full-bleed GTK4 splash layer (`GtkBox` + centered `GtkPicture`) onto a host
/// `GtkOverlay`, drives `Fade` / `ScaleFade` via `gtk_widget_add_tick_callback`, respects
/// `gtk-enable-animations`, and reports live `gtk_widget_compute_bounds` icon metrics.
class GtkSplashOverlay final {
 public:
  GtkSplashOverlay(NvSplashLinuxHost* core, GtkOverlay* overlay, const GtkSplashConfig& config);
  ~GtkSplashOverlay();

  GtkSplashOverlay(const GtkSplashOverlay&) = delete;
  GtkSplashOverlay& operator=(const GtkSplashOverlay&) = delete;

  void dismiss_immediately() noexcept;
  [[nodiscard]] bool is_attached() const noexcept { return attached_; }

 private:
  static void on_hide_start_cb(
      void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
  static void on_hide_complete_cb(void* user_data);
  static int on_query_metrics_cb(void* user_data, NvSplashMetricsData* out_metrics);
  static gboolean on_tick_cb(GtkWidget* widget, GdkFrameClock* clock, gpointer user_data);

  void start_animation(uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
  void apply_sample(const NvSplashExitSample& sample);
  void detach_widgets() noexcept;
  void update_reduced_motion() noexcept;
  void apply_css(double scale);

  NvSplashLinuxHost* core_ = nullptr;
  GtkOverlay* overlay_ = nullptr;
  GtkWidget* container_ = nullptr;
  GtkWidget* icon_widget_ = nullptr;
  GtkCssProvider* css_provider_ = nullptr;
  GtkSplashConfig config_{};
  guint tick_id_ = 0u;
  bool attached_ = false;
  bool dark_mode_ = false;
};

#else

/// Stub declaration when GTK4 headers are unavailable at compile time.
class GtkSplashOverlay final {
 public:
  GtkSplashOverlay(NvSplashLinuxHost* core, void* /*overlay*/, const GtkSplashConfig& config)
      : core_(core) {
    if (core_ != nullptr) {
      (void)nv_splash_linux_configure(
          core_,
          config.background_rgba,
          config.dark_background_rgba,
          config.image_width_dp,
          config.hold_manual ? 1u : 0u);
    }
  }
  ~GtkSplashOverlay() = default;

  void dismiss_immediately() noexcept {
    if (core_ != nullptr) {
      (void)nv_splash_linux_complete_hide(core_);
    }
  }
  [[nodiscard]] bool is_attached() const noexcept { return false; }

 private:
  NvSplashLinuxHost* core_ = nullptr;
};

#endif

}  // namespace nv::splash::gtk_host
