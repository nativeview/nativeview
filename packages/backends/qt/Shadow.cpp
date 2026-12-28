#include <nv/qt/shadow.hpp>

#include <nv/qt/paint.hpp>

#include <QByteArray>
#include <QSvgRenderer>

#include <algorithm>
#include <array>
#include <cmath>
#include <optional>
#include <utility>
#include <vector>

namespace nv::qt {

namespace {

/// Device pixels of a shadow raster per axis: a larger area rasterizes at a lower resolution
/// (blurred shadows are low-frequency; the image is scaled up when drawn).
constexpr qreal kMaxShadowPixels = 4096.0;
/// Device pixels of standard deviation a mask renders at, at most: a wider blur renders at a lower
/// scale and is drawn scaled up (a Gaussian that wide has no detail a lower resolution loses).
constexpr qreal kMaxMaskSigmaPixels = 8.0;
/// Blurred masks kept per thread (shadows repeat across a UI: a card style is one mask), bounded
/// by count and by pixels (a mask is at most 4096 x 4096; the newest always stays).
constexpr size_t kMaskCacheEntries = 64;
constexpr qsizetype kMaskCachePixels = 16 * 1024 * 1024;  // 64 MiB

/// `s`'s shape for `box` (rounded by `radius`) in `box`'s coordinates, with its corner radius.
std::pair<QRectF, qreal> shadow_shape(const host::BoxShadow& s, const QRectF& box, qreal radius) noexcept {
  const host::BoxShadowShape sh = host::box_shadow_shape(s, static_cast<float>(box.width()),
                                                         static_cast<float>(box.height()), static_cast<float>(radius));
  return {QRectF(box.x() + sh.x, box.y() + sh.y, sh.width, sh.height), sh.radius};
}

/// Device pixels per logical unit of `p` (its device pixel ratio and any scale it paints with,
/// e.g. inside a down-scaled shadow canvas).
qreal device_ratio(const QPainter& p) noexcept {
  const QTransform& t = p.deviceTransform();
  const qreal scale = std::hypot(t.m11(), t.m12());
  return std::isfinite(scale) && scale > 0.0 ? scale : 1.0;
}

/// A blurred shape's mask along one axis. A shape long enough that its middle is out of reach of
/// both corners (radius + 3 sigma) renders shortened to two corners and one constant middle
/// pixel (`corner` > 0) that the nine-patch stretches; a shorter one renders whole.
struct MaskAxis {
  qreal shape = 0.0;  // logical length of the shape inside the mask
  int pixels = 0;     // mask pixels, the blur's 3-sigma margin on both sides included
  int corner = 0;     // pixels of each end slice; 0 when the mask is not stretched
};

MaskAxis mask_axis(qreal length, qreal radius, qreal sigma, qreal scale, bool continuous) noexcept {
  const qreal margin = 3.0 * sigma;
  // Continuous G2 corners extend `1.528665 * r` along each straight edge: keep the 9-patch center
  // slice clear of the G2 clothoid shoulder.
  const qreal eff_r = continuous ? radius * 1.529 : radius;
  const int corner = static_cast<int>(std::ceil((eff_r + 6.0 * sigma) * scale));
  if ((length + 2.0 * margin) * scale >= 2.0 * corner + 1.0) {
    return {(2.0 * corner + 1.0) / scale - 2.0 * margin, 2 * corner + 1, corner};
  }
  return {length, std::max(1, static_cast<int>(std::ceil((length + 2.0 * margin) * scale))), 0};
}

/// One axis of the nine-patch: the mask's pixel boundaries and the logical ones they cover.
struct PatchAxis {
  int spans = 1;
  std::array<qreal, 4> src{};
  std::array<qreal, 4> dst{};
};

PatchAxis patch_axis(const MaskAxis& a, qreal start, qreal end, qreal scale) noexcept {
  if (a.corner == 0) return {1, {0.0, static_cast<qreal>(a.pixels)}, {start, start + a.pixels / scale}};
  const qreal c = a.corner;
  return {3, {0.0, c, c + 1.0, 2.0 * c + 1.0}, {start, start + c / scale, end - c / scale, end}};
}

struct MaskKey {
  qreal width, height, radius, sigma, scale;  // logical shape in the mask, device pixels per unit
  uint32_t color;
  bool inset;
  bool continuous;
  friend bool operator==(const MaskKey&, const MaskKey&) noexcept = default;
};

struct MaskEntry {
  MaskKey key;
  QImage image;
};

/// Most recently used first.
thread_local std::vector<MaskEntry> t_masks;
thread_local size_t t_masks_rendered = 0;

/// SVG path data of `path` (Qt's own rounded-rect geometry, so the blurred and the crisp shape
/// never disagree).
QByteArray svg_path_data(const QPainterPath& path) {
  QByteArray d;
  for (int i = 0; i < path.elementCount(); ++i) {
    const QPainterPath::Element e = path.elementAt(i);
    d += e.isMoveTo() ? "M" : e.isLineTo() ? "L" : e.isCurveTo() ? "C" : " ";
    d += QByteArray::number(e.x, 'f', 3) + ' ' + QByteArray::number(e.y, 'f', 3);
  }
  return d;
}

/// Opaque coverage of `shape` (device pixels) blurred by a Gaussian of `sigma` device pixels:
/// rendered by Qt SVG's `feGaussianBlur` (SVG 1.1 three-box approximation, in device pixels).
QImage blurred_coverage(QSize pixels, const QPainterPath& shape, qreal sigma) {
  const QByteArray w = QByteArray::number(pixels.width()), h = QByteArray::number(pixels.height());
  const char* fill_rule = shape.fillRule() == Qt::OddEvenFill ? "evenodd" : "nonzero";
  const QByteArray svg = "<svg xmlns='http://www.w3.org/2000/svg' width='" + w + "' height='" + h + "' viewBox='0 0 " +
                         w + ' ' + h + "'><filter id='b' filterUnits='userSpaceOnUse' x='0' y='0' width='" + w +
                         "' height='" + h + "'><feGaussianBlur stdDeviation='" + QByteArray::number(sigma, 'f', 4) +
                         "'/></filter><path fill-rule='" + fill_rule + "' filter='url(#b)' d='" +
                         svg_path_data(shape) + "'/></svg>";
  QSvgRenderer renderer(svg);
  QImage image(pixels, QImage::Format_ARGB32_Premultiplied);
  if (!renderer.isValid() || image.isNull()) return {};
  image.fill(Qt::transparent);
  QPainter p(&image);
  renderer.render(&p, QRectF(QPointF(), QSizeF(pixels)));
  return image;
}

/// The cached mask of `key`: the blurred shape in its color, or for `inset` its color everywhere
/// the blurred shape does not cover.
QImage shadow_mask(const MaskKey& key, QSize pixels) {
  const auto hit = std::ranges::find(t_masks, key, &MaskEntry::key);
  if (hit != t_masks.end()) {
    std::rotate(t_masks.begin(), hit, hit + 1);
    return t_masks.front().image;
  }
  const qreal margin = 3.0 * key.sigma * key.scale;
  const QRectF shape(margin, margin, key.width * key.scale, key.height * key.scale);
  const uint8_t curve = key.continuous ? NV_CORNER_CURVE_CONTINUOUS : NV_CORNER_CURVE_CIRCULAR;
  QImage coverage = blurred_coverage(pixels, rounded_path(shape, key.radius * key.scale, curve), key.sigma * key.scale);
  if (coverage.isNull()) return {};
  const QColor color = qcolor(key.color);
  QImage mask;
  if (key.inset) {
    mask = QImage(pixels, QImage::Format_ARGB32_Premultiplied);
    if (mask.isNull()) return {};
    mask.fill(color);
    QPainter p(&mask);
    p.setCompositionMode(QPainter::CompositionMode_DestinationOut);
    p.drawImage(0, 0, coverage);
  } else {
    mask = std::move(coverage);
    QPainter p(&mask);
    p.setCompositionMode(QPainter::CompositionMode_SourceIn);
    p.fillRect(mask.rect(), color);
  }
  ++t_masks_rendered;
  t_masks.insert(t_masks.begin(), MaskEntry{key, mask});
  qsizetype kept = 0;
  const auto over = std::ranges::find_if(t_masks, [&kept](const MaskEntry& e) {
    kept += static_cast<qsizetype>(e.image.width()) * e.image.height();
    return kept > kMaskCachePixels;
  });
  t_masks.erase(std::max(over, t_masks.begin() + 1), t_masks.end());
  if (t_masks.size() > kMaskCacheEntries) t_masks.pop_back();
  return mask;
}

/// Paints `shape` (rounded by `radius`) blurred by `sigma` logical units in `color` (or, `inset`,
/// the color around it) as a nine-patch of its cached mask. Returns the logical rect the mask
/// covers (beyond it the shape's color is 0, or for `inset` full), nothing when it cannot render.
std::optional<QRectF> paint_blurred(QPainter& p, const QRectF& shape, qreal radius, qreal sigma, uint32_t color,
                                    bool inset, bool continuous) {
  const qreal r = std::clamp(radius, 0.0, std::min(shape.width(), shape.height()) * 0.5);
  const qreal eff_r = continuous ? r * 1.529 : r;
  const qreal scale = std::min(
      {device_ratio(p), kMaxMaskSigmaPixels / sigma, (kMaxShadowPixels - 4.0) / (2.0 * (eff_r + 6.0 * sigma))});
  if (!std::isfinite(scale) || !(scale > 0.0)) return std::nullopt;
  const MaskAxis ax = mask_axis(shape.width(), r, sigma, scale, continuous);
  const MaskAxis ay = mask_axis(shape.height(), r, sigma, scale, continuous);
  const QImage mask = shadow_mask(MaskKey{ax.shape, ay.shape, r, sigma, scale, color, inset, continuous},
                                  QSize(ax.pixels, ay.pixels));
  if (mask.isNull()) return std::nullopt;
  const qreal margin = 3.0 * sigma;
  const PatchAxis px = patch_axis(ax, shape.left() - margin, shape.right() + margin, scale);
  const PatchAxis py = patch_axis(ay, shape.top() - margin, shape.bottom() + margin, scale);
  p.save();
  // Aliased slices partition the pixels exactly: antialiased edges would double-blend the seams.
  p.setRenderHint(QPainter::Antialiasing, false);
  p.setRenderHint(QPainter::SmoothPixmapTransform, true);
  for (int i = 0; i < px.spans; ++i) {
    for (int j = 0; j < py.spans; ++j) {
      const QRectF dst(QPointF(px.dst[i], py.dst[j]), QPointF(px.dst[i + 1], py.dst[j + 1]));
      const QRectF src(QPointF(px.src[i], py.src[j]), QPointF(px.src[i + 1], py.src[j + 1]));
      p.drawImage(dst, mask, src);
    }
  }
  p.restore();
  return QRectF(QPointF(px.dst[0], py.dst[0]), QPointF(px.dst[px.spans], py.dst[py.spans]));
}

/// Paints `path` blurred by `sigma` logical units in `color`, or for `inset` the color everywhere
/// around the blurred `path` within `area`. Arbitrary shapes have no nine-patch: the blur renders
/// once over the path's (or `area`'s) bounds, at most `kMaxShadowPixels` per axis.
bool paint_blurred_path(QPainter& p, const QPainterPath& path, qreal sigma, uint32_t color, bool inset,
                        const QRectF& area = {}) {
  const qreal margin = 3.0 * sigma;
  const QRectF bounds =
      inset ? area.adjusted(-1.0, -1.0, 1.0, 1.0) : path.boundingRect().adjusted(-margin, -margin, margin, margin);
  if (!(bounds.width() > 0.0) || !(bounds.height() > 0.0)) return false;
  const qreal scale = std::min({device_ratio(p), kMaxShadowPixels / bounds.width(), kMaxShadowPixels / bounds.height()});
  if (!std::isfinite(scale) || !(scale > 0.0)) return false;
  const QSize pixels(static_cast<int>(std::ceil(bounds.width() * scale)), static_cast<int>(std::ceil(bounds.height() * scale)));
  QTransform to_pixels;
  to_pixels.scale(scale, scale);
  to_pixels.translate(-bounds.left(), -bounds.top());
  QImage coverage = blurred_coverage(pixels, to_pixels.map(path), sigma * scale);
  if (coverage.isNull()) return false;
  QImage mask;
  if (inset) {
    mask = QImage(pixels, QImage::Format_ARGB32_Premultiplied);
    if (mask.isNull()) return false;
    mask.fill(qcolor(color));
    QPainter mp(&mask);
    mp.setCompositionMode(QPainter::CompositionMode_DestinationOut);
    mp.drawImage(0, 0, coverage);
  } else {
    mask = std::move(coverage);
    QPainter mp(&mask);
    mp.setCompositionMode(QPainter::CompositionMode_SourceIn);
    mp.fillRect(mask.rect(), qcolor(color));
  }
  p.save();
  p.setRenderHint(QPainter::SmoothPixmapTransform, true);
  p.drawImage(QRectF(bounds.topLeft(), QSizeF(pixels.width() / scale, pixels.height() / scale)), mask);
  p.restore();
  return true;
}

/// Outer shadows of a `border_shape` box: the shape grown by the spread, offset and blurred,
/// never under the shape itself.
void paint_outer_shape_shadows(QPainter& p, const QRectF& box, std::span<const uint8_t> shape,
                               std::span<const host::BoxShadow> shadows) {
  const QPainterPath body = box_shape_path(box, shape, 0.0f);
  if (body.isEmpty()) return;
  for (auto it = shadows.rbegin(); it != shadows.rend(); ++it) {
    const host::BoxShadow& s = *it;
    if (!paints_box_shadow(s, false)) continue;
    const QPainterPath cast = box_shape_path(box, shape, -s.spread_radius).translated(s.offset_x, s.offset_y);
    if (cast.isEmpty()) continue;
    const qreal sigma = s.blur_radius * host::kBoxShadowSigmaPerBlur;
    const qreal reach = s.blur_radius * host::kBoxShadowExtentPerBlur + 1.0;
    QPainterPath outside;
    outside.addRect(cast.boundingRect().adjusted(-reach, -reach, reach, reach).united(box));
    outside = outside.subtracted(body);
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setClipPath(outside, Qt::IntersectClip);
    if (!(sigma > 0.0) || !paint_blurred_path(p, cast, sigma, s.color, false)) p.fillPath(cast, qcolor(s.color));
    p.restore();
  }
}

/// Inset shadows of a `border_shape` box, cast into its padding shape (`border_width` inset).
void paint_inset_shape_shadows(QPainter& p, const QRectF& box, std::span<const uint8_t> shape, qreal border_width,
                               std::span<const host::BoxShadow> shadows) {
  const QPainterPath padding = box_shape_path(box, shape, static_cast<float>(border_width));
  if (padding.isEmpty()) return;
  for (auto it = shadows.rbegin(); it != shadows.rend(); ++it) {
    const host::BoxShadow& s = *it;
    if (!paints_box_shadow(s, true)) continue;
    const QPainterPath hole = box_shape_path(box, shape, static_cast<float>(border_width + s.spread_radius))
                                  .translated(s.offset_x, s.offset_y);
    const qreal sigma = s.blur_radius * host::kBoxShadowSigmaPerBlur;
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setClipPath(padding, Qt::IntersectClip);
    if (hole.isEmpty() || !(sigma > 0.0) || !paint_blurred_path(p, hole, sigma, s.color, true, box)) {
      QPainterPath solid;
      solid.addRect(box);
      if (!hole.isEmpty()) solid = solid.subtracted(hole);
      p.fillPath(solid, qcolor(s.color));
    }
    p.restore();
  }
}

}  // namespace

void paint_box_outer_shadows(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (v.has_border_shape()) paint_outer_shape_shadows(p, box, v.border_shape_bytes, v.shadows);
  else paint_outer_shadows(p, box, v.radius, v.shadows, v.corner_curve);
}

void paint_box_inset_shadows(QPainter& p, const QRectF& box, const BoxVisual& v) {
  // CSS: inset shadows are cast inside the padding box (the border box minus the border).
  const qreal bw = std::min<qreal>(v.resolved_borders.uniform_width(), std::min(box.width(), box.height()) * 0.5);
  if (v.has_border_shape()) paint_inset_shape_shadows(p, box, v.border_shape_bytes, bw, v.shadows);
  else paint_inset_shadows(p, box.adjusted(bw, bw, -bw, -bw), std::max(0.0, v.radius - bw), v.shadows, v.corner_curve);
}

size_t shadow_masks_rendered() noexcept { return t_masks_rendered; }

ShadowCanvas shadow_canvas(QSizeF size, qreal dpr) {
  if (!(size.width() > 0.0) || !(size.height() > 0.0) || !std::isfinite(dpr) || dpr <= 0.0) return {};
  const qreal scale = std::min({dpr, kMaxShadowPixels / size.width(), kMaxShadowPixels / size.height()});
  if (!(scale > 0.0)) return {};
  const auto px = [&](qreal logical) {
    return static_cast<int>(std::clamp(std::ceil(logical * scale), 1.0, kMaxShadowPixels));
  };
  QImage img(px(size.width()), px(size.height()), QImage::Format_ARGB32_Premultiplied);
  if (img.isNull()) return {};
  img.fill(Qt::transparent);
  return {std::move(img), scale};
}

QMarginsF outer_shadow_margins(std::span<const host::BoxShadow> shadows) noexcept {
  QMarginsF m;
  for (const host::BoxShadow& s : shadows) {
    if (!paints_box_shadow(s, false)) continue;
    const qreal reach = s.blur_radius * host::kBoxShadowExtentPerBlur + s.spread_radius;
    m.setLeft(std::max(m.left(), reach - s.offset_x));
    m.setRight(std::max(m.right(), reach + s.offset_x));
    m.setTop(std::max(m.top(), reach - s.offset_y));
    m.setBottom(std::max(m.bottom(), reach + s.offset_y));
  }
  return QMarginsF(std::ceil(m.left()), std::ceil(m.top()), std::ceil(m.right()), std::ceil(m.bottom()));
}

void paint_outer_shadows(QPainter& p, const QRectF& box, qreal radius, std::span<const host::BoxShadow> shadows,
                         uint8_t corner_curve) {
  const bool continuous = corner_curve == NV_CORNER_CURVE_CONTINUOUS;
  const QPainterPath body = rounded_path(box, radius, corner_curve);
  for (auto it = shadows.rbegin(); it != shadows.rend(); ++it) {  // the first shadow paints on top
    const host::BoxShadow& s = *it;
    if (!paints_box_shadow(s, false)) continue;
    const auto [shape, shape_radius] = shadow_shape(s, box, radius);
    if (shape.width() <= 0.0 || shape.height() <= 0.0) continue;
    const qreal reach = s.blur_radius * host::kBoxShadowExtentPerBlur + 1.0;
    QPainterPath outside;  // everything around the box (the body is a hole: odd-even)
    outside.setFillRule(Qt::OddEvenFill);
    outside.addRect(shape.adjusted(-reach, -reach, reach, reach).united(box));
    outside.addPath(body);
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setClipPath(outside, Qt::IntersectClip);
    const qreal sigma = s.blur_radius * host::kBoxShadowSigmaPerBlur;
    if (sigma > 0.0) {
      (void)paint_blurred(p, shape, shape_radius, sigma, s.color, false, continuous && shape_radius > 0.0);
    } else {
      p.fillPath(rounded_path(shape, shape_radius, corner_curve), qcolor(s.color));
    }
    p.restore();
  }
}

void paint_inset_shadows(QPainter& p, const QRectF& box, qreal radius, std::span<const host::BoxShadow> shadows,
                         uint8_t corner_curve) {
  if (box.width() <= 0.0 || box.height() <= 0.0) return;
  const bool continuous = corner_curve == NV_CORNER_CURVE_CONTINUOUS;
  const QPainterPath clip = rounded_path(box, radius, corner_curve);
  for (auto it = shadows.rbegin(); it != shadows.rend(); ++it) {  // the first shadow paints on top
    const host::BoxShadow& s = *it;
    if (!paints_box_shadow(s, true)) continue;
    const auto [hole, hole_radius] = shadow_shape(s, box, radius);
    const qreal sigma = s.blur_radius * host::kBoxShadowSigmaPerBlur;
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setClipPath(clip, Qt::IntersectClip);
    QPainterPath solid;  // the shadow's full color: the box minus the (blurred) hole
    solid.addRect(box);
    if (hole.width() > 0.0 && hole.height() > 0.0) {
      if (sigma > 0.0) {
        const std::optional<QRectF> covered =
            paint_blurred(p, hole, hole_radius, sigma, s.color, true, continuous && hole_radius > 0.0);
        if (!covered) {
          p.restore();
          continue;
        }
        QPainterPath mask;
        mask.addRect(*covered);
        solid = solid.subtracted(mask);
        p.setRenderHint(QPainter::Antialiasing, false);  // meets the aliased mask edge seamlessly
      } else {
        solid = solid.subtracted(rounded_path(hole, hole_radius, corner_curve));
      }
    }
    p.fillPath(solid, qcolor(s.color));
    p.restore();
  }
}

}  // namespace nv::qt
