#pragma once

// Thin RAII registration helper binding `NveCameraAppleCore`'s codegen'd `NveModCameraHostOps`
// directly to `NveRuntimeApi` v8 (zero per-method C++ wrapper methods).
#include "nve_camera_apple_core.h"

#include <nve/camera/CameraHybridSpec.generated.hpp>
#include <nve/generated/nve_runtime_abi.generated.h>

namespace nve::camera::apple {

class AppleCameraRegistration final {
 public:
  AppleCameraRegistration() noexcept : core_(nve_camera_apple_core_create()) {}
  ~AppleCameraRegistration() {
    unregister();
    if (core_ != nullptr) {
      nve_camera_apple_core_destroy(core_);
      core_ = nullptr;
    }
  }

  AppleCameraRegistration(const AppleCameraRegistration&) = delete;
  AppleCameraRegistration& operator=(const AppleCameraRegistration&) = delete;

  NveCameraAppleCore* core() noexcept { return core_; }

  void setEventSink(NveDirectEventSink sink) noexcept {
    if (core_ != nullptr) nve_camera_apple_core_set_event_sink(core_, sink);
  }

  int32_t registerWith(NveDirectRegisterOpsFn reg,
                       NveDirectUnregisterOpsFn unreg,
                       NveDirectRegisterWireBridgeFn wire) noexcept {
    if (core_ == nullptr || reg == nullptr) return NVE_MOD_INVALID_ARG;
    const NveModCameraHostOps* ops = nve_camera_apple_core_host_ops(core_);
    const int32_t rc = nve_mod_camera_register(reg, ops);
    if (rc < 0) return rc;
    if (wire != nullptr) {
      (void)wire(NVE_MOD_CAMERA_SERVICE_ID, NVE_MOD_CAMERA_SCHEMA_HASH,
                 &nve::hybrid::CameraHostRegistration::wire_to_direct_camera);
    }
    unreg_ = unreg;
    registered_ = true;
    return rc;
  }

  void unregister() noexcept {
    setEventSink(NveDirectEventSink{nullptr, nullptr});
    if (registered_ && unreg_ != nullptr && core_ != nullptr) {
      (void)unreg_(NVE_MOD_CAMERA_SERVICE_ID, NVE_MOD_CAMERA_SCHEMA_HASH,
                   nve_camera_apple_core_host_ops(core_));
    }
    registered_ = false;
    unreg_ = nullptr;
  }

 private:
  NveCameraAppleCore* core_{nullptr};
  NveDirectUnregisterOpsFn unreg_{nullptr};
  bool registered_{false};
};

}  // namespace nve::camera::apple
