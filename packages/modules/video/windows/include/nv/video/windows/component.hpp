// `nv.video_player` Windows `WinNativeViewComponent` plugin factory.
#pragma once

#include <nv/video/windows/host.hpp>
#include <nv/windows/component.hpp>

#include <memory>

namespace nv::video_windows {

/// Creates the `nv.video_player` Windows component plugin (binds to `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::win::WinNativeViewComponent> make_video_component(
    std::shared_ptr<WinVideoRegistry> registry = nullptr);

}  // namespace nv::video_windows
