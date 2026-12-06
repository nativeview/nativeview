#pragma once

// Thin RAII registration helper binding `NvCameraWinCore`'s codegen'd `NvModCameraHostOps`
// directly to `NvRuntimeApi` (zero per-method C++ wrapper methods).
#include <nv/camera/windows/core.h>

#include <nv/camera/CameraHybridSpec.generated.hpp>
#include <nv/generated/nv_runtime_abi.generated.h>

namespace nv::camera::win {

class WinCameraRegistration final {
 public:
  WinCameraRegistration() noexcept : core_(nv_camera_win_core_create()) {}
  ~WinCameraRegistration() {
    unregister();
    if (core_ != nullptr) {
      nv_camera_win_core_destroy(core_);
      core_ = nullptr;
    }
  }

  WinCameraRegistration(const WinCameraRegistration&) = delete;
  WinCameraRegistration& operator=(const WinCameraRegistration&) = delete;

  NvCameraWinCore* core() noexcept { return core_; }

  void set_event_sink(NvDirectEventSink sink) noexcept {
    if (core_ != nullptr) nv_camera_win_core_set_event_sink(core_, sink);
  }

  int32_t register_with(NvDirectRegisterOpsFn reg,
                        NvDirectUnregisterOpsFn unreg,
                        NvDirectRegisterWireBridgeFn wire) noexcept {
    if (core_ == nullptr || reg == nullptr) return NV_MOD_INVALID_ARG;
    const NvModCameraHostOps* ops = nv_camera_win_core_get_ops(core_);
    const int32_t rc = nv_mod_camera_register(reg, ops);
    if (rc < 0) return rc;
    if (wire != nullptr) {
      const int32_t wrc = wire(NV_MOD_CAMERA_SERVICE_ID, NV_MOD_CAMERA_SCHEMA_HASH,
                               &nv::hybrid::CameraHostRegistration::wire_to_direct_camera);
      if (wrc < 0) {
        if (unreg != nullptr) {
          (void)unreg(NV_MOD_CAMERA_SERVICE_ID, NV_MOD_CAMERA_SCHEMA_HASH, ops);
        }
        return wrc;
      }
    }
    unreg_ = unreg;
    registered_ = true;
    return rc;
  }

  void unregister() noexcept {
    set_event_sink(NvDirectEventSink{nullptr, nullptr});
    if (registered_ && unreg_ != nullptr && core_ != nullptr) {
      (void)unreg_(NV_MOD_CAMERA_SERVICE_ID, NV_MOD_CAMERA_SCHEMA_HASH,
                   nv_camera_win_core_get_ops(core_));
    }
    registered_ = false;
    unreg_ = nullptr;
  }

 private:
  NvCameraWinCore* core_{nullptr};
  NvDirectUnregisterOpsFn unreg_{nullptr};
  bool registered_{false};
};

}  // namespace nv::camera::win
