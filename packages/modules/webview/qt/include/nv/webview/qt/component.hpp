// `nv.web_view` Qt 6 Widgets standalone `NvWebView` view and `QtWidgetNativeViewComponent` Scene Adapter.
#pragma once

#include <nv/qt/component.hpp>
#include <nv/webview/qt/host.hpp>

#include <cstdint>
#include <memory>

namespace nv::webview_qt {

/// Standalone Qt 6 Widgets WebView binding a caller-owned `QWidget*` container to a
/// `QtWebViewRegistry` session without a `QtWidgetNativeViewComponent` or `SceneReader`.
class NvWebView final {
 public:
  explicit NvWebView(QWidget* container, std::shared_ptr<QtWebViewRegistry> registry = nullptr);
  ~NvWebView();

  NvWebView(const NvWebView&) = delete;
  NvWebView& operator=(const NvWebView&) = delete;

  [[nodiscard]] QWidget* widget() const noexcept { return container_; }
  [[nodiscard]] uint32_t session_id() const noexcept { return session_id_; }

  bool attach(uint32_t session_id, bool scrollable = true) noexcept;
  void detach() noexcept;

 private:
  std::shared_ptr<QtWebViewRegistry> registry_;
  QWidget* container_ = nullptr;
  uint32_t session_id_ = 0;
};

/// Creates the `nv.web_view` Qt 6 Widgets Scene Adapter component plugin (binds to
/// `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_webview_component(
    std::shared_ptr<QtWebViewRegistry> registry = nullptr);

}  // namespace nv::webview_qt
