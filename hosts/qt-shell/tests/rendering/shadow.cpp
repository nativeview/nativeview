// Box shadows through Qt SVG's `feGaussianBlur` masks stretched as nine-patches: the CSS Gaussian
// profile (sigma = blur / 2) at 1x and 2x, outer shadows never under their box and inset ones
// never outside it, the nine-patch equal to one full-size native blur (rounded corners, spread,
// offset, translucent color), seamless edges, and one cached mask per shadow style whatever the
// box's size or position.
#include <nv/qt/paint.hpp>
#include "../helpers.hpp"

#include <QByteArray>
#include <QSvgRenderer>

#include <bit>
#include <cmath>
#include <limits>
#include <vector>

namespace {

using namespace nv::qt;
namespace h = nv::host;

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
      NV_CHECK(std::abs(level(img, x, y) - 255.0 * (1.0 - alpha)) <= 10.0);
    };
    for (const qreal x : {2.0, 10.0, 20.0, 25.0, 29.0}) {
      expect(x, 50.0, cover(x + half, 30.0, 90.0, kSigma) * cover(50.0 + half, 30.0, 70.0, kSigma));
    }
    expect(60.0, 22.0, cover(60.0 + half, 30.0, 90.0, kSigma) * cover(22.0 + half, 30.0, 70.0, kSigma));
    NV_CHECK(level(img, 31.0, 31.0) == 255.0 && level(img, 60.0, 50.0) == 255.0);  // never under the box
    for (const qreal x : {130.0, 135.0, 140.0, 150.0, 160.0}) {
      expect(x, 60.0, 1.0 - cover(x + half, 130.0, 190.0, kSigma) * cover(60.0 + half, 30.0, 90.0, kSigma));
    }
    NV_CHECK(level(img, 127.0, 60.0) == 255.0 && level(img, 160.0, 92.0) == 255.0);  // never outside the box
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
    NV_CHECK(worst <= 4);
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
    NV_CHECK(jumps == 0);
    const int mid = img.pixelColor(static_cast<int>(200.0 * dpr), y).red();
    for (const qreal x : {80.0, 140.0, 260.0, 320.0}) {
      NV_CHECK(std::abs(img.pixelColor(static_cast<int>(x * dpr), y).red() - mid) <= 1);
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
      NV_CHECK(std::abs(level(img, 40.0 - d, 70.0) - level(img, 140.0 + d, 70.0)) <= 2.0);
      NV_CHECK(std::abs(level(img, 90.0, 40.0 - d) - level(img, 90.0, 100.0 + d)) <= 2.0);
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
  for (const qreal y : {40.0, 70.0, 100.0}) NV_CHECK(spikes(QPoint(x0, static_cast<int>(y * kDpr)), QPoint(1, 0), x1 - x0) == 0);
  for (const qreal x : {60.0, 170.0, 280.0}) NV_CHECK(spikes(QPoint(static_cast<int>(x * kDpr), y0), QPoint(0, 1), y1 - y0) == 0);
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
  NV_CHECK(shadow_masks_rendered() == before + 2u);
  for (const QRectF box : {QRectF(10.5, 20.25, 300.0, 200.0), QRectF(250.0, 30.0, 120.0, 90.0), QRectF(0.0, 0.0, 580.0, 380.0)}) {
    paint_outer_shadows(p, box, 8.0, s);
    paint_inset_shadows(p, box, 8.0, s);
  }
  NV_CHECK(shadow_masks_rendered() == before + 2u);
  // The largest blur on a huge box at 2x: one mask, the right coverage.
  const h::BoxShadow huge[] = {{0.0f, 0.0f, 256.0f, 0.0f, h::rgba(0, 0, 0), false}};
  QImage hi = white(300, 300, 2.0);
  QPainter hp(&hi);
  const size_t huge_before = shadow_masks_rendered();
  paint_outer_shadows(hp, QRectF(100.0, 100.0, 5000.0, 5000.0), 0.0, huge);
  QImage scratch = white(300, 300, 2.0);
  QPainter sp(&scratch);
  paint_outer_shadows(sp, QRectF(100.0, 100.0, 9000.0, 7000.0), 0.0, huge);
  NV_CHECK(shadow_masks_rendered() == huge_before + 1u);
  // 5 logical units left of the edge, 100 below its top: ~0.48 x 0.78 coverage of sigma 128.
  NV_CHECK(std::abs(level(hi, 95.0, 200.0) - 255.0 * (1.0 - 0.48 * 0.78)) <= 12.0);
}

