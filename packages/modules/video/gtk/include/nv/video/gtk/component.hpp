// `nv.video_player` GTK4 `NativeViewComponent` plugin factory (`GtkPicture`).
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/video/gtk/host.hpp>

#include <memory>

namespace nv::video_gtk {

/// Creates the `nv.video_player` GTK4 component plugin (binds to `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_video_component(
    std::shared_ptr<GtkVideoRegistry> registry = nullptr);

}  // namespace nv::video_gtk
