// Windows-only `nve.svg` Direct2D pixels: the shared cross-host fixture painted through
// `ID2D1PathGeometry` (fill modes, quadratic / cubic segments, round strokes, meet aspect, tint,
// hostile payloads, untouched transform and clip state).
#include "windows_d2d_offscreen.hpp"

#include <nve_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace fixture = nve::svg::fixture;

/// Straight RGBA of a premultiplied 0xAARRGGBB pixel.
fixture::Rgba8 straight(uint32_t argb) {
  const uint32_t a = argb >> 24u;
  const auto un = [a](uint32_t c) { return static_cast<uint8_t>(a == 0u ? 0u : c * 255u / a); };
  return {un((argb >> 16u) & 0xFFu), un((argb >> 8u) & 0xFFu), un(argb & 0xFFu), static_cast<uint8_t>(a)};
}

bool paint(Offscreen& s, std::span<const uint8_t> bytes, std::optional<uint32_t> tint) {
  s.rt->BeginDraw();
  s.rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
  const bool drawn = render_svg_to_d2d(s.rt, s.brush, s.factory,
                                       D2D1::RectF(0.0f, 0.0f, static_cast<float>(s.w), static_cast<float>(s.h)), bytes, tint);
  D2D1::Matrix3x2F after{};
  s.rt->GetTransform(&after);
  NVE_CHECK(after.IsIdentity());  // transform restored; the pushed clip was popped (EndDraw succeeds)
  NVE_CHECK(SUCCEEDED(s.rt->EndDraw()));
  return drawn;
}

void test_fixture_pixels() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const auto sampler = [](const Offscreen& s) {
    return [&s](int x, int y) { return straight(s.pixel(static_cast<UINT>(x), static_cast<UINT>(y))); };
  };
  Offscreen square(100, 100);
  NVE_CHECK(paint(square, bytes, std::nullopt));
  NVE_CHECK(fixture::check_pixels(sampler(square), 0, std::nullopt, "d2d 100x100") == 0);
  Offscreen wide(200, 100);
  NVE_CHECK(paint(wide, bytes, std::nullopt));
  NVE_CHECK(fixture::check_pixels(sampler(wide), 50, std::nullopt, "d2d 200x100") == 0);
  const fixture::Rgba8 tint{10u, 120u, 200u, 255u};
  Offscreen tinted(100, 100);
  NVE_CHECK(paint(tinted, bytes, fixture::pack_tint(tint)));
  NVE_CHECK(fixture::check_pixels(sampler(tinted), 0, tint, "d2d tint") == 0);
  Offscreen doubled(200, 200);
  NVE_CHECK(paint(doubled, bytes, std::nullopt));
  NVE_CHECK(doubled.pixel(50, 117) == 0xFF0000FFu && (doubled.pixel(50, 127) >> 24u) == 0u);

  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 77u;
  for (const std::vector<uint8_t>& bad :
       {std::vector<uint8_t>{}, std::vector<uint8_t>(bytes.begin(), bytes.end() - 4), unknown}) {
    Offscreen s(20, 20);
    NVE_CHECK(!paint(s, bad, std::nullopt) && s.pixel(10, 10) == 0u);
  }
}

}  // namespace

void nve_test_win_direct2d_svg() { test_fixture_pixels(); }
