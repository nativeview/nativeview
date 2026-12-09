#pragma once

#include <nv/qt/quick_item.hpp>

#include <QQuickRenderControl>
#include <QQuickWindow>

#include <string>
#include <string_view>

namespace nv::qt {

/// Captures `item` hosted in an unshown `QQuickWindow` backed by `QQuickRenderControl` into a
/// `px_w x px_h` PNG at `scale` via `QQuickRenderTarget::fromPaintDevice` (requires software
/// graphics API: `QQuickWindow::setGraphicsApi(QSGRendererInterface::Software)`).
bool render_quick_item_to_png(NvQtQuickItem& item, QQuickWindow& window, QQuickRenderControl& control,
                              int width_dips, int height_dips, float scale,
                              std::string_view out_png_path, std::string* out_error = nullptr);

}  // namespace nv::qt
