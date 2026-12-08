// Windows Direct-FFI WebView host leaf (`0x001B`, `surface_scoped = true`) backed by dynamic
// `WebView2Loader.dll` + self-contained `ICoreWebView2` COM vtables (zero WebView2 SDK header
// dependency; compiles cleanly under MinGW-w64 GCC 16 `-Wall -Wextra -Werror`, MSVC, and
// portably on macOS/Linux with honest `supported = false`).
#pragma once

#include <nv/webview/WebviewHybridSpec.generated.hpp>

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace nv::webview_windows {

class WinWebViewRegistry;

[[nodiscard]] std::shared_ptr<WinWebViewRegistry> shared_registry();
[[nodiscard]] std::shared_ptr<WinWebViewRegistry> create_isolated_registry();

/// Attaches a session's WebView2 controller to child `host_hwnd` (opaque `HWND` as `void*`).
bool attach_session_hwnd(const std::shared_ptr<WinWebViewRegistry>& registry, uint32_t session_id,
                         void* host_hwnd, int width, int height, bool visible) noexcept;

/// Updates the mounted WebView2 controller bounds and visibility.
void update_session_bounds(const std::shared_ptr<WinWebViewRegistry>& registry, uint32_t session_id,
                           int width, int height, bool visible) noexcept;

/// Detaches a session from `host_hwnd` without closing the session.
void detach_session_hwnd(const std::shared_ptr<WinWebViewRegistry>& registry, uint32_t session_id,
                         void* host_hwnd) noexcept;

[[nodiscard]] size_t registry_session_count(
    const std::shared_ptr<WinWebViewRegistry>& registry) noexcept;

/// Windows Direct-FFI WebView host (`interface_id = 0x001B`, `surface_scoped = true`).
class WinWebViewHost final : public nv::hybrid::HybridWebViewHost {
 public:
  WinWebViewHost();
  explicit WinWebViewHost(std::shared_ptr<WinWebViewRegistry> registry);
  ~WinWebViewHost() override;

  WinWebViewHost(const WinWebViewHost&) = delete;
  WinWebViewHost& operator=(const WinWebViewHost&) = delete;

  [[nodiscard]] const std::shared_ptr<WinWebViewRegistry>& registry() const noexcept {
    return registry_;
  }

  void set_event_sink(NvDirectEventSink sink) noexcept;

  nv::hybrid::WebViewCapabilities capabilities(NvSurfaceToken surface) override;
  uint32_t createSession(NvSurfaceToken surface, const nv::hybrid::WebViewConfig& config) override;
  void closeSession(NvSurfaceToken surface, uint32_t sessionId) override;
  void navigate(NvSurfaceToken surface, uint32_t sessionId, std::string_view url) override;
  void loadHtml(NvSurfaceToken surface, uint32_t sessionId, std::string_view html,
                const std::optional<std::string>& baseUrl) override;
  void reload(NvSurfaceToken surface, uint32_t sessionId) override;
  void stopLoading(NvSurfaceToken surface, uint32_t sessionId) override;
  void goBack(NvSurfaceToken surface, uint32_t sessionId) override;
  void goForward(NvSurfaceToken surface, uint32_t sessionId) override;
  void setAllowsBackForward(NvSurfaceToken surface, uint32_t sessionId, bool enabled) override;
  nv::hybrid::WebViewNavigationState navigationState(NvSurfaceToken surface,
                                                      uint32_t sessionId) override;
  std::string currentUrl(NvSurfaceToken surface, uint32_t sessionId) override;
  void postMessage(NvSurfaceToken surface, uint32_t sessionId, std::string_view message) override;
  void evaluateScript(NvSurfaceToken surface, uint64_t request_id, uint32_t sessionId,
                      std::string_view script,
                      std::function<void(int32_t, std::string)> on_done) override;
  void onSurfaceTeardown(NvSurfaceToken surface) noexcept override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  std::shared_ptr<WinWebViewRegistry> registry_;
};

}  // namespace nv::webview_windows
