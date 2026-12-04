#pragma once

// Thin RAII registration helper binding `NvCameraLinuxCore`'s codegen'd `NvModCameraHostOps`
// directly to `NvRuntimeApi` v8 (zero per-method C++ wrapper methods, shared by GTK and Qt hosts).
#include "include/nv_camera_linux_core.h"

#include <nv/camera/CameraHybridSpec.generated.hpp>
#include <nv/generated/nv_runtime_abi.generated.h>

namespace nv::camera::linux_cam {

class LinuxCameraRegistration final {
 public:
  LinuxCameraRegistration() noexcept : core_(nv_camera_linux_core_create()) {}
  ~LinuxCameraRegistration() {
    unregister();
    nv_camera_linux_core_destroy(core_);
    core_ = nullptr;
  }

  LinuxCameraRegistration(const LinuxCameraRegistration&) = delete;
  LinuxCameraRegistration& operator=(const LinuxCameraRegistration&) = delete;

  [[nodiscard]] NvCameraLinuxCore* core() noexcept { return core_; }

  void set_event_sink(NvDirectEventSink sink) noexcept {
    nv_camera_linux_core_set_event_sink(core_, sink);
  }

  int32_t register_with(NvDirectRegisterOpsFn reg,
                        NvDirectUnregisterOpsFn unreg,
                        NvDirectRegisterWireBridgeFn wire) noexcept {
    if (registered_) unregister();
    const NvModCameraHostOps* ops = nv_camera_linux_core_get_ops(core_);
    const int32_t rc = nv_mod_camera_register(reg, ops);
    if (rc < 0) return rc;
    unreg_ = unreg;
    registered_ = true;
    if (wire != nullptr) {
      (void)wire(NV_MOD_CAMERA_SERVICE_ID, NV_MOD_CAMERA_SCHEMA_HASH,
                 &nv::hybrid::CameraHostRegistration::wire_to_direct_camera);
    }
    return rc;
  }

  void unregister() noexcept {
    nv_camera_linux_core_set_event_sink(core_, NvDirectEventSink{nullptr, nullptr});
    if (registered_) {
      (void)nv_mod_camera_unregister(unreg_, nv_camera_linux_core_get_ops(core_));
      registered_ = false;
      unreg_ = nullptr;
    }
  }

 private:
  NvCameraLinuxCore* core_{nullptr};
  NvDirectUnregisterOpsFn unreg_{nullptr};
  bool registered_{false};
};

}  // namespace nv::camera::linux_cam
