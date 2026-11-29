// Box shadows through Qt SVG's `feGaussianBlur` masks stretched as nine-patches: the CSS Gaussian
// profile (sigma = blur / 2) at 1x and 2x, outer shadows never under their box and inset ones
// never outside it, the nine-patch equal to one full-size native blur (rounded corners, spread,
// offset, translucent color), seamless edges, and one cached mask per shadow style whatever the
// box's size or position.
#include "NveQtPaint.hpp"
#include "qt_test_helpers.hpp"

#include <QByteArray>
#include <QSvgRenderer>

#include <cmath>

namespace {

using namespace nve::qt;
namespace h = nve::host;

QImage white(int w, int h, qreal dpr) {
  QImage img(static_cast<int>(w * dpr), static_cast<int>(h * dpr), QImage::Format_ARGB32_Premultiplied);
  img.setDevicePixelRatio(dpr);
  img.fill(Qt::white);
  return img;
}

/// Gray level at logical `(x, y)` of a black shadow on white (sampled at the device pixel there).
double level(const QImage& img, qreal x, qreal y) {
  const qreal dpr = img.devicePixelRatio();
  return img.pixelColor(static_cast<int>(x * dpr), static_cast<int>(y * dpr)).redF() * 255.0;
}

/// A blurred `[lo, hi]` span's coverage at `p` (Gaussian of `sigma`).
double cover(double p, double lo, double hi, double sigma) {
  const auto phi = [sigma](double z) { return 0.5 * std::erfc(-z / (sigma * std::sqrt(2.0))); };
  return phi(p - lo) - phi(p - hi);
}

void test_gaussian_profile() {
  const h::BoxShadow outer[] = {{0.0f, 0.0f, 20.0f, 0.0f, h::rgba(0, 0, 0), false}};
  const h::BoxShadow inset[] = {{0.0f, 0.0f, 20.0f, 0.0f, h::rgba(0, 0, 0), true}};
  constexpr double kSigma = 10.0;
  for (const qreal dpr : {1.0, 2.0}) {
    QImage img = white(220, 120, dpr);
    {
      QPainter p(&img);
      paint_outer_shadows(p, QRectF(30.0, 30.0, 60.0, 40.0), 0.0, outer);  // reaches 3 sigma: x 0 .. 120
      paint_inset_shadows(p, QRectF(130.0, 30.0, 60.0, 60.0), 0.0, inset);
    }
    const double half = 0.5 / dpr;  // the sampled device pixel's center
    const auto expect = [&](qreal x, qreal y, double alpha) {
      NVE_CHECK(std::abs(level(img, x, y) - 255.0 * (1.0 - alpha)) <= 10.0);
    };
    for (const qreal x : {2.0, 10.0, 20.0, 25.0, 29.0}) {
      expect(x, 50.0, cover(x + half, 30.0, 90.0, kSigma) * cover(50.0 + half, 30.0, 70.0, kSigma));
    }
    expect(60.0, 22.0, cover(60.0 + half, 30.0, 90.0, kSigma) * cover(22.0 + half, 30.0, 70.0, kSigma));
    NVE_CHECK(level(img, 31.0, 31.0) == 255.0 && level(img, 60.0, 50.0) == 255.0);  // never under the box
    for (const qreal x : {130.0, 135.0, 140.0, 150.0, 160.0}) {
      expect(x, 60.0, 1.0 - cover(x + half, 130.0, 190.0, kSigma) * cover(60.0 + half, 30.0, 90.0, kSigma));
    }
    NVE_CHECK(level(img, 127.0, 60.0) == 255.0 && level(img, 160.0, 92.0) == 255.0);  // never outside the box
  }
}

/// The nine-patch (shortened, possibly down-scaled mask) equals one full-size Qt SVG blur of the
/// whole shadow shape, clipped out of the box as CSS paints it.
void test_nine_patch_matches_full_blur() {
  struct Case {
    QRectF box;
    qreal radius;
    h::BoxShadow shadow;
  };
  const Case cases[] = {
      {QRectF(40.0, 30.0, 200.0, 100.0), 16.0, {6.0, 8.0, 24.0, 4.0, h::rgba(200, 0, 0, 128), false}},
      {QRectF(40.0, 40.0, 30.0, 140.0), 0.0, {0.0, 0.0, 12.0, -2.0, h::rgba(0, 0, 0, 255), false}},  // narrow: 3-patch
      {QRectF(50.0, 50.0, 180.0, 120.0), 40.0, {0.0, 0.0, 40.0, 0.0, h::rgba(0, 0, 255, 200), false}},  // downscaled
  };
  for (const Case& c : cases) {
    QImage got = white(280, 220, 1.0);
    {
      QPainter p(&got);
      paint_outer_shadows(p, c.box, c.radius, std::span(&c.shadow, 1u));
    }
    const qreal spread = c.shadow.spread_radius;
    const QRectF shape = c.box.translated(c.shadow.offset_x, c.shadow.offset_y).adjusted(-spread, -spread, spread, spread);
    const qreal r = c.radius > 0.0 ? c.radius + spread : 0.0;
    const QColor color = qcolor(c.shadow.color);
    const QByteArray svg =
        QStringLiteral(
            "<svg xmlns='http://www.w3.org/2000/svg' width='280' height='220' viewBox='0 0 280 220'>"
            "<filter id='b' filterUnits='userSpaceOnUse' x='0' y='0' width='280' height='220'>"
            "<feGaussianBlur stdDeviation='%1'/></filter><rect x='%2' y='%3' width='%4' height='%5' rx='%6' "
            "fill='%7' fill-opacity='%8' filter='url(#b)'/></svg>")
            .arg(c.shadow.blur_radius / 2.0)
            .arg(shape.x())
            .arg(shape.y())
            .arg(shape.width())
            .arg(shape.height())
            .arg(r)
            .arg(color.name())
            .arg(color.alphaF())
            .toUtf8();
    QImage layer(280, 220, QImage::Format_ARGB32_Premultiplied);
    layer.fill(Qt::transparent);
    {
      QPainter p(&layer);
      QSvgRenderer(svg).render(&p, QRectF(0.0, 0.0, 280.0, 220.0));
    }
    QImage want = white(280, 220, 1.0);
    {
      QPainter p(&want);
      QPainterPath outside;
      outside.addRect(QRectF(0.0, 0.0, 280.0, 220.0));
      p.setRenderHint(QPainter::Antialiasing, true);
      p.setClipPath(outside.subtracted(rounded_path(c.box, c.radius)));
      p.drawImage(0, 0, layer);
    }
    // The box's antialiased outline is clip coverage, not blur: skipped.
    const QPainterPath edge_out = rounded_path(c.box.adjusted(-1.0, -1.0, 1.0, 1.0), c.radius > 0.0 ? c.radius + 1.0 : 0.0);
    const QPainterPath edge_in = rounded_path(c.box.adjusted(1.0, 1.0, -1.0, -1.0), std::max(0.0, c.radius - 1.0));
    int worst = 0;
    for (int y = 0; y < 220; ++y) {
      for (int x = 0; x < 280; ++x) {
        const QColor a = got.pixelColor(x, y), b = want.pixelColor(x, y);
        const QPointF at(x + 0.5, y + 0.5);
        if (edge_out.contains(at) && !edge_in.contains(at)) continue;
        worst = std::max({worst, std::abs(a.red() - b.red()), std::abs(a.green() - b.green()),
                          std::abs(a.blue() - b.blue())});
      }
    }
    NVE_CHECK(worst <= 4);
  }
}

/// Along a long edge the stretched middle is constant and the slices meet without a seam.
void test_seamless_edges() {
  const h::BoxShadow s[] = {{0.0f, 0.0f, 16.0f, 0.0f, h::rgba(0, 0, 0), false}};
  for (const qreal dpr : {1.0, 1.5, 2.0}) {
    QImage img = white(400, 100, dpr);
    {
      QPainter p(&img);
      paint_outer_shadows(p, QRectF(20.3, 10.0, 360.4, 40.0), 12.0, s);
    }
    const int y = static_cast<int>(56.0 * dpr);  // 6 below the box
    int previous = img.pixelColor(0, y).red(), jumps = 0;
    for (int x = 1; x < img.width(); ++x) {
      const int v = img.pixelColor(x, y).red();
      jumps += std::abs(v - previous) > 6 ? 1 : 0;
      previous = v;
    }
    NVE_CHECK(jumps == 0);
    const int mid = img.pixelColor(static_cast<int>(200.0 * dpr), y).red();
    for (const qreal x : {80.0, 140.0, 260.0, 320.0}) {
      NVE_CHECK(std::abs(img.pixelColor(static_cast<int>(x * dpr), y).red() - mid) <= 1);
    }
  }
}

/// The blur is centered: an even box-blur window (blur 8 at 1x: sigma 4, window 8) must not shift
/// the shadow, so both sides of a symmetric box match.
void test_symmetric_blur() {
  const h::BoxShadow s[] = {{0.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), false}};
  for (const qreal dpr : {1.0, 2.0}) {
    QImage img = white(180, 140, dpr);
    {
      QPainter p(&img);
      paint_outer_shadows(p, QRectF(40.0, 40.0, 100.0, 60.0), 0.0, s);
    }
    const qreal step = 1.0 / dpr;
    for (int k = 0; k < 14; ++k) {
      const qreal d = (k + 0.5) * step;  // device pixel centers at distance d outside each edge
      NVE_CHECK(std::abs(level(img, 40.0 - d, 70.0) - level(img, 140.0 + d, 70.0)) <= 2.0);
      NVE_CHECK(std::abs(level(img, 90.0, 40.0 - d) - level(img, 90.0, 100.0 + d)) <= 2.0);
    }
  }
}

