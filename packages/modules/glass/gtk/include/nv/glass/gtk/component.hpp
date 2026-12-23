// `nv.glass` GTK4 `NativeViewComponent` plugin (`nv::glass_gtk`) using GSK
// `gtk_snapshot_push_blur` + rounded/continuous clip + saturation tint + dual-angle specular rim.
#pragma once

#include <gtk/gtk.h>
#include <nv/glass/gtk/glass_widget.hpp>
#include <nv/glass/spec.hpp>
#include <nv/gtk/component.hpp>

#include <memory>

namespace nv::glass_gtk {

[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_glass_component();

}  // namespace nv::glass_gtk
