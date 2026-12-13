#pragma once

#include "nv/webview/apple/core.h"

#include <nv/webview/WebviewHybridSpec.generated.hpp>

#include <atomic>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nv::webview::apple {

/// Apple (`WKWebView` on macOS/iOS/visionOS; honest unsupported on tvOS/watchOS) Direct-FFI
/// WebView host leaf backed by `NativeViewWebViewAppleCore`.
class AppleWebViewHost final : public nv::hybrid::HybridWebViewHost {
 public:
  /// Binds to the process-wide shared registry (`nv_webview_apple_registry_shared()`), allowing
  /// `WebViewTablePlugin` (`NvAppleWebView`) to attach sessions created through this host.
  AppleWebViewHost() noexcept;

  /// Creates a host backed by an isolated registry (for unit tests) when `isolated == true`,
  /// or by the process-wide shared registry when `isolated == false`.
  explicit AppleWebViewHost(bool isolated) noexcept;

  ~AppleWebViewHost() override;

  AppleWebViewHost(const AppleWebViewHost&) = delete;
  AppleWebViewHost& operator=(const AppleWebViewHost&) = delete;

  NvWebViewAppleRegistry* registry() const noexcept;

  void setEventSink(NvDirectEventSink sink) noexcept;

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
  NvWebViewAppleRegistry* ensureRegistry() const noexcept;
  NvWebViewAppleRegistry* requireRegistry() const;
  void bindCallbacks(NvWebViewAppleRegistry* reg, NvDirectEventSink sink) noexcept;
  NvDirectEventSink snapshotSink() const noexcept;

  static void onLoadStartCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                            const char* url, size_t url_len) noexcept;
  static void onLoadEndCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                          const char* url, size_t url_len, bool can_back, bool can_fwd) noexcept;
  static void onErrorCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                        int32_t code, const char* msg, size_t msg_len) noexcept;
  static void onMessageCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                          const char* body, size_t body_len) noexcept;

  mutable std::mutex init_mu_;
  mutable std::atomic<NvWebViewAppleRegistry*> registry_{nullptr};
  bool destroyed_{false};
  bool owns_registry_{false};
  mutable std::mutex sink_mu_;
  NvDirectEventSink event_sink_{nullptr, nullptr};
};

}  // namespace nv::webview::apple
