// `nv.video_player` Windows standalone `NvVideo` view and `WinNativeViewComponent` Scene Adapter.
#pragma once

#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/windows/host.hpp>
#include <nv/windows/component.hpp>

#include <cstdint>
#include <memory>

namespace nv::video_windows {

/// Standalone Win32 video player binding a caller-owned child `HWND` (`void*`) to a
/// `WinVideoRegistry` session without a `WinNativeViewComponent` or `SceneReader`.
class NvVideo final {
 public:
  explicit NvVideo(void* host_hwnd, std::shared_ptr<WinVideoRegistry> registry = nullptr);
  ~NvVideo();

  NvVideo(const NvVideo&) = delete;
  NvVideo& operator=(const NvVideo&) = delete;

  [[nodiscard]] void* hwnd() const noexcept { return hwnd_; }
  [[nodiscard]] uint32_t session_id() const noexcept { return session_id_; }

  bool attach(uint32_t session_id, uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN) noexcept;
  void update(uint32_t fit) noexcept;
  void detach() noexcept;

 private:
  std::shared_ptr<WinVideoRegistry> registry_;
  void* hwnd_ = nullptr;
  uint32_t session_id_ = 0;
};

/// Creates the `nv.video_player` Windows Scene Adapter component plugin (binds to
/// `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_video_component(
    std::shared_ptr<WinVideoRegistry> registry = nullptr);

}  // namespace nv::video_windows
