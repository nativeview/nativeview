#pragma once

#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/host_helpers.hpp>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>

struct NvShareAppleHost;

namespace nv::share::apple {

/// Apple (macOS `NSSharingServicePicker` / iOS `UIActivityViewController`) Direct-FFI Share host
/// leaf, delegating OS presentation to the canonical `NativeViewShareAppleCore` ObjC core.
class AppleShareHost final : public nv::hybrid::HybridShareHost {
 public:
  AppleShareHost();
  ~AppleShareHost() override;

  AppleShareHost(const AppleShareHost&) = delete;
  AppleShareHost& operator=(const AppleShareHost&) = delete;

  bool canShare(NvSurfaceToken surface) override;
  void share(NvSurfaceToken surface,
             uint64_t request_id,
             const nv::hybrid::SharePayload& payload,
             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvShareAppleHost* ensure_raw() noexcept;
  std::shared_ptr<nv::share_detail::ShareCancelTracker> ensure_cancel_tracker();

  std::mutex mu_;
  std::atomic<NvShareAppleHost*> raw_{nullptr};
  bool destroyed_ = false;
  std::shared_ptr<nv::share_detail::ShareCancelTracker> cancel_tracker_;
};

}  // namespace nv::share::apple