/// Inset shadows meet their solid part (beyond the blurred hole's reach) without a seam at a
/// fractional box and device pixel ratio: no one-pixel spike (second difference) along any line.
void test_inset_seams() {
  const h::BoxShadow s[] = {{10.0f, 6.0f, 16.0f, 20.0f, h::rgba(0, 0, 0, 200), true}};
  constexpr qreal kDpr = 1.5;
  QImage img = white(340, 150, kDpr);
  {
    QPainter p(&img);
    p.setRenderHint(QPainter::Antialiasing, true);
    paint_inset_shadows(p, QRectF(20.3, 10.7, 300.4, 120.2), 6.0, s);
  }
  const auto spikes = [&img](QPoint from, QPoint step, int count) {
    int out = 0;
    for (int i = 1; i + 1 < count; ++i) {
      const auto at = [&](int k) { return img.pixelColor(from + step * k).red(); };
      out += std::abs(at(i - 1) - 2 * at(i) + at(i + 1)) > 4 ? 1 : 0;
    }
    return out;
  };
  const int x0 = static_cast<int>(22.0 * kDpr), x1 = static_cast<int>(318.0 * kDpr);
  const int y0 = static_cast<int>(12.0 * kDpr), y1 = static_cast<int>(129.0 * kDpr);
  for (const qreal y : {40.0, 70.0, 100.0}) NVE_CHECK(spikes(QPoint(x0, static_cast<int>(y * kDpr)), QPoint(1, 0), x1 - x0) == 0);
  for (const qreal x : {60.0, 170.0, 280.0}) NVE_CHECK(spikes(QPoint(static_cast<int>(x * kDpr), y0), QPoint(0, 1), y1 - y0) == 0);
}

