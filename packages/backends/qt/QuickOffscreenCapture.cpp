// Headless Qt 6 Quick offscreen PNG capture via `QQuickRenderControl` + software `QImage` target.
#include <nv/qt/quick_offscreen_capture.hpp>

#include <nv/host/launch_options.hpp>

#include <QCoreApplication>
#include <QImage>
#include <QQuickRenderTarget>
#include <QSGRendererInterface>
#include <QString>

#include <cstdint>
#include <string>

namespace nv::qt {

bool render_quick_item_to_png(NvQtQuickItem& item, QQuickWindow& window, QQuickRenderControl& control,
                              int width_dips, int height_dips, float scale,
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

  const QSGRendererInterface* ri = window.rendererInterface();
  const bool is_software = (ri != nullptr && ri->graphicsApi() == QSGRendererInterface::Software) ||
                           QQuickWindow::graphicsApi() == QSGRendererInterface::Software;
  if (!is_software) {
    if (out_error != nullptr) {
      *out_error =
          "Qt Quick offscreen PNG capture requires QSGRendererInterface::Software (QT_QUICK_BACKEND=software)";
    }
    return false;
  }

  window.setGeometry(0, 0, width_dips, height_dips);
  item.setSize(QSizeF(width_dips, height_dips));
  QCoreApplication::processEvents();
  item.host().set_surface_size(static_cast<float>(width_dips), static_cast<float>(height_dips), scale);
  (void)item.host().pump();

  QImage img(static_cast<int>(px_w), static_cast<int>(px_h), QImage::Format_ARGB32_Premultiplied);
  if (img.isNull()) {
    if (out_error != nullptr) *out_error = "QImage allocation failed";
    return false;
  }
  img.setDevicePixelRatio(static_cast<qreal>(scale));
  img.fill(Qt::transparent);

  // Detach the stack-owned `QImage` render target on every exit path before `img` is destroyed.
  struct RenderTargetResetGuard {
    QQuickWindow& win;
    ~RenderTargetResetGuard() { win.setRenderTarget(QQuickRenderTarget{}); }
  } rt_guard{window};
  window.setRenderTarget(QQuickRenderTarget::fromPaintDevice(&img));

  // Software scene graph adaptation renders directly to the `QPaintDevice` without QRhi.
  control.polishItems();
  (void)control.sync();
  control.render();

  const QString qpath = QString::fromUtf8(out_png_path.data(), static_cast<qsizetype>(out_png_path.size()));
  if (!img.save(qpath, "PNG")) {
    if (out_error != nullptr) *out_error = "QImage::save(PNG) failed";
    return false;
  }
  return true;
}

}  // namespace nv::qt
