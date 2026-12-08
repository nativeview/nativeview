#pragma once

#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/host_helpers.hpp>

#include <cstdint>
#include <functional>

struct NvShareWinHost;

namespace nv::share::windows {

/// Windows (`IDataTransferManagerInterop::ShowShareUIForWindow` + `ShellExecuteW` fallback)
/// Direct-FFI Share host leaf, delegating to the canonical `windows/core.c` pure-C11 core.
class WindowsShareHost final : public nv::hybrid::HybridShareHost {
 public:
  WindowsShareHost();
  ~WindowsShareHost() override;

  WindowsShareHost(const WindowsShareHost&) = delete;
  WindowsShareHost& operator=(const WindowsShareHost&) = delete;

  bool canShare(NvSurfaceToken surface) override;
  void share(NvSurfaceToken surface,
             uint64_t request_id,
             const nv::hybrid::SharePayload& payload,
             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvShareWinHost* raw_ = nullptr;
  nv::share_detail::ShareCancelTracker cancel_tracker_;
};

}  // namespace nv::share::windows
