// `nv.web_view` GTK4 standalone `NvWebView` view and `GtkNativeViewComponent` Scene Adapter.
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/webview/gtk/host.hpp>

#include <cstdint>
#include <memory>

namespace nv::webview_gtk {

/// Standalone GTK4 WebView container binding a `GtkBox` to a `GtkWebViewRegistry` session
/// without a `GtkNativeViewComponent` or `SceneReader`.
class NvWebView final {
 public:
  explicit NvWebView(std::shared_ptr<GtkWebViewRegistry> registry = nullptr);
  ~NvWebView();

  NvWebView(const NvWebView&) = delete;
  NvWebView& operator=(const NvWebView&) = delete;

  [[nodiscard]] GtkWidget* widget() const noexcept { return container_; }
  [[nodiscard]] uint32_t session_id() const noexcept { return session_id_; }

  bool attach(uint32_t session_id, bool scrollable = true) noexcept;
  void detach() noexcept;

 private:
  std::shared_ptr<GtkWebViewRegistry> registry_;
  GtkWidget* container_ = nullptr;
  uint32_t session_id_ = 0;
};

/// Creates the `nv.web_view` GTK4 Scene Adapter component plugin (binds to `shared_registry()`
/// when null).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_webview_component(
    std::shared_ptr<GtkWebViewRegistry> registry = nullptr);

}  // namespace nv::webview_gtk
