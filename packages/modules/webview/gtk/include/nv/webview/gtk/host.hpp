// GTK4 Direct-FFI WebView host leaf (`0x001B`, `surface_scoped = true`) backed by WebKitGTK 6.0
// when available (`NV_HAS_WEBKITGTK == 1`), or honest `supported = false` / `Unsupported` otherwise.
#pragma once

#include <nv/webview/WebviewHybridSpec.generated.hpp>

#include <gtk/gtk.h>

#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace nv::webview_gtk {

class GtkWebViewRegistry;

/// Process-wide shared registry pairing `GtkWebViewHost` with `nv.web_view` `GtkWebViewComponent`.
[[nodiscard]] std::shared_ptr<GtkWebViewRegistry> shared_registry();

/// Creates an isolated registry for unit tests without touching process-wide state.
[[nodiscard]] std::shared_ptr<GtkWebViewRegistry> create_isolated_registry();

/// Attaches a session's `WebKitWebView` into `container_box` (no-op returning `false` when absent
/// or when `NV_HAS_WEBKITGTK == 0`).
bool attach_session_widget(const std::shared_ptr<GtkWebViewRegistry>& registry, uint32_t session_id,
                           GtkWidget* container_box, bool scrollable) noexcept;

/// Detaches a session's `WebKitWebView` from `container_box` without closing the session.
void detach_session_widget(const std::shared_ptr<GtkWebViewRegistry>& registry, uint32_t session_id,
                           GtkWidget* container_box) noexcept;

/// Returns the number of live sessions currently open in `registry`.
[[nodiscard]] size_t registry_session_count(
    const std::shared_ptr<GtkWebViewRegistry>& registry) noexcept;

/// GTK4 Direct-FFI WebView host (`interface_id = 0x001B`, `surface_scoped = true`).
class GtkWebViewHost final : public nv::hybrid::HybridWebViewHost {
 public:
  GtkWebViewHost();
  explicit GtkWebViewHost(std::shared_ptr<GtkWebViewRegistry> registry);
  ~GtkWebViewHost() override;

  GtkWebViewHost(const GtkWebViewHost&) = delete;
  GtkWebViewHost& operator=(const GtkWebViewHost&) = delete;

  [[nodiscard]] const std::shared_ptr<GtkWebViewRegistry>& registry() const noexcept {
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
  std::shared_ptr<GtkWebViewRegistry> registry_;
};

}  // namespace nv::webview_gtk
