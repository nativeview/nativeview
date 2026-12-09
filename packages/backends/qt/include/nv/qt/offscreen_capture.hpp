#pragma once

#include <nv/qt/widget.hpp>

#include <string>
#include <string_view>

namespace nv::qt {

/// Captures `widget` offscreen into a `px_w x px_h` PNG at `scale` (never calls `show()`).
bool render_widget_to_png(NvQtWidget& widget, int width_dips, int height_dips, float scale,
                          std::string_view out_png_path, std::string* out_error = nullptr);

}  // namespace nv::qt
