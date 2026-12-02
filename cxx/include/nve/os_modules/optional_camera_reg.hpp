// Shared opt-in (`NVE_ENABLE_CAMERA`) Direct-FFI camera registration wrapper for GTK4 and Qt6
// host bundles. Zero overhead and zero camera headers when `NVE_ENABLE_CAMERA` is disabled.
#pragma once

#include <nve/generated/nve_runtime_abi.generated.h>

#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#if defined(__APPLE__)
#include <apple/NveAppleCameraHost.hpp>
#elif defined(__linux__)
#include <linux/NveLinuxCameraHost.hpp>
#endif
#endif

namespace nve::os_modules {

class OptionalCameraRegistration final {
 public:
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA && defined(__APPLE__)
  [[nodiscard]] NveCameraAppleCore* core() noexcept { return reg_.core(); }
#elif defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA && defined(__linux__)
  [[nodiscard]] NveCameraLinuxCore* core() noexcept { return reg_.core(); }
#else
  [[nodiscard]] void* core() noexcept { return nullptr; }
#endif

  void set_event_sink(NveDirectEventSink sink) noexcept {
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#if defined(__APPLE__)
    reg_.setEventSink(sink);
#elif defined(__linux__)
    reg_.set_event_sink(sink);
#else
    (void)sink;
#endif
#else
    (void)sink;
#endif
  }

  int32_t register_with(NveDirectRegisterOpsFn reg,
                        NveDirectUnregisterOpsFn unreg,
                        NveDirectRegisterWireBridgeFn wire) noexcept {
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#if defined(__APPLE__)
    return reg_.registerWith(reg, unreg, wire);
#elif defined(__linux__)
    return reg_.register_with(reg, unreg, wire);
#else
    (void)reg;
    (void)unreg;
    (void)wire;
    return 0;
#endif
#else
    (void)reg;
    (void)unreg;
    (void)wire;
    return 0;
#endif
  }

  void unregister() noexcept {
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA && (defined(__APPLE__) || defined(__linux__))
    reg_.unregister();
#endif
  }

 private:
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#if defined(__APPLE__)
  nve::camera::apple::AppleCameraRegistration reg_{};
#elif defined(__linux__)
  nve::camera::linux_cam::LinuxCameraRegistration reg_{};
#endif
#endif
};

}  // namespace nve::os_modules
