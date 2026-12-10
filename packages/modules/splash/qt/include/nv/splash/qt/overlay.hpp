// Qt 6 overlay widget adapter driving `NvSplashLinuxHost` (`QT_NO_KEYWORDS` & `AUTOMOC OFF` clean).
// Marshals all Qt mutations onto the Qt GUI thread via `QMetaObject::invokeMethod(..., Qt::QueuedConnection)`
// guarded by `QPointer`, and pushes layout geometry into the C core so `metrics()` never calls Qt off-thread.
#pragma once

#include <nv/splash/linux/core.h>

#include <cstdint>
#include <string>

#if defined(NV_HAVE_QT6) && NV_HAVE_QT6
#include <QPointer>
#include <QWidget>
#elif !defined(NV_HAVE_QT6) && defined(__has_include)
#if __has_include(<QWidget>)
#define NV_HAVE_QT6 1
#include <QPointer>
#include <QWidget>
#else
#define NV_HAVE_QT6 0
#endif
#else
#define NV_HAVE_QT6 0
#endif

namespace nv::splash::qt_host {

struct QtSplashConfig {
  uint32_t background_rgba = 0xFFFFFFFFu;
  uint32_t dark_background_rgba = 0x000000FFu;
  uint32_t image_width_dp = NV_DEFAULT_IMAGE_WIDTH_DP;
  bool hold_manual = false;
  std::string image_path;
  std::string dark_image_path;
};

#if NV_HAVE_QT6

/// Full-bleed Qt 6 splash overlay widget over a parent `QWidget`, using `QPropertyAnimation`
/// (opacity) and `QVariantAnimation` (scale) driven through `NvSplashLinuxHost` on the GUI thread.
class QtSplashOverlay final {
 public:
  QtSplashOverlay(NvSplashLinuxHost* core, QWidget* parent, const QtSplashConfig& config);
  ~QtSplashOverlay();

  QtSplashOverlay(const QtSplashOverlay&) = delete;
  QtSplashOverlay& operator=(const QtSplashOverlay&) = delete;

  void sync_geometry() noexcept;
  void dismiss_immediately() noexcept;
  [[nodiscard]] bool is_attached() const noexcept { return !overlay_widget_.isNull(); }

 private:
  class SurfaceWidget;

  static void on_hide_start_cb(
      void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000);
  static void on_hide_complete_cb(void* user_data);

  NvSplashLinuxHost* core_ = nullptr;
  QPointer<QWidget> parent_;
  QPointer<SurfaceWidget> overlay_widget_;
  QtSplashConfig config_{};
};

#else

/// Stub declaration when Qt 6 headers are unavailable at compile time.
class QtSplashOverlay final {
 public:
  QtSplashOverlay(NvSplashLinuxHost* core, void* /*parent*/, const QtSplashConfig& config)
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
  ~QtSplashOverlay() = default;

  void sync_geometry() noexcept {}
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

}  // namespace nv::splash::qt_host
