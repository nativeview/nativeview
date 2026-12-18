// GTK4 `GtkOverlay` / `GtkBox` splash screen adapter driving `NvSplashLinuxHost`.
// Marshals all GTK mutations onto the GTK main thread via `g_idle_add_full` with a
// shared alive-guarded state and pushes layout geometry into the C core so `metrics()`
// never touches GTK widgets off-thread.
#pragma once

#include <nv/splash/linux/overlay.hpp>

#include <cstdint>
#include <memory>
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

using linux_host::OverlayConfig;

#if NV_HAVE_GTK4

/// Attaches a full-bleed GTK4 splash layer (`GtkBox` + centered `GtkPicture`) onto a host
/// `GtkOverlay`, drives `Fade` / `ScaleFade` via `gtk_widget_add_tick_callback`, respects
/// `gtk-enable-animations`, and pushes `gtk_widget_compute_bounds` metrics on the GTK main thread.
class GtkSplashOverlay final {
 public:
  GtkSplashOverlay(NvSplashLinuxHost* core, GtkOverlay* overlay, const OverlayConfig& config);
  ~GtkSplashOverlay();

  GtkSplashOverlay(const GtkSplashOverlay&) = delete;
  GtkSplashOverlay& operator=(const GtkSplashOverlay&) = delete;

  /// Samples current `GtkOverlay` + icon bounds on the GTK main thread and pushes them into `core`.
  void sync_geometry() noexcept;
  void dismiss_immediately() noexcept;
  [[nodiscard]] bool is_attached() const noexcept;

  /// Opaque state shared with the GTK main-loop callbacks (defined in `overlay.cpp`).
  struct SharedState;

 private:

  static void on_hide_start_cb(
      void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
  static void on_hide_complete_cb(void* user_data);
  static gboolean on_idle_hide_start(gpointer data);
  static gboolean on_idle_hide_complete(gpointer data);
  static gboolean on_idle_sync_geometry(gpointer data);
  static gboolean on_tick_cb(GtkWidget* widget, GdkFrameClock* clock, gpointer user_data);

  std::shared_ptr<SharedState> state_;
};

#else

/// Headless stand-in when GTK4 headers are unavailable at compile time.
class GtkSplashOverlay final : public linux_host::HeadlessOverlay {
 public:
  GtkSplashOverlay(NvSplashLinuxHost* core, void* /*parent*/, const OverlayConfig& config)
      : HeadlessOverlay(core, config) {}
};

#endif

}  // namespace nv::splash::gtk_host
