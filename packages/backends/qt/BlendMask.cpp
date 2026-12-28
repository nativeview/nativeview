// Qt 6 shared `Visual::mix_blend_mode` (`QPainter::CompositionMode` + W3C HSL) and
// `Visual::mask_image` (`DestinationIn` / De Morgan `OddEven` cutout clips).
#include <nv/qt/paint.hpp>

#include <nv/host/ascii.hpp>

#include <QByteArray>
#include <QConicalGradient>
#include <QImage>
#include <QLinearGradient>
#include <QPainterPath>
#include <QRadialGradient>
#include <QUrl>

#include <algorithm>
#include <array>
#include <cmath>
#include <mutex>
#include <string>
#include <vector>

namespace nv::qt {

namespace {

QColor mask_stop_color(uint32_t rgba, bool lum) noexcept {
  const int a = static_cast<int>((rgba >> 24u) & 0xFFu);
  if (!lum) return QColor(0, 0, 0, a);
  const double l = (0.2126 * (rgba & 0xFFu) + 0.7152 * ((rgba >> 8u) & 0xFFu) + 0.0722 * ((rgba >> 16u) & 0xFFu)) * (a / 255.0);
  return QColor(0, 0, 0, std::clamp<int>(static_cast<int>(std::lround(l)), 0, 255));
}

QGradientStops build_mask_stops(const host::MaskImageView& m, bool reverse) {
  QGradientStops stops;
  stops.reserve(static_cast<qsizetype>(m.stop_count));
  qreal prev = -1.0;
  const bool lum = m.mode == NV_MASK_MODE_LUMINANCE;
  auto push = [&](qreal pos, uint32_t rgba) {
    if (prev >= 0.0 && pos <= prev) pos = std::min<qreal>(1.0, prev + 1e-5);
    if (prev >= 1.0 - 1e-6 && !stops.isEmpty()) stops.back().first = std::max<qreal>(0.0, 1.0 - 1e-5);
    stops.append(QGradientStop(pos, mask_stop_color(rgba, lum)));
    prev = pos;
  };
  if (reverse) for (uint32_t i = m.stop_count; i-- > 0u;) { const auto st = m.stop(i); push(1.0 - static_cast<qreal>(st.offset), st.color); }
  else for (uint32_t i = 0u; i < m.stop_count; ++i) { const auto st = m.stop(i); push(static_cast<qreal>(st.offset), st.color); }
  return stops;
}

QImage decode_mask_qimage_uncached(std::string_view uri, bool luminance) {
  QImage img;
  if (host::ascii_starts_with_ci(uri, "data:")) {
    const size_t comma = uri.find(',');
    if (comma != std::string_view::npos && host::ascii_contains_ci(uri.substr(0u, comma), ";base64")) {
      img.loadFromData(QByteArray::fromBase64(QByteArray(uri.data() + comma + 1u, static_cast<qsizetype>(uri.size() - comma - 1u))));
    }
  } else if (host::ascii_starts_with_ci(uri, "file://")) {
    const QString local = QUrl(QString::fromUtf8(uri.data(), static_cast<qsizetype>(uri.size()))).toLocalFile();
    if (!local.isEmpty()) img.load(local);
  }
  if (img.isNull() || !luminance) return img;
  QImage pm = img.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  for (int y = 0; y < pm.height(); ++y) {
    auto* row = reinterpret_cast<QRgb*>(pm.scanLine(y));
    for (int x = 0; x < pm.width(); ++x) {
      const QRgb p = row[x];
      const int l = std::clamp<int>(static_cast<int>(std::lround(0.2126 * qRed(p) + 0.7152 * qGreen(p) + 0.0722 * qBlue(p))), 0, 255);
      row[x] = qRgba(0, 0, 0, l);
    }
  }
  return pm;
}

QImage load_mask_qimage(std::string_view uri, bool lum) {
  struct Entry { std::string uri; bool lum = false; QImage img; };
  static std::mutex mu;
  static std::vector<Entry> lru;
  auto lookup = [&]() -> std::optional<QImage> {
    for (size_t i = 0u; i < lru.size(); ++i) {
      if (lru[i].lum == lum && lru[i].uri == uri) {
        if (i != 0u) std::rotate(lru.begin(), lru.begin() + static_cast<ptrdiff_t>(i), lru.begin() + static_cast<ptrdiff_t>(i + 1u));
        return lru[0].img;
      }
    }
    return std::nullopt;
  };
  { std::lock_guard<std::mutex> lock(mu); if (auto hit = lookup()) return *hit; }
  QImage decoded = decode_mask_qimage_uncached(uri, lum);
  std::lock_guard<std::mutex> lock(mu);
  if (auto hit = lookup()) return *hit;
  if (lru.size() >= 32u) lru.pop_back();
  lru.insert(lru.begin(), Entry{std::string(uri), lum, decoded});
  return decoded;
}

using Rgb3 = std::array<float, 3>;
inline float hsl_lum(const Rgb3& c) noexcept { return 0.3f * c[0] + 0.59f * c[1] + 0.11f * c[2]; }
inline float hsl_sat(const Rgb3& c) noexcept { return std::max({c[0], c[1], c[2]}) - std::min({c[0], c[1], c[2]}); }

inline Rgb3 hsl_set_lum(Rgb3 c, float l) noexcept {
  const float d = l - hsl_lum(c);
  c = {c[0] + d, c[1] + d, c[2] + d};
  const float cur = hsl_lum(c), n = std::min({c[0], c[1], c[2]}), x = std::max({c[0], c[1], c[2]});
  if (n < 0.0f && cur > n) for (float& ch : c) ch = cur + ((ch - cur) * cur) / (cur - n);
  if (x > 1.0f && x > cur) for (float& ch : c) ch = cur + ((ch - cur) * (1.0f - cur)) / (x - cur);
  return c;
}

inline Rgb3 hsl_set_sat(const Rgb3& c, float s) noexcept {
  int i[3] = {0, 1, 2};
  if (c[i[0]] > c[i[1]]) std::swap(i[0], i[1]);
  if (c[i[1]] > c[i[2]]) std::swap(i[1], i[2]);
  if (c[i[0]] > c[i[1]]) std::swap(i[0], i[1]);
  Rgb3 o{0.0f, 0.0f, 0.0f};
  if (c[i[2]] > c[i[0]]) { o[i[1]] = ((c[i[1]] - c[i[0]]) * s) / (c[i[2]] - c[i[0]]); o[i[2]] = s; }
  return o;
}

}  // namespace

QPainter::CompositionMode qt_composition_mode(uint8_t mode) noexcept {
  switch (mode) {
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
    default: return QPainter::CompositionMode_SourceOver;
  }
}

void apply_qt_cutout_clip(QPainter& p, const QRectF& box, std::span<const uint8_t> mask_bytes) {
  if (!(box.width() > 0.0) || !(box.height() > 0.0)) return;
  const auto m = host::decode_cutout_mask(mask_bytes);
  if (!m.has_value()) return;
  const bool clip_to_box = host::cutout_clip_to_box(*m);
  if (clip_to_box) p.setClipRect(box, Qt::IntersectClip);
  QRectF enclosing = clip_to_box ? box : box.adjusted(-4096.0, -4096.0, 4096.0, 4096.0);
  if (!clip_to_box && p.hasClipping()) enclosing = enclosing.united(p.clipBoundingRect().adjusted(-4.0, -4.0, 4.0, 4.0));
  for (uint32_t i = 0u; i < m->cutout_count; ++i) {
    const QPainterPath hole = box_shape_path(box, m->cutout_shape_bytes(i), 0.0f);
    if (hole.isEmpty()) continue;
    QPainterPath inv;
    inv.setFillRule(Qt::OddEvenFill);
    inv.addRect(enclosing.united(hole.boundingRect().adjusted(-2.0, -2.0, 2.0, 2.0)));
    inv.addPath(hole);
    p.setClipPath(inv, Qt::IntersectClip);
  }
}

void apply_qt_mask_image(QPainter& p, const QRectF& rect, std::span<const uint8_t> mask_bytes) {
  if (mask_bytes.empty() || !(rect.width() > 0.0) || !(rect.height() > 0.0)) return;
  const auto m = host::decode_mask_image(mask_bytes);
  if (!m.has_value()) return;
  p.save();
  if (m->tag == NV_MASK_IMAGE_TAG_CUTOUT) {
    p.setCompositionMode(QPainter::CompositionMode_DestinationOut);
    for (uint32_t i = 0u; i < m->cutout_count; ++i) {
      const QPainterPath hole = box_shape_path(rect, m->cutout_shape_bytes(i), 0.0f);
      if (!hole.isEmpty()) p.fillPath(hole, Qt::black);
    }
    p.restore(); return;
  }
  p.setCompositionMode(QPainter::CompositionMode_DestinationIn);
  if (m->tag == NV_MASK_IMAGE_TAG_IMAGE) {
    if (const QImage img = load_mask_qimage(m->uri, m->mode == NV_MASK_MODE_LUMINANCE); !img.isNull()) p.drawImage(rect, img);
  } else if (m->tag == NV_MASK_IMAGE_TAG_LINEAR) {
    QLinearGradient g = make_linear_gradient(rect, static_cast<double>(m->angle_deg));
    g.setStops(build_mask_stops(*m, false)); p.fillRect(rect, g);
  } else if (m->tag == NV_MASK_IMAGE_TAG_RADIAL && m->stop_count > 0u) {
    const QColor fb = mask_stop_color(m->stop(m->stop_count - 1u).color, m->mode == NV_MASK_MODE_LUMINANCE);
    if (const auto br = make_radial_ellipse_brush(rect, m->cx, m->cy, m->rx, m->ry, build_mask_stops(*m, false), fb)) p.fillRect(rect, *br);
  } else if (m->tag == NV_MASK_IMAGE_TAG_CONIC) {
    QConicalGradient g = make_conic_gradient(rect, m->cx, m->cy, static_cast<double>(m->start_angle_rad));
    g.setStops(build_mask_stops(*m, true)); p.fillRect(rect, g);
  }
  p.restore();
}

bool is_qt_hsl_blend_mode(uint8_t m) noexcept {
  return m == NV_BLEND_MODE_HUE || m == NV_BLEND_MODE_SATURATION || m == NV_BLEND_MODE_COLOR || m == NV_BLEND_MODE_LUMINOSITY;
}

void blend_hsl_onto_qimage(QImage& dst, const QImage& src, QPoint dst_pos, uint8_t mode, qreal opacity) {
  if (dst.isNull() || src.isNull() || opacity <= 0.0 || !is_qt_hsl_blend_mode(mode)) return;
  if (dst.format() != QImage::Format_ARGB32_Premultiplied) dst = dst.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  const QImage spm = src.format() == QImage::Format_ARGB32_Premultiplied ? src : src.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  const float op = static_cast<float>(std::clamp(opacity, 0.0, 1.0));
  const int x0 = std::max(0, dst_pos.x()), y0 = std::max(0, dst_pos.y());
  const int x1 = std::min(dst.width(), dst_pos.x() + spm.width()), y1 = std::min(dst.height(), dst_pos.y() + spm.height());
  auto unpm = [](QRgb px, float a) noexcept -> Rgb3 {
    const float inv = a > 1e-6f ? (1.0f / (a * 255.0f)) : 0.0f;
    return {std::clamp(qRed(px) * inv, 0.0f, 1.0f), std::clamp(qGreen(px) * inv, 0.0f, 1.0f), std::clamp(qBlue(px) * inv, 0.0f, 1.0f)};
  };
  for (int y = y0; y < y1; ++y) {
    auto* dr = reinterpret_cast<QRgb*>(dst.scanLine(y));
    const auto* sr = reinterpret_cast<const QRgb*>(spm.constScanLine(y - dst_pos.y()));
    for (int x = x0; x < x1; ++x) {
      const float sa_raw = static_cast<float>(qAlpha(sr[x - dst_pos.x()])) / 255.0f, sa = sa_raw * op;
      if (sa <= 1e-6f) continue;
      const float da = static_cast<float>(qAlpha(dr[x])) / 255.0f;
      const Rgb3 sc = unpm(sr[x - dst_pos.x()], sa_raw), bc = unpm(dr[x], da);
      const Rgb3 b = mode == NV_BLEND_MODE_HUE ? hsl_set_lum(hsl_set_sat(sc, hsl_sat(bc)), hsl_lum(bc))
                   : mode == NV_BLEND_MODE_SATURATION ? hsl_set_lum(hsl_set_sat(bc, hsl_sat(sc)), hsl_lum(bc))
                   : mode == NV_BLEND_MODE_COLOR ? hsl_set_lum(sc, hsl_lum(bc))
                                                 : hsl_set_lum(bc, hsl_lum(sc));
      auto pm_u8 = [&](int i) -> int {
        const float pm = sa * ((1.0f - da) * sc[i] + da * b[i]) + da * (1.0f - sa) * bc[i];
        return std::clamp<int>(static_cast<int>(std::lround(pm * 255.0f)), 0, 255);
      };
      dr[x] = qRgba(pm_u8(0), pm_u8(1), pm_u8(2), std::clamp<int>(static_cast<int>(std::lround((sa + da * (1.0f - sa)) * 255.0f)), 0, 255));
    }
  }
}

void apply_qt_mask_image_to_image(QImage& img, const QRectF& logical_rect, std::span<const uint8_t> mask_bytes) {
  if (img.isNull() || mask_bytes.empty()) return;
  const auto m = host::decode_mask_image(mask_bytes);
  if (!m.has_value()) return;
  const qreal dpr = img.devicePixelRatio() > 0.0 ? img.devicePixelRatio() : 1.0;
  const QRectF full(0.0, 0.0, static_cast<qreal>(img.width()) / dpr, static_cast<qreal>(img.height()) / dpr);
  QPainter mp(&img);
  mp.setRenderHint(QPainter::Antialiasing, true);
  const bool clip_outside = m->tag != NV_MASK_IMAGE_TAG_CUTOUT || host::cutout_clip_to_box(*m);
  if (clip_outside && (logical_rect.left() > 0.5 || logical_rect.top() > 0.5 ||
                       logical_rect.right() < full.right() - 0.5 || logical_rect.bottom() < full.bottom() - 0.5)) {
    QPainterPath out; out.setFillRule(Qt::OddEvenFill); out.addRect(full); out.addRect(logical_rect);
    mp.setCompositionMode(QPainter::CompositionMode_Clear); mp.fillPath(out, Qt::black);
    mp.setCompositionMode(QPainter::CompositionMode_SourceOver);
  }
  apply_qt_mask_image(mp, logical_rect, mask_bytes);
}

}  // namespace nv::qt
