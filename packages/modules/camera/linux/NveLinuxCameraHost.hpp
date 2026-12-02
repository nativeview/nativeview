#pragma once

// Thin RAII registration helper binding `NveCameraLinuxCore`'s codegen'd `NveModCameraHostOps`
// directly to `NveRuntimeApi` v8 (zero per-method C++ wrapper methods, shared by GTK and Qt hosts).
#include "include/nve_camera_linux_core.h"

#include <nve/camera/CameraHybridSpec.generated.hpp>
#include <nve/generated/nve_runtime_abi.generated.h>

namespace nve::camera::linux_cam {

class LinuxCameraRegistration final {
 public:
  LinuxCameraRegistration() noexcept : core_(nve_camera_linux_core_create()) {}
  ~LinuxCameraRegistration() {
    unregister();
    nve_camera_linux_core_destroy(core_);
    core_ = nullptr;
  }

  LinuxCameraRegistration(const LinuxCameraRegistration&) = delete;
  LinuxCameraRegistration& operator=(const LinuxCameraRegistration&) = delete;

  [[nodiscard]] NveCameraLinuxCore* core() noexcept { return core_; }

  void set_event_sink(NveDirectEventSink sink) noexcept {
    nve_camera_linux_core_set_event_sink(core_, sink);
  }

  int32_t register_with(NveDirectRegisterOpsFn reg,
                        NveDirectUnregisterOpsFn unreg,
                        NveDirectRegisterWireBridgeFn wire) noexcept {
    if (registered_) unregister();
    const NveModCameraHostOps* ops = nve_camera_linux_core_get_ops(core_);
    const int32_t rc = nve_mod_camera_register(reg, ops);
    if (rc < 0) return rc;
    unreg_ = unreg;
    registered_ = true;
    if (wire != nullptr) {
      (void)wire(NVE_MOD_CAMERA_SERVICE_ID, NVE_MOD_CAMERA_SCHEMA_HASH,
                 &nve::hybrid::CameraHostRegistration::wire_to_direct_camera);
    }
    return rc;
  }

  void unregister() noexcept {
    nve_camera_linux_core_set_event_sink(core_, NveDirectEventSink{nullptr, nullptr});
    if (registered_) {
      (void)nve_mod_camera_unregister(unreg_, nve_camera_linux_core_get_ops(core_));
      registered_ = false;
      unreg_ = nullptr;
    }
  }

 private:
  NveCameraLinuxCore* core_{nullptr};
  NveDirectUnregisterOpsFn unreg_{nullptr};
  bool registered_{false};
};

}  // namespace nve::camera::linux_cam
