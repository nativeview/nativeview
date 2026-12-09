// Headless Qt 6 QWidget offscreen PNG capture (zero visible window).
#include <nv/qt/offscreen_capture.hpp>

#include <nv/host/launch_options.hpp>

#include <QCoreApplication>
#include <QImage>
#include <QString>

#include <cstdint>
#include <string>

namespace nv::qt {

bool render_widget_to_png(NvQtWidget& widget, int width_dips, int height_dips, float scale,
                          std::string_view out_png_path, std::string* out_error) {
  if (out_png_path.empty()) {
    if (out_error != nullptr) *out_error = "empty PNG output path";
    return false;
  }
  uint32_t px_w = 0u;
  uint32_t px_h = 0u;
  if (!nv::host::resolve_screenshot_px(width_dips, height_dips, scale, px_w, px_h)) {
    if (out_error != nullptr) *out_error = "screenshot pixel size must be 1..16384 px";
    return false;
  }

  widget.resize(width_dips, height_dips);
  QCoreApplication::processEvents();
  widget.host().set_surface_size(static_cast<float>(width_dips), static_cast<float>(height_dips), scale);
  (void)widget.host().pump();
  widget.ensurePolished();

  QImage img(static_cast<int>(px_w), static_cast<int>(px_h), QImage::Format_ARGB32_Premultiplied);
  if (img.isNull()) {
    if (out_error != nullptr) *out_error = "QImage allocation failed";
    return false;
  }
  img.setDevicePixelRatio(static_cast<qreal>(scale));
  img.fill(Qt::transparent);
  widget.render(&img);

  const QString qpath = QString::fromUtf8(out_png_path.data(), static_cast<qsizetype>(out_png_path.size()));
  if (!img.save(qpath, "PNG")) {
    if (out_error != nullptr) *out_error = "QImage::save(PNG) failed";
    return false;
  }
  return true;
}

}  // namespace nv::qt
