// Shared Apple shell splash lifecycle hooks (`NV_MOD_SPLASH`-guarded) used by iOS and macOS shells.
#pragma once

#if defined(NV_MOD_SPLASH) && NV_MOD_SPLASH
#include <nv/splash/apple/host.h>
#endif

namespace nv::os_modules::apple_splash {

inline void attach_splash_window(void* window) noexcept {
#if defined(NV_MOD_SPLASH) && NV_MOD_SPLASH
  nv::splash::apple::attach_window(window);
#else
  (void)window;
#endif
}

inline void notify_splash_first_frame() noexcept {
#if defined(NV_MOD_SPLASH) && NV_MOD_SPLASH
  nv::splash::apple::notify_first_frame();
#endif
}

inline void force_hide_splash() noexcept {
#if defined(NV_MOD_SPLASH) && NV_MOD_SPLASH
  nv::splash::apple::force_hide();
#endif
}

}  // namespace nv::os_modules::apple_splash
