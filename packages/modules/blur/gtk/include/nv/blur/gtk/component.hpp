// `nv.blur_surface` GTK4 `NativeViewComponent` plugin (`nv::blur_gtk`) using GSK
// `gtk_snapshot_push_blur` with rounded / G2 continuous squircle clipping and tint fallback.
#pragma once

#include <gtk/gtk.h>
#include <nv/blur/spec.hpp>
#include <nv/gtk/component.hpp>

#include <memory>

namespace nv::blur_gtk {

/// Appends the GSK blur surface (`gtk_snapshot_push_blur`, rounded/continuous clip, and optional
/// tint overlay) for `state` over `(0, 0, width, height)` onto `snapshot`.
void snapshot_blur_surface(GtkSnapshot* snapshot, const blur_cxx::BlurSurfaceState& state,
                           float width, float height) noexcept;

/// Factory creating the GTK4 `nv.blur_surface` `GtkNativeViewComponent`.
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_blur_component();

}  // namespace nv::blur_gtk
