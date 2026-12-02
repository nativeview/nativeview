#pragma once

// Thin RAII registration helper binding `NveCameraWinCore`'s codegen'd `NveModCameraHostOps`
// directly to `NveRuntimeApi` (zero per-method C++ wrapper methods).
#include <nve_camera_win_core.h>

#include <nve/camera/CameraHybridSpec.generated.hpp>
#include <nve/generated/nve_runtime_abi.generated.h>

namespace nve::camera::win {

class WinCameraRegistration final {
 public:
  WinCameraRegistration() noexcept : core_(nve_camera_win_core_create()) {}
  ~WinCameraRegistration() {
    unregister();
    if (core_ != nullptr) {
      nve_camera_win_core_destroy(core_);
      core_ = nullptr;
    }
  }

  WinCameraRegistration(const WinCameraRegistration&) = delete;
  WinCameraRegistration& operator=(const WinCameraRegistration&) = delete;

  NveCameraWinCore* core() noexcept { return core_; }

  void set_event_sink(NveDirectEventSink sink) noexcept {
    if (core_ != nullptr) nve_camera_win_core_set_event_sink(core_, sink);
  }

  int32_t register_with(NveDirectRegisterOpsFn reg,
                        NveDirectUnregisterOpsFn unreg,
                        NveDirectRegisterWireBridgeFn wire) noexcept {
    if (core_ == nullptr || reg == nullptr) return NVE_MOD_INVALID_ARG;
    const NveModCameraHostOps* ops = nve_camera_win_core_get_ops(core_);
    const int32_t rc = nve_mod_camera_register(reg, ops);
    if (rc < 0) return rc;
    if (wire != nullptr) {
      const int32_t wrc = wire(NVE_MOD_CAMERA_SERVICE_ID, NVE_MOD_CAMERA_SCHEMA_HASH,
                               &nve::hybrid::CameraHostRegistration::wire_to_direct_camera);
      if (wrc < 0) {
        if (unreg != nullptr) {
          (void)unreg(NVE_MOD_CAMERA_SERVICE_ID, NVE_MOD_CAMERA_SCHEMA_HASH, ops);
        }
        return wrc;
      }
    }
    unreg_ = unreg;
    registered_ = true;
    return rc;
  }

  void unregister() noexcept {
    set_event_sink(NveDirectEventSink{nullptr, nullptr});
    if (registered_ && unreg_ != nullptr && core_ != nullptr) {
      (void)unreg_(NVE_MOD_CAMERA_SERVICE_ID, NVE_MOD_CAMERA_SCHEMA_HASH,
                   nve_camera_win_core_get_ops(core_));
    }
    registered_ = false;
    unreg_ = nullptr;
  }

 private:
  NveCameraWinCore* core_{nullptr};
  NveDirectUnregisterOpsFn unreg_{nullptr};
  bool registered_{false};
};

}  // namespace nve::camera::win
