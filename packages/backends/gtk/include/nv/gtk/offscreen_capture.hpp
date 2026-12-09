#pragma once

#include <nv/gtk/host.hpp>

#include <string>
#include <string_view>

namespace nv::gtk {

/// Captures `host` offscreen into a `px_w x px_h` PNG at `scale` via `GtkSnapshot` +
/// `GskCairoRenderer` + `cairo_surface_write_to_png` without mapping any visible window.
bool capture_host_to_png(NvGtkHost& host, int width_dips, int height_dips, float scale,
                         std::string_view out_png_path, std::string* out_error = nullptr);

}  // namespace nv::gtk
