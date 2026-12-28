// CSS `box-shadow` painting for the Widgets and Quick hosts. Qt draws every pixel: a shadow's
// blurred rounded-rect coverage mask is rendered once by Qt SVG's `feGaussianBlur` (the SVG / CSS
// Gaussian, `stdDeviation = blur / 2`), cached per (shape, radius, blur, color, scale), and
// stretched over the shadow as a nine-patch by `QPainter`, so a box's size never re-blurs.
#pragma once

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/core_resources.hpp>

#include <QImage>
#include <QMarginsF>
#include <QPainter>
#include <QRectF>
#include <QSizeF>

#include <cstddef>
#include <span>

namespace nv::qt {

struct BoxVisual;

/// A cleared premultiplied canvas for a shadow of logical `size` wanted at `dpr` device pixels per
/// unit: at most 4096 device pixels per axis (a larger area gets a lower `scale`). Paint into it
/// with `QPainter::scale(scale, scale)` (never through a device pixel ratio: QPainter treats one
/// below 1 as 1) and draw it into a logical target rect.
struct ShadowCanvas {
  QImage image;       // null when `size` is empty or the allocation fails
  qreal scale = 0.0;  // device pixels per logical unit, at most `dpr`

  /// Exact 1:1 logical rect covered by `image` when anchored at `top_left` (never stretches
  /// `ceil`-padded edge pixels into a smaller logical box).
  [[nodiscard]] QRectF logical_rect(QPointF top_left) const noexcept {
    return scale > 0.0 ? QRectF(top_left, QSizeF(image.width() / scale, image.height() / scale)) : QRectF();
  }
};
[[nodiscard]] ShadowCanvas shadow_canvas(QSizeF size, qreal dpr);

/// A shadow that paints: of the wanted kind (`inset` or outer) and not fully transparent.
[[nodiscard]] constexpr bool paints_box_shadow(const host::BoxShadow& s, bool inset) noexcept {
  return s.inset == inset && (s.color >> 24u) != 0u;
}

/// How far the outer shadows reach beyond the box on each side (offset, spread, 3 sigma of blur).
[[nodiscard]] QMarginsF outer_shadow_margins(std::span<const host::BoxShadow> shadows) noexcept;

/// Paints the outer shadows of `box` (CSS: offset, spread, Gaussian blur of `blur / 2`, never
/// under the box itself; the first shadow on top).
void paint_outer_shadows(QPainter& p, const QRectF& box, qreal radius, std::span<const host::BoxShadow> shadows,
                         uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR);

/// Paints the inset shadows cast into the padding box `box` (rounded by `radius`), clipped to it.
void paint_inset_shadows(QPainter& p, const QRectF& box, qreal radius, std::span<const host::BoxShadow> shadows,
                         uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR);

/// Outer shadows of a box: along its `border_shape` when it has one, else its rounded rect.
void paint_box_outer_shadows(QPainter& p, const QRectF& box, const BoxVisual& v);

/// Inset shadows of a box cast into its padding box/shape (the border box minus the border).
void paint_box_inset_shadows(QPainter& p, const QRectF& box, const BoxVisual& v);

/// Blurred masks rendered so far on this thread (a cache miss renders one; tests pin reuse).
[[nodiscard]] size_t shadow_masks_rendered() noexcept;

}  // namespace nv::qt