void push_u32_le(std::vector<uint8_t>& out, uint32_t v) {
  for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(v >> s));
}

void push_f32_le(std::vector<uint8_t>& out, float f) { push_u32_le(out, std::bit_cast<uint32_t>(f)); }

std::vector<uint8_t> make_diamond_box_shape() {
  std::vector<uint8_t> out;
  push_u32_le(out, 2u);  // TAG_ROUNDED_POLYGON
  push_u32_le(out, 4u);
  const float pts[4][2] = {{0.5f, 0.0f}, {1.0f, 0.5f}, {0.5f, 1.0f}, {0.0f, 0.5f}};
  for (const auto& pt : pts) {
    push_f32_le(out, pt[0]);
    push_f32_le(out, 0.0f);
    push_f32_le(out, pt[1]);
    push_f32_le(out, 0.0f);
    push_f32_le(out, 0.0f);
    push_f32_le(out, 0.0f);
  }
  return out;
}

h::BackgroundFill make_radial_fill(float cx, float cy, float radius, uint32_t inner_rgba, uint32_t outer_rgba) {
  h::BackgroundFill fill{};
  fill.kind = h::BackgroundFill::Kind::Radial;
  fill.center_x = cx;
  fill.center_y = cy;
  fill.radius = radius;
  fill.stops = {{0.0f, inner_rgba}, {1.0f, outer_rgba}};
  return fill;
}

std::vector<uint8_t> make_radial_mask_bytes(uint8_t mode, float cx, float cy, float rx, float ry,
                                            uint32_t inner_rgba, uint32_t outer_rgba) {
  std::vector<uint8_t> out;
  push_u32_le(out, (static_cast<uint32_t>(mode) << 8u) | NV_MASK_IMAGE_TAG_RADIAL);
  push_f32_le(out, cx);
  push_f32_le(out, cy);
  push_f32_le(out, rx);
  push_f32_le(out, ry);
  push_u32_le(out, 2u);
  push_f32_le(out, 0.0f);
  push_u32_le(out, inner_rgba);
  push_f32_le(out, 1.0f);
  push_u32_le(out, outer_rgba);
  return out;
}

QColor sample_logical(const QImage& img, qreal x, qreal y) {
  const qreal dpr = img.devicePixelRatio();
  return img.pixelColor(static_cast<int>(std::floor(x * dpr)), static_cast<int>(std::floor(y * dpr)));
}

