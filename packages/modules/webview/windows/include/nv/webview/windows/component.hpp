// `nv.web_view` Windows standalone `NvWebView` view and `WinNativeViewComponent` Scene Adapter.
#pragma once

#include <nv/webview/windows/host.hpp>
#include <nv/windows/component.hpp>

#include <cstdint>
#include <memory>

namespace nv::webview_windows {

/// Standalone Win32 WebView2 container binding a caller-owned child `HWND` (`void*`) to a
/// `WinWebViewRegistry` session without a `WinNativeViewComponent` or `SceneReader`.
class NvWebView final {
 public:
  explicit NvWebView(void* host_hwnd, std::shared_ptr<WinWebViewRegistry> registry = nullptr);
  ~NvWebView();

  NvWebView(const NvWebView&) = delete;
  NvWebView& operator=(const NvWebView&) = delete;

  [[nodiscard]] void* hwnd() const noexcept { return hwnd_; }
  [[nodiscard]] uint32_t session_id() const noexcept { return session_id_; }

  bool attach(uint32_t session_id, int width, int height, bool visible = true) noexcept;
  void update_bounds(int width, int height, bool visible = true) noexcept;
  void detach() noexcept;

 private:
  std::shared_ptr<WinWebViewRegistry> registry_;
  void* hwnd_ = nullptr;
  uint32_t session_id_ = 0;
};

/// Creates the `nv.web_view` Windows Scene Adapter component plugin (binds to `shared_registry()`
/// when null).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_webview_component(
    std::shared_ptr<WinWebViewRegistry> registry = nullptr);

}  // namespace nv::webview_windows
