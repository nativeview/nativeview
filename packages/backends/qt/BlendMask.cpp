// Qt 6 shared `Visual::mix_blend_mode` (`QPainter::CompositionMode`) and `Visual::mask_image`
// (`CompositionMode_DestinationIn` with linear/elliptical-radial/conic/image masks and exact
// Rec.709 premultiplied luminance-to-alpha conversion for `MaskMode::Luminance`).
#include <nv/qt/paint.hpp>

#include <nv/host/mask_image.hpp>

#include <QByteArray>
#include <QConicalGradient>
#include <QImage>
#include <QLinearGradient>
#include <QPainterPath>
#include <QRadialGradient>
#include <QTransform>
#include <QUrl>

#include <algorithm>
#include <array>
#include <cmath>
#include <mutex>
#include <string>
#include <vector>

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

struct MaskQImageCacheEntry {
  std::string uri;
  bool luminance = false;
  QImage image;
};

constexpr size_t kMaxMaskQImageCache = 32u;

bool starts_with_ascii_ci(std::string_view s, std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return false;
  for (size_t i = 0u; i < prefix.size(); ++i) {
    const unsigned char a = static_cast<unsigned char>(s[i]);
    const unsigned char b = static_cast<unsigned char>(prefix[i]);
    if (((a >= 'A' && a <= 'Z') ? (a + 32u) : a) != ((b >= 'A' && b <= 'Z') ? (b + 32u) : b)) return false;
  }
  return true;
}

bool contains_ascii_ci(std::string_view s, std::string_view needle) noexcept {
  if (needle.empty() || s.size() < needle.size()) return false;
  for (size_t i = 0u; i + needle.size() <= s.size(); ++i) {
    if (starts_with_ascii_ci(s.substr(i), needle)) return true;
  }
  return false;
}

