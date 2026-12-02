#pragma once

#include "nve_webview_apple_core.h"

#include <nve/webview/WebviewHybridSpec.generated.hpp>

#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nve::webview::apple {

/// Apple (`WKWebView` on macOS/iOS/visionOS; honest unsupported on tvOS/watchOS) Direct-FFI
/// WebView host leaf backed by `NveWebViewAppleCore`.
class AppleWebViewHost final : public nve::hybrid::HybridWebViewHost {
 public:
  /// Binds to the process-wide shared registry (`nve_webview_apple_registry_shared()`), allowing
  /// `WebViewTablePlugin` (`NveAppleWebView`) to attach sessions created through this host.
  AppleWebViewHost() noexcept;

  /// Creates a host backed by an isolated registry (for unit tests) when `isolated == true`,
  /// or by the process-wide shared registry when `isolated == false`.
  explicit AppleWebViewHost(bool isolated) noexcept;

  ~AppleWebViewHost() override;

  AppleWebViewHost(const AppleWebViewHost&) = delete;
  AppleWebViewHost& operator=(const AppleWebViewHost&) = delete;

  NveWebViewAppleRegistry* registry() const noexcept { return registry_; }

  void setEventSink(NveDirectEventSink sink) noexcept;

  nve::hybrid::WebViewCapabilities capabilities(NveSurfaceToken surface) override;
  uint32_t createSession(NveSurfaceToken surface, const nve::hybrid::WebViewConfig& config) override;
  void closeSession(NveSurfaceToken surface, uint32_t sessionId) override;
  void navigate(NveSurfaceToken surface, uint32_t sessionId, std::string_view url) override;
  void loadHtml(NveSurfaceToken surface, uint32_t sessionId, std::string_view html,
                const std::optional<std::string>& baseUrl) override;
  void reload(NveSurfaceToken surface, uint32_t sessionId) override;
  void stopLoading(NveSurfaceToken surface, uint32_t sessionId) override;
  void goBack(NveSurfaceToken surface, uint32_t sessionId) override;
  void goForward(NveSurfaceToken surface, uint32_t sessionId) override;
  void setAllowsBackForward(NveSurfaceToken surface, uint32_t sessionId, bool enabled) override;
  nve::hybrid::WebViewNavigationState navigationState(NveSurfaceToken surface,
                                                      uint32_t sessionId) override;
  std::string currentUrl(NveSurfaceToken surface, uint32_t sessionId) override;
  void postMessage(NveSurfaceToken surface, uint32_t sessionId, std::string_view message) override;
  void evaluateScript(NveSurfaceToken surface, uint64_t request_id, uint32_t sessionId,
                      std::string_view script,
                      std::function<void(int32_t, std::string)> on_done) override;
  void onSurfaceTeardown(NveSurfaceToken surface) noexcept override;
  void cancel(NveSurfaceToken surface, uint64_t request_id) override;

 private:
  NveDirectEventSink snapshotSink() const noexcept;

  static void onLoadStartCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                            const char* url, size_t url_len) noexcept;
  static void onLoadEndCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                          const char* url, size_t url_len, bool can_back, bool can_fwd) noexcept;
  static void onErrorCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                        int32_t code, const char* msg, size_t msg_len) noexcept;
  static void onMessageCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                          const char* body, size_t body_len) noexcept;

  NveWebViewAppleRegistry* registry_{nullptr};
  bool owns_registry_{false};
  mutable std::mutex sink_mu_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
};

}  // namespace nve::webview::apple
