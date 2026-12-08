// `nv.web_view` GTK4 `NativeViewComponent` plugin factory.
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/webview/gtk/host.hpp>

#include <memory>

namespace nv::webview_gtk {

/// Creates the `nv.web_view` GTK4 component plugin (binds to `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_webview_component(
    std::shared_ptr<GtkWebViewRegistry> registry = nullptr);

}  // namespace nv::webview_gtk
