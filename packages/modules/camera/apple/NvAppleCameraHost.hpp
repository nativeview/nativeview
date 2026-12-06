#pragma once

// Thin RAII registration helper binding `NativeViewCameraAppleCore`'s codegen'd `NvModCameraHostOps`
// directly to `NvRuntimeApi` v8 (zero per-method C++ wrapper methods).
#include "nv/camera/apple/core.h"

#include <nv/camera/CameraHybridSpec.generated.hpp>
#include <nv/generated/nv_runtime_abi.generated.h>

namespace nv::camera::apple {

class AppleCameraRegistration final {
 public:
  AppleCameraRegistration() noexcept : core_(nv_camera_apple_core_create()) {}
  ~AppleCameraRegistration() {
    unregister();
    if (core_ != nullptr) {
      nv_camera_apple_core_destroy(core_);
      core_ = nullptr;
    }
  }

  AppleCameraRegistration(const AppleCameraRegistration&) = delete;
  AppleCameraRegistration& operator=(const AppleCameraRegistration&) = delete;

  NativeViewCameraAppleCore* core() noexcept { return core_; }

  void setEventSink(NvDirectEventSink sink) noexcept {
    if (core_ != nullptr) nv_camera_apple_core_set_event_sink(core_, sink);
  }

  int32_t registerWith(NvDirectRegisterOpsFn reg,
                       NvDirectUnregisterOpsFn unreg,
                       NvDirectRegisterWireBridgeFn wire) noexcept {
    if (core_ == nullptr || reg == nullptr) return NV_MOD_INVALID_ARG;
    const NvModCameraHostOps* ops = nv_camera_apple_core_host_ops(core_);
    const int32_t rc = nv_mod_camera_register(reg, ops);
    if (rc < 0) return rc;
    if (wire != nullptr) {
      (void)wire(NV_MOD_CAMERA_SERVICE_ID, NV_MOD_CAMERA_SCHEMA_HASH,
                 &nv::hybrid::CameraHostRegistration::wire_to_direct_camera);
    }
    unreg_ = unreg;
    registered_ = true;
    return rc;
  }

  void unregister() noexcept {
    setEventSink(NvDirectEventSink{nullptr, nullptr});
    if (registered_ && unreg_ != nullptr && core_ != nullptr) {
      (void)unreg_(NV_MOD_CAMERA_SERVICE_ID, NV_MOD_CAMERA_SCHEMA_HASH,
                   nv_camera_apple_core_host_ops(core_));
    }
    registered_ = false;
    unreg_ = nullptr;
  }

 private:
  NativeViewCameraAppleCore* core_{nullptr};
  NvDirectUnregisterOpsFn unreg_{nullptr};
  bool registered_{false};
};

}  // namespace nv::camera::apple
