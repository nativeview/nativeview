// `nv.video_player` Qt 6 Widgets `NativeViewComponent` plugin factory.
#pragma once

#include <nv/qt/component.hpp>
#include <nv/video/qt/host.hpp>

#include <memory>

namespace nv::video_qt {

/// Creates the `nv.video_player` Qt 6 Widgets component plugin (binds to `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_video_component(
    std::shared_ptr<QtVideoRegistry> registry = nullptr);

}  // namespace nv::video_qt