/// One mask per shadow style: other box sizes (stretched), positions, and repaints reuse it.
void test_mask_cache_reuse() {
  const h::BoxShadow s[] = {{0.0f, 3.0f, 21.0f, 1.0f, h::rgba(10, 20, 30, 140), false},
                            {0.0f, 0.0f, 21.0f, 2.0f, h::rgba(10, 20, 30, 140), true}};
  QImage img = white(600, 400, 1.0);
  QPainter p(&img);
  const size_t before = shadow_masks_rendered();
  paint_outer_shadows(p, QRectF(100.0, 100.0, 120.0, 90.0), 8.0, s);
  paint_inset_shadows(p, QRectF(100.0, 100.0, 120.0, 90.0), 8.0, s);
  NVE_CHECK(shadow_masks_rendered() == before + 2u);
  for (const QRectF box : {QRectF(10.5, 20.25, 300.0, 200.0), QRectF(250.0, 30.0, 120.0, 90.0), QRectF(0.0, 0.0, 580.0, 380.0)}) {
    paint_outer_shadows(p, box, 8.0, s);
    paint_inset_shadows(p, box, 8.0, s);
  }
  NVE_CHECK(shadow_masks_rendered() == before + 2u);
  // The largest blur on a huge box at 2x: one mask, the right coverage.
  const h::BoxShadow huge[] = {{0.0f, 0.0f, 256.0f, 0.0f, h::rgba(0, 0, 0), false}};
  QImage hi = white(300, 300, 2.0);
  QPainter hp(&hi);
  const size_t huge_before = shadow_masks_rendered();
  paint_outer_shadows(hp, QRectF(100.0, 100.0, 5000.0, 5000.0), 0.0, huge);
  QImage scratch = white(300, 300, 2.0);
  QPainter sp(&scratch);
  paint_outer_shadows(sp, QRectF(100.0, 100.0, 9000.0, 7000.0), 0.0, huge);
  NVE_CHECK(shadow_masks_rendered() == huge_before + 1u);
  // 5 logical units left of the edge, 100 below its top: ~0.48 x 0.78 coverage of sigma 128.
  NVE_CHECK(std::abs(level(hi, 95.0, 200.0) - 255.0 * (1.0 - 0.48 * 0.78)) <= 12.0);
}

}  // namespace

void nve_test_qt_shadows() {
  test_gaussian_profile();
  test_nine_patch_matches_full_blur();
  test_seamless_edges();
  test_symmetric_blur();
  test_inset_seams();
  test_mask_cache_reuse();
}
