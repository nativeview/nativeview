// Qt 6 Direct-FFI WebView host leaf (`0x001B`, `surface_scoped = true`) backed by
// `QWebEngineView` + `QWebChannel` when available (`NV_HAS_QT_WEBENGINE == 1`), or honest
// `supported = false` / `NV_MOD_UNSUPPORTED` otherwise.
#pragma once

#include <nv/webview/WebviewHybridSpec.generated.hpp>

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <string_view>

class QWidget;

namespace nv::webview_qt {

class QtWebViewRegistry;

[[nodiscard]] std::shared_ptr<QtWebViewRegistry> shared_registry();
[[nodiscard]] std::shared_ptr<QtWebViewRegistry> create_isolated_registry();

/// Attaches a session's `QWebEngineView` into `container` (returns `false` when unavailable).
bool attach_session_widget(const std::shared_ptr<QtWebViewRegistry>& registry, uint32_t session_id,
                           QWidget* container, bool scrollable) noexcept;

/// Detaches a session's `QWebEngineView` from `container` without destroying the session.
void detach_session_widget(const std::shared_ptr<QtWebViewRegistry>& registry, uint32_t session_id,
                           QWidget* container) noexcept;

[[nodiscard]] size_t registry_session_count(
    const std::shared_ptr<QtWebViewRegistry>& registry) noexcept;

/// Qt 6 Direct-FFI WebView host (`interface_id = 0x001B`, `surface_scoped = true`).
class QtWebViewHost final : public nv::hybrid::HybridWebViewHost {
 public:
  QtWebViewHost();
  explicit QtWebViewHost(std::shared_ptr<QtWebViewRegistry> registry);
  ~QtWebViewHost() override;

  QtWebViewHost(const QtWebViewHost&) = delete;
  QtWebViewHost& operator=(const QtWebViewHost&) = delete;

  [[nodiscard]] const std::shared_ptr<QtWebViewRegistry>& registry() const noexcept {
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
  std::shared_ptr<QtWebViewRegistry> registry_;
};

}  // namespace nv::webview_qt
