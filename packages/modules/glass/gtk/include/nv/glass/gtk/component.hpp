// `nv.glass` GTK4 `NativeViewComponent` plugin (`nv::glass_gtk`) using GSK
// `gtk_snapshot_push_blur` + rounded/continuous clip + saturation tint + dual-angle specular rim.
#pragma once

#include <gtk/gtk.h>
#include <nv/glass/spec.hpp>
#include <nv/gtk/component.hpp>

#include <memory>

namespace nv::glass_gtk {

void snapshot_glass_surface(GtkSnapshot* snapshot, const glass_cxx::GlassSurfaceState& state,
                            float width, float height) noexcept;

[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_glass_component();

}  // namespace nv::glass_gtk
