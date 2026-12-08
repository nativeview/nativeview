// `nv.web_view` Windows `WinNativeViewComponent` plugin factory.
#pragma once

#include <nv/webview/windows/host.hpp>
#include <nv/windows/component.hpp>

#include <memory>

namespace nv::webview_windows {

/// Creates the `nv.web_view` Windows component plugin (binds to `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_webview_component(
    std::shared_ptr<WinWebViewRegistry> registry = nullptr);

}  // namespace nv::webview_windows
