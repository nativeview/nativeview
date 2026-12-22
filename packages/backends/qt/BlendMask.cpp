// Qt 6 shared `Visual::mix_blend_mode` (`QPainter::CompositionMode`) and `Visual::mask_image`
// (`CompositionMode_DestinationIn` with linear/elliptical-radial/conic/image masks and exact
// Rec.709 premultiplied luminance-to-alpha conversion for `MaskMode::Luminance`).
#include <nv/qt/paint.hpp>

#include <nv/host/mask_image.hpp>

#include <QByteArray>
#include <QConicalGradient>
#include <QImage>
#include <QLinearGradient>
#include <QRadialGradient>
#include <QTransform>

#include <algorithm>
#include <cmath>

namespace nv::qt {

namespace {

QColor mask_stop_color(uint32_t rgba, bool luminance) noexcept {
  const int a = static_cast<int>((rgba >> 24u) & 0xFFu);
  if (!luminance) return QColor(0, 0, 0, a);
  const double r = static_cast<double>(rgba & 0xFFu);
  const double g = static_cast<double>((rgba >> 8u) & 0xFFu);
  const double b = static_cast<double>((rgba >> 16u) & 0xFFu);
  const int luma = std::clamp<int>(static_cast<int>(std::lround((0.2126 * r + 0.7152 * g + 0.0722 * b) * (a / 255.0))),
                                   0, 255);
  return QColor(0, 0, 0, luma);
}

void apply_mask_stops(QGradient& grad, const host::MaskImageView& m, bool reverse) {
  QGradientStops stops;
  stops.reserve(static_cast<qsizetype>(m.stop_count));
  qreal prev = -1.0;
  const bool lum = m.is_luminance();
  const auto push = [&](qreal pos, uint32_t rgba) {
    pos = std::clamp<qreal>(pos, 0.0, 1.0);
    // Preserve hard stops: `QGradient` deduplicates identical offsets.
    if (prev >= 0.0 && pos <= prev) pos = std::min<qreal>(1.0, prev + 1e-5);
    if (prev >= 1.0 - 1e-6 && !stops.isEmpty()) stops.back().first = std::max<qreal>(0.0, 1.0 - 1e-5);
    stops.append(QGradientStop(pos, mask_stop_color(rgba, lum)));
    prev = pos;
  };
  if (reverse) {
    for (uint32_t i = m.stop_count; i-- > 0u;) {
      const auto st = m.stop(i);
      push(1.0 - static_cast<qreal>(st.offset), st.rgba);
    }
  } else {
    for (uint32_t i = 0u; i < m.stop_count; ++i) {
      const auto st = m.stop(i);
      push(static_cast<qreal>(st.offset), st.rgba);
    }
  }
  grad.setStops(stops);
}

QImage load_mask_qimage(std::string_view uri, bool luminance) {
  QImage img;
  if (uri.size() > 5u && uri.substr(0u, 5u) == "data:") {
    const size_t comma = uri.find(',');
    if (comma != std::string_view::npos && uri.substr(0u, comma).find(";base64") != std::string_view::npos) {
      const QByteArray raw = QByteArray::fromBase64(
          QByteArray(uri.data() + comma + 1u, static_cast<qsizetype>(uri.size() - comma - 1u)));
      img.loadFromData(raw);
    }
  } else if (uri.size() > 7u && uri.substr(0u, 7u) == "file://") {
    img.load(QString::fromUtf8(uri.data() + 7u, static_cast<qsizetype>(uri.size() - 7u)));
  }
  if (img.isNull()) return img;
  if (!luminance) return img;
  QImage pm = img.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  for (int y = 0; y < pm.height(); ++y) {
    auto* row = reinterpret_cast<QRgb*>(pm.scanLine(y));
    for (int x = 0; x < pm.width(); ++x) {
      const QRgb p = row[x];
      // Premultiplied RGB already carries `* A`, so Rec.709 dot product gives exact `luma * A`.
      const int luma = std::clamp<int>(
          static_cast<int>(std::lround(0.2126 * qRed(p) + 0.7152 * qGreen(p) + 0.0722 * qBlue(p))), 0, 255);
      row[x] = qRgba(0, 0, 0, luma);
    }
  }
  return pm;
}

}  // namespace

QPainter::CompositionMode qt_composition_mode(uint8_t blend_mode) noexcept {
  switch (blend_mode) {
    case NV_BLEND_MODE_MULTIPLY: return QPainter::CompositionMode_Multiply;
    case NV_BLEND_MODE_SCREEN: return QPainter::CompositionMode_Screen;
    case NV_BLEND_MODE_OVERLAY: return QPainter::CompositionMode_Overlay;
    case NV_BLEND_MODE_DARKEN: return QPainter::CompositionMode_Darken;
    case NV_BLEND_MODE_LIGHTEN: return QPainter::CompositionMode_Lighten;
    case NV_BLEND_MODE_COLOR_DODGE: return QPainter::CompositionMode_ColorDodge;
    case NV_BLEND_MODE_COLOR_BURN: return QPainter::CompositionMode_ColorBurn;
    case NV_BLEND_MODE_HARD_LIGHT: return QPainter::CompositionMode_HardLight;
    case NV_BLEND_MODE_SOFT_LIGHT: return QPainter::CompositionMode_SoftLight;
    case NV_BLEND_MODE_DIFFERENCE: return QPainter::CompositionMode_Difference;
    case NV_BLEND_MODE_EXCLUSION: return QPainter::CompositionMode_Exclusion;
    case NV_BLEND_MODE_PLUS_LIGHTER: return QPainter::CompositionMode_Plus;
    // QPainter has no native non-separable HSL composition modes; keep SourceOver as safe fallback.
    case NV_BLEND_MODE_HUE:
    case NV_BLEND_MODE_SATURATION:
    case NV_BLEND_MODE_COLOR:
    case NV_BLEND_MODE_LUMINOSITY:
    default: return QPainter::CompositionMode_SourceOver;
  }
}

void apply_qt_mask_image(QPainter& p, const QRectF& rect, std::span<const uint8_t> mask_bytes) {
  if (mask_bytes.empty() || !(rect.width() > 0.0) || !(rect.height() > 0.0)) return;
  const auto m = host::decode_mask_image(mask_bytes);
  if (!m.has_value()) return;
  p.save();
  p.setCompositionMode(QPainter::CompositionMode_DestinationIn);
  if (m->tag == NV_MASK_IMAGE_TAG_IMAGE) {
    const QImage img = load_mask_qimage(m->uri, m->is_luminance());
    if (!img.isNull()) p.drawImage(rect, img);
    p.restore();
    return;
  }
  if (m->tag == NV_MASK_IMAGE_TAG_LINEAR) {
    constexpr double kDegToRad = 3.14159265358979323846 / 180.0;
    const double rad = static_cast<double>(m->angle_deg) * kDegToRad;
    const double dx = std::sin(rad), dy = -std::cos(rad);
    const double half = 0.5 * (std::abs(rect.width() * dx) + std::abs(rect.height() * dy));
    const QPointF c = rect.center();
    QLinearGradient grad(QPointF(c.x() - dx * half, c.y() - dy * half),
                         QPointF(c.x() + dx * half, c.y() + dy * half));
    apply_mask_stops(grad, *m, false);
    p.fillRect(rect, grad);
  } else if (m->tag == NV_MASK_IMAGE_TAG_RADIAL) {
    const QPointF c(rect.x() + static_cast<qreal>(m->cx) * rect.width(),
                    rect.y() + static_cast<qreal>(m->cy) * rect.height());
    const qreal rx = static_cast<qreal>(m->rx) * rect.width() * 0.5;
    const qreal ry = static_cast<qreal>(m->ry) * rect.height() * 0.5;
    if (rx <= 1e-6 || ry <= 1e-6) {
      if (m->stop_count > 0u) p.fillRect(rect, mask_stop_color(m->stop(m->stop_count - 1u).rgba, m->is_luminance()));
    } else {
      const qreal r = std::max(rx, ry);
      QRadialGradient grad(c, r);
      apply_mask_stops(grad, *m, false);
      QBrush brush(grad);
      if (std::abs(rx - ry) > 1e-4 && r > 0.0) {
        QTransform xf;
        xf.translate(c.x(), c.y());
        xf.scale(rx / r, ry / r);
        xf.translate(-c.x(), -c.y());
        brush.setTransform(xf);
      }
      p.fillRect(rect, brush);
    }
  } else if (m->tag == NV_MASK_IMAGE_TAG_CONIC) {
    constexpr double kRadToDeg = 180.0 / 3.14159265358979323846;
    const QPointF c(rect.x() + static_cast<qreal>(m->cx) * rect.width(),
                    rect.y() + static_cast<qreal>(m->cy) * rect.height());
    qreal qt_angle = std::fmod(90.0 - static_cast<double>(m->start_angle_rad) * kRadToDeg, 360.0);
    if (qt_angle < 0.0) qt_angle += 360.0;
    QConicalGradient grad(c, qt_angle);
    apply_mask_stops(grad, *m, true);
    p.fillRect(rect, grad);
  }
  p.restore();
}

void apply_qt_mask_image_to_image(QImage& img, const QRectF& logical_rect, std::span<const uint8_t> mask_bytes) {
  if (img.isNull() || mask_bytes.empty()) return;
  QPainter mp(&img);
  mp.setRenderHint(QPainter::Antialiasing, true);
  apply_qt_mask_image(mp, logical_rect, mask_bytes);
}

}  // namespace nv::qt
