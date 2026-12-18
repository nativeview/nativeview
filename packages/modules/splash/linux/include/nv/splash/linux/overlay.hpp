// Toolkit-neutral part of the Linux splash overlays (GTK4, Qt 6): the overlay configuration, how
// it configures the C core, and the headless overlay used when no toolkit headers are available.
#pragma once

#include <nv/splash/linux/core.h>

#include <cstdint>
#include <string>

namespace nv::splash::linux_host {

struct OverlayConfig {
  uint32_t background_rgba = 0xFFFFFFFFu;
  uint32_t dark_background_rgba = 0x000000FFu;
  uint32_t image_width_dp = NV_DEFAULT_IMAGE_WIDTH_DP;
  bool hold_manual = false;
  std::string image_path;
  std::string dark_image_path;
};

/// Applies `config`'s colors, image width and hold mode to `core` (a null core is ignored).
inline void configure_core(NvSplashLinuxHost* core, const OverlayConfig& config) noexcept {
  if (core == nullptr) return;
  (void)nv_splash_linux_configure(core, config.background_rgba, config.dark_background_rgba,
                                  config.image_width_dp, config.hold_manual ? 1u : 0u);
}

/// Overlay without a toolkit: configures the core, draws nothing, and completes a dismissal at
/// once.
class HeadlessOverlay {
 public:
  HeadlessOverlay(NvSplashLinuxHost* core, const OverlayConfig& config) : core_(core) {
    configure_core(core_, config);
  }

  void sync_geometry() noexcept {}
  void dismiss_immediately() noexcept {
    if (core_ != nullptr) (void)nv_splash_linux_complete_hide(core_);
  }
  [[nodiscard]] bool is_attached() const noexcept { return false; }

 private:
  NvSplashLinuxHost* core_ = nullptr;
};

}  // namespace nv::splash::linux_host