QImage decode_mask_qimage_uncached(std::string_view uri, bool luminance) {
  QImage img;
  if (starts_with_ascii_ci(uri, "data:")) {
    const size_t comma = uri.find(',');
    if (comma != std::string_view::npos && contains_ascii_ci(uri.substr(0u, comma), ";base64")) {
      const QByteArray raw = QByteArray::fromBase64(
          QByteArray(uri.data() + comma + 1u, static_cast<qsizetype>(uri.size() - comma - 1u)));
      img.loadFromData(raw);
    }
  } else if (starts_with_ascii_ci(uri, "file://")) {
    const QString local = QUrl(QString::fromUtf8(uri.data(), static_cast<qsizetype>(uri.size()))).toLocalFile();
    if (!local.isEmpty()) img.load(local);
  }
  if (img.isNull() || !luminance) return img;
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

/// Bounded 32-entry LRU cache of decoded `(uri, luminance) -> QImage` mask bitmaps.
QImage load_mask_qimage(std::string_view uri, bool luminance) {
  static std::mutex mu;
  static std::vector<MaskQImageCacheEntry> lru;
  {
    std::lock_guard<std::mutex> lock(mu);
    for (size_t i = 0u; i < lru.size(); ++i) {
      if (lru[i].luminance == luminance && lru[i].uri == uri) {
        if (i != 0u) std::rotate(lru.begin(), lru.begin() + static_cast<ptrdiff_t>(i), lru.begin() + static_cast<ptrdiff_t>(i + 1u));
        return lru[0].image;
      }
    }
  }
  QImage decoded = decode_mask_qimage_uncached(uri, luminance);
  std::lock_guard<std::mutex> lock(mu);
  for (size_t i = 0u; i < lru.size(); ++i) {
    if (lru[i].luminance == luminance && lru[i].uri == uri) {
      if (i != 0u) std::rotate(lru.begin(), lru.begin() + static_cast<ptrdiff_t>(i), lru.begin() + static_cast<ptrdiff_t>(i + 1u));
      return lru[0].image;
    }
  }
  if (lru.size() >= kMaxMaskQImageCache) lru.pop_back();
  lru.insert(lru.begin(), MaskQImageCacheEntry{std::string(uri), luminance, decoded});
  return decoded;
}

// --- W3C Compositing & Blending Level 1 non-separable HSL helpers -------------------------
using Rgb3 = std::array<float, 3>;

inline float hsl_lum(const Rgb3& c) noexcept { return 0.3f * c[0] + 0.59f * c[1] + 0.11f * c[2]; }
inline float hsl_sat(const Rgb3& c) noexcept { return std::max({c[0], c[1], c[2]}) - std::min({c[0], c[1], c[2]}); }

inline Rgb3 hsl_clip(Rgb3 c) noexcept {
  const float l = hsl_lum(c);
  const float n = std::min({c[0], c[1], c[2]});
  const float x = std::max({c[0], c[1], c[2]});
  if (n < 0.0f && l > n) {
    for (float& ch : c) ch = l + ((ch - l) * l) / (l - n);
  }
  if (x > 1.0f && x > l) {
    for (float& ch : c) ch = l + ((ch - l) * (1.0f - l)) / (x - l);
  }
  return c;
}

inline Rgb3 hsl_set_lum(Rgb3 c, float l) noexcept {
  const float d = l - hsl_lum(c);
  return hsl_clip({c[0] + d, c[1] + d, c[2] + d});
}

inline Rgb3 hsl_set_sat(const Rgb3& c, float s) noexcept {
  int idx[3] = {0, 1, 2};
  if (c[idx[0]] > c[idx[1]]) std::swap(idx[0], idx[1]);
  if (c[idx[1]] > c[idx[2]]) std::swap(idx[1], idx[2]);
  if (c[idx[0]] > c[idx[1]]) std::swap(idx[0], idx[1]);
  Rgb3 out{0.0f, 0.0f, 0.0f};
  const float lo = c[idx[0]], hi = c[idx[2]];
  if (hi > lo) {
    out[idx[1]] = ((c[idx[1]] - lo) * s) / (hi - lo);
    out[idx[2]] = s;
  }
  return out;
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

bool is_qt_hsl_blend_mode(uint8_t blend_mode) noexcept {
  return blend_mode == NV_BLEND_MODE_HUE || blend_mode == NV_BLEND_MODE_SATURATION ||
         blend_mode == NV_BLEND_MODE_COLOR || blend_mode == NV_BLEND_MODE_LUMINOSITY;
}

void blend_hsl_onto_qimage(QImage& dst, const QImage& src, QPoint dst_pos, uint8_t blend_mode, qreal opacity) {
  if (dst.isNull() || src.isNull() || opacity <= 0.0 || !is_qt_hsl_blend_mode(blend_mode)) return;
  if (dst.format() != QImage::Format_ARGB32_Premultiplied) {
    dst = dst.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  }
  const QImage src_pm = src.format() == QImage::Format_ARGB32_Premultiplied
                            ? src
                            : src.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  const float op = static_cast<float>(std::clamp(opacity, 0.0, 1.0));
  const int x0 = std::max(0, dst_pos.x()), y0 = std::max(0, dst_pos.y());
  const int x1 = std::min(dst.width(), dst_pos.x() + src_pm.width());
  const int y1 = std::min(dst.height(), dst_pos.y() + src_pm.height());
  for (int y = y0; y < y1; ++y) {
    auto* drow = reinterpret_cast<QRgb*>(dst.scanLine(y));
    const auto* srow = reinterpret_cast<const QRgb*>(src_pm.constScanLine(y - dst_pos.y()));
    for (int x = x0; x < x1; ++x) {
      const QRgb sp = srow[x - dst_pos.x()];
      const float sa_raw = static_cast<float>(qAlpha(sp)) / 255.0f;
      const float sa = sa_raw * op;
      if (sa <= 1e-6f) continue;
      const float inv_sa = sa_raw > 1e-6f ? (1.0f / (sa_raw * 255.0f)) : 0.0f;
      const Rgb3 sc{std::clamp(static_cast<float>(qRed(sp)) * inv_sa, 0.0f, 1.0f),
                    std::clamp(static_cast<float>(qGreen(sp)) * inv_sa, 0.0f, 1.0f),
                    std::clamp(static_cast<float>(qBlue(sp)) * inv_sa, 0.0f, 1.0f)};
      const QRgb dp = drow[x];
      const float da = static_cast<float>(qAlpha(dp)) / 255.0f;
      const float inv_da = da > 1e-6f ? (1.0f / (da * 255.0f)) : 0.0f;
      const Rgb3 bc{std::clamp(static_cast<float>(qRed(dp)) * inv_da, 0.0f, 1.0f),
                    std::clamp(static_cast<float>(qGreen(dp)) * inv_da, 0.0f, 1.0f),
                    std::clamp(static_cast<float>(qBlue(dp)) * inv_da, 0.0f, 1.0f)};
      Rgb3 b{};
      switch (blend_mode) {
        case NV_BLEND_MODE_HUE: b = hsl_set_lum(hsl_set_sat(sc, hsl_sat(bc)), hsl_lum(bc)); break;
        case NV_BLEND_MODE_SATURATION: b = hsl_set_lum(hsl_set_sat(bc, hsl_sat(sc)), hsl_lum(bc)); break;
        case NV_BLEND_MODE_COLOR: b = hsl_set_lum(sc, hsl_lum(bc)); break;
        case NV_BLEND_MODE_LUMINOSITY: b = hsl_set_lum(bc, hsl_lum(sc)); break;
        default: b = sc; break;
      }
      const float out_a = sa + da * (1.0f - sa);
      auto pm_u8 = [&](int i) -> int {
        const float cs = (1.0f - da) * sc[i] + da * b[i];
        const float pm = sa * cs + da * (1.0f - sa) * bc[i];
        return std::clamp<int>(static_cast<int>(std::lround(pm * 255.0f)), 0, 255);
      };
      const int oa = std::clamp<int>(static_cast<int>(std::lround(out_a * 255.0f)), 0, 255);
      drow[x] = qRgba(pm_u8(0), pm_u8(1), pm_u8(2), oa);
    }
  }
}

void apply_qt_mask_image_to_image(QImage& img, const QRectF& logical_rect, std::span<const uint8_t> mask_bytes) {
  if (img.isNull() || mask_bytes.empty()) return;
  const qreal dpr = img.devicePixelRatio() > 0.0 ? img.devicePixelRatio() : 1.0;
  const QRectF full(0.0, 0.0, static_cast<qreal>(img.width()) / dpr, static_cast<qreal>(img.height()) / dpr);
  QPainter mp(&img);
  mp.setRenderHint(QPainter::Antialiasing, true);
  // Enforce CSS `mask-clip: border-box`: clear any filter padding / overflow pixels outside `logical_rect`.
  if (logical_rect.left() > 0.5 || logical_rect.top() > 0.5 ||
      logical_rect.right() < full.right() - 0.5 || logical_rect.bottom() < full.bottom() - 0.5) {
    QPainterPath outside;
    outside.setFillRule(Qt::OddEvenFill);
    outside.addRect(full);
    outside.addRect(logical_rect);
    mp.setCompositionMode(QPainter::CompositionMode_Clear);
    mp.fillPath(outside, Qt::black);
    mp.setCompositionMode(QPainter::CompositionMode_SourceOver);
  }
  apply_qt_mask_image(mp, logical_rect, mask_bytes);
}

}  // namespace nv::qt