/// Elliptical radial gradients (`rx = radius * w/2`, `ry = radius * h/2`), non-zero origins,
/// off-center focal points, `border_shape` fills, extreme aspect ratios, HiDPI, and degenerate cases.
void test_radial_gradient_ellipse_and_edge_cases() {
  const uint32_t kRed = h::rgba(255, 0, 0);
  const uint32_t kBlue = h::rgba(0, 0, 255);

  // 0) Direct unit test on `make_radial_ellipse_brush` transform geometry & degenerate returns.
  {
    const QGradientStops stops{{0.0, qcolor(kRed)}, {1.0, qcolor(kBlue)}};
    const QRectF wide(24.0, 16.0, 240.0, 60.0);
    const auto brush = make_radial_ellipse_brush(wide, 0.25, 0.75, 0.5, 0.5, stops, qcolor(kBlue));
    NV_CHECK(brush.has_value() && brush->gradient() != nullptr);
    const QTransform xf = brush->transform();
    const QPointF c(84.0, 61.0);  // (24 + 0.25*240, 16 + 0.75*60), rx=60, ry=15, r=60
    NV_CHECK(std::abs(xf.m11() - 1.0) < 1e-6 && std::abs(xf.m22() - 0.25) < 1e-6);
    NV_CHECK((xf.map(c) - c).manhattanLength() < 1e-6);
    NV_CHECK((xf.map(QPointF(c.x() + 60.0, c.y())) - QPointF(c.x() + 60.0, c.y())).manhattanLength() < 1e-6);
    NV_CHECK((xf.map(QPointF(c.x(), c.y() - 60.0)) - QPointF(c.x(), c.y() - 15.0)).manhattanLength() < 1e-6);
    const auto sq = make_radial_ellipse_brush(QRectF(0.0, 0.0, 100.0, 100.0), 0.5, 0.5, 1.0, 1.0, stops, qcolor(kBlue));
    NV_CHECK(sq.has_value() && sq->transform().isIdentity());
    NV_CHECK(!make_radial_ellipse_brush(QRectF(0.0, 0.0, 0.0, 80.0), 0.5, 0.5, 1.0, 1.0, stops, qcolor(kBlue)).has_value());
    const auto solid = make_radial_ellipse_brush(wide, 0.5, 0.5, 0.0, 0.0, stops, qcolor(kBlue));
    NV_CHECK(solid.has_value() && solid->style() == Qt::SolidPattern && solid->color() == qcolor(kBlue));
    const auto trans = make_radial_ellipse_brush(wide, 0.5, 0.5, 0.0, 0.0, stops, QColor(Qt::transparent));
    NV_CHECK(trans.has_value() && trans->style() == Qt::SolidPattern && trans->color().alpha() == 0);
  }

  // 0b) Degenerate radial mask (`rx = 0, ry = 0`) under `CompositionMode_DestinationIn`:
  //     transparent final stop (alpha) & black final stop (luminance) must clear destination alpha.
  {
    const auto apply_and_alpha = [](const std::vector<uint8_t>& mask) {
      QImage img(40, 20, QImage::Format_ARGB32_Premultiplied);
      img.fill(Qt::red);
      QPainter p(&img);
      apply_qt_mask_image(p, QRectF(0.0, 0.0, 40.0, 20.0), mask);
      return img.pixelColor(20, 10).alpha();
    };
    NV_CHECK(apply_and_alpha(make_radial_mask_bytes(NV_MASK_MODE_ALPHA, 0.5f, 0.5f, 0.0f, 0.0f,
                                                    h::rgba(255, 255, 255, 255), h::rgba(255, 255, 255, 0))) == 0);
    NV_CHECK(apply_and_alpha(make_radial_mask_bytes(NV_MASK_MODE_ALPHA, 0.5f, 0.5f, 0.0f, 0.0f,
                                                    h::rgba(255, 255, 255, 0), h::rgba(255, 255, 255, 255))) == 255);
    NV_CHECK(apply_and_alpha(make_radial_mask_bytes(NV_MASK_MODE_LUMINANCE, 0.5f, 0.5f, 0.0f, 0.0f,
                                                    h::rgba(255, 255, 255, 255), h::rgba(0, 0, 0, 255))) == 0);
    NV_CHECK(apply_and_alpha(make_radial_mask_bytes(NV_MASK_MODE_LUMINANCE, 0.5f, 0.5f, 0.0f, 0.0f,
                                                    h::rgba(0, 0, 0, 255), h::rgba(255, 255, 255, 255))) == 255);
  }

  // 1) Wide 4:1 box (`320 x 80`): horizontal and vertical half-radius points must both land at t = 0.5.
  for (const qreal dpr : {1.0, 2.0}) {
    BoxVisual v;
    v.background_fill = make_radial_fill(0.5f, 0.5f, 1.0f, kRed, kBlue);
    QImage img = white(320, 80, dpr);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(0.0, 0.0, 320.0, 80.0), v);
    }
    const QColor center = sample_logical(img, 160.0, 40.0);
    const QColor half_h = sample_logical(img, 240.0, 40.0);  // cx + 0.5 * rx (rx = 160)
    const QColor half_v = sample_logical(img, 160.0, 60.0);  // cy + 0.5 * ry (ry = 40)
    const QColor edge_h = sample_logical(img, 319.0, 40.0);
    const QColor edge_v = sample_logical(img, 160.0, 79.0);
    NV_CHECK(center.red() >= 245 && center.blue() <= 10);
    NV_CHECK(std::abs(half_h.red() - 128) <= 8 && std::abs(half_h.blue() - 128) <= 8);
    NV_CHECK(std::abs(half_v.red() - 128) <= 8 && std::abs(half_v.blue() - 128) <= 8);
    NV_CHECK(std::abs(half_h.red() - half_v.red()) <= 6 && std::abs(half_h.blue() - half_v.blue()) <= 6);
    NV_CHECK(edge_h.blue() >= 240 && edge_h.red() <= 15);
    NV_CHECK(edge_v.blue() >= 240 && edge_v.red() <= 15);
  }

  // 2) Tall 1:4 box (`80 x 320`): symmetric ellipse stretched vertically.
  {
    BoxVisual v;
    v.background_fill = make_radial_fill(0.5f, 0.5f, 1.0f, kRed, kBlue);
    QImage img = white(80, 320, 1.0);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(0.0, 0.0, 80.0, 320.0), v);
    }
    const QColor half_h = sample_logical(img, 60.0, 160.0);  // cx + 0.5 * rx (rx = 40)
    const QColor half_v = sample_logical(img, 40.0, 240.0);  // cy + 0.5 * ry (ry = 160)
    NV_CHECK(std::abs(half_h.red() - 128) <= 8 && std::abs(half_v.red() - 128) <= 8);
    NV_CHECK(std::abs(half_h.red() - half_v.red()) <= 6 && std::abs(half_h.blue() - half_v.blue()) <= 6);
  }

  // 3) Non-zero origin + off-center focal `(0.25, 0.75)` + `radius = 0.5` (`rx = 60, ry = 15`).
  {
    BoxVisual v;
    v.background_fill = make_radial_fill(0.25f, 0.75f, 0.5f, kRed, kBlue);
    QImage img = white(300, 100, 1.0);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(24.0, 16.0, 240.0, 60.0), v);
    }
    // Center = (24 + 60, 16 + 45) = (84, 61).
    const QColor center = sample_logical(img, 84.0, 61.0);
    const QColor half_r = sample_logical(img, 114.0, 61.0);  // +30 px = 0.5 * rx
    const QColor half_u = sample_logical(img, 84.0, 53.0);   // -8 px ≈ 0.5 * ry
    const QColor full_r = sample_logical(img, 144.0, 61.0);  // +60 px = rx
    const QColor full_u = sample_logical(img, 84.0, 46.0);   // -15 px = ry
    NV_CHECK(center.red() >= 245 && center.blue() <= 10);
    NV_CHECK(std::abs(half_r.red() - 128) <= 10 && std::abs(half_u.red() - 128) <= 14);
    NV_CHECK(full_r.blue() >= 240 && full_r.red() <= 15);
    NV_CHECK(full_u.blue() >= 240 && full_u.red() <= 15);
  }

  // 4) Non-square `border_shape` (diamond polygon in `240 x 80`) filled with elliptical radial gradient.
  {
    BoxVisual v;
    v.background_fill = make_radial_fill(0.5f, 0.5f, 1.0f, kRed, kBlue);
    v.border_shape_bytes = make_diamond_box_shape();
    QImage img = white(240, 80, 1.0);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(0.0, 0.0, 240.0, 80.0), v);
    }
    const QColor center = sample_logical(img, 120.0, 40.0);
    const QColor half_h = sample_logical(img, 180.0, 40.0);
    const QColor half_v = sample_logical(img, 120.0, 60.0);
    const QColor corner = sample_logical(img, 4.0, 4.0);
    NV_CHECK(center.red() >= 245 && center.blue() <= 10);
    NV_CHECK(std::abs(half_h.red() - 128) <= 8 && std::abs(half_v.red() - 128) <= 8);
    NV_CHECK(std::abs(half_h.red() - half_v.red()) <= 6);
    NV_CHECK(corner.red() == 255 && corner.green() == 255 && corner.blue() == 255);
  }

  // 5) Extreme aspect ratio wide pill (`200 x 20`), `1 x 1`, degenerate `0` size, `radius = 0`, and `NaN`.
  {
    BoxVisual pill;
    pill.radius = 10.0;
    pill.background_fill = make_radial_fill(0.5f, 0.5f, 1.0f, kRed, kBlue);
    QImage img = white(200, 20, 1.0);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(0.0, 0.0, 200.0, 20.0), pill);
    }
    const QColor half_h = sample_logical(img, 150.0, 10.0);
    const QColor half_v = sample_logical(img, 100.0, 15.0);
    NV_CHECK(std::abs(half_h.red() - 128) <= 12 && std::abs(half_v.red() - 128) <= 20);
  }
  {
    BoxVisual zero_r;
    zero_r.background_fill = make_radial_fill(0.5f, 0.5f, 0.0f, kRed, kBlue);
    QImage img = white(40, 20, 1.0);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(0.0, 0.0, 40.0, 20.0), zero_r);
    }
    const QColor px = sample_logical(img, 20.0, 10.0);
    NV_CHECK(px.blue() == 255 && px.red() == 0 && px.green() == 0);
  }
  {
    BoxVisual zero_r_trans;
    zero_r_trans.background_fill = make_radial_fill(0.5f, 0.5f, 0.0f, kRed, h::rgba(0, 0, 255, 0));
    QImage img = white(40, 20, 1.0);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(0.0, 0.0, 40.0, 20.0), zero_r_trans);
    }
    const QColor px = sample_logical(img, 20.0, 10.0);
    NV_CHECK(px.red() == 255 && px.green() == 255 && px.blue() == 255);
  }
  {
    const float kNan = std::numeric_limits<float>::quiet_NaN();
    BoxVisual edge;
    edge.background_fill = make_radial_fill(kNan, kNan, kNan, kRed, kBlue);
    QImage img = white(40, 40, 1.0);
    {
      QPainter p(&img);
      paint_box_background(p, QRectF(0.0, 0.0, 0.0, 40.0), edge);
      paint_box_background(p, QRectF(0.0, 0.0, 40.0, 0.0), edge);
      paint_box_background(p, QRectF(5.0, 5.0, 1.0, 1.0), edge);
      paint_box_background(p, QRectF(10.0, 10.0, 20.0, 20.0), edge);
    }
    NV_CHECK(sample_logical(img, 20.0, 20.0).red() >= 230);
    NV_CHECK(sample_logical(img, 0.0, 0.0).red() == 255 && sample_logical(img, 0.0, 0.0).green() == 255);
  }
}

