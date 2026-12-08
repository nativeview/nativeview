// `nv.web_view` Qt 6 Widgets `NativeViewComponent` plugin factory.
#pragma once

#include <nv/qt/component.hpp>
#include <nv/webview/qt/host.hpp>

#include <memory>

namespace nv::webview_qt {

/// Creates the `nv.web_view` Qt 6 Widgets component plugin (binds to `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_webview_component(
    std::shared_ptr<QtWebViewRegistry> registry = nullptr);

}  // namespace nv::webview_qt