std::vector<uint8_t> make_star_path_shape(bool non_zero) {
  std::vector<uint8_t> out;
  push_u32_le(out, non_zero ? NV_BOX_SHAPE_TAG_PATH_NONZERO : 7u);
  push_u32_le(out, 6u);
  const float pts[5][2] = {{50.0f, 0.0f}, {80.0f, 100.0f}, {0.0f, 38.0f}, {100.0f, 38.0f}, {20.0f, 100.0f}};
  for (int i = 0; i < 5; ++i) {
    push_u32_le(out, i == 0 ? 0u : 1u);
    push_f32_le(out, 0.0f); push_f32_le(out, pts[i][0]);
    push_f32_le(out, 0.0f); push_f32_le(out, pts[i][1]);
  }
  push_u32_le(out, 4u);
  return out;
}

void test_shape_shadows_nonzero_vs_evenodd_star() {
  const auto nz = make_star_path_shape(true), eo = make_star_path_shape(false);
  const QRectF box(20.0, 20.0, 100.0, 100.0);
  auto paint_star = [&](const std::vector<uint8_t>& shape, h::BoxShadow shadow, bool inset) {
    BoxVisual v;
    v.border_shape_bytes = shape;
    v.shadows = {shadow};
    QImage img = white(160, 140, 1.0);
    QPainter p(&img);
    if (inset) paint_box_inset_shadows(p, box, v);
    else paint_box_outer_shadows(p, box, v);
    return img;
  };
  // Center (70, 72) has winding 2: excluded from NonZero outer shadow, visible in EvenOdd hole.
  const h::BoxShadow outer_sharp{24.0f, 0.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false};
  const h::BoxShadow outer_blur{24.0f, 0.0f, 8.0f, 0.0f, h::rgba(0, 0, 0), false};
  NV_CHECK(level(paint_star(nz, outer_sharp, false), 70.0, 72.0) > 250.0);
  NV_CHECK(level(paint_star(eo, outer_sharp, false), 70.0, 72.0) < 25.0);
  NV_CHECK(level(paint_star(nz, outer_blur, false), 70.0, 72.0) > 250.0);
  NV_CHECK(level(paint_star(eo, outer_blur, false), 70.0, 72.0) < 120.0);

  // Inset shadow: center stays clear inside shifted NonZero hole, fills when hole moves away.
  const h::BoxShadow inset_same{4.0f, 0.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), true};
  const h::BoxShadow inset_far{60.0f, 0.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), true};
  const h::BoxShadow inset_blur{0.0f, 0.0f, 6.0f, 0.0f, h::rgba(0, 0, 0), true};
  NV_CHECK(level(paint_star(nz, inset_same, true), 70.0, 72.0) > 250.0);
  NV_CHECK(level(paint_star(nz, inset_far, true), 70.0, 72.0) < 25.0);
  NV_CHECK(level(paint_star(eo, inset_far, true), 70.0, 72.0) > 250.0);
  NV_CHECK(level(paint_star(nz, inset_blur, true), 70.0, 72.0) > 240.0);
}

}  // namespace

void nv_test_qt_shadows() {
  test_gaussian_profile();
  test_nine_patch_matches_full_blur();
  test_seamless_edges();
  test_symmetric_blur();
  test_inset_seams();
  test_mask_cache_reuse();
  test_radial_gradient_ellipse_and_edge_cases();
  test_shape_shadows_nonzero_vs_evenodd_star();
}
