// Windows-only `nv.svg` Direct2D pixels: the shared cross-host fixture painted through
// `ID2D1PathGeometry` (fill modes, quadratic / cubic segments, round strokes, meet aspect, tint,
// hostile payloads, untouched transform and clip state).
#include "../d2d_offscreen.hpp"

#include "nv_host_modules.generated.h"

#include <nv/svg/testing/native_fixture.hpp>

#include <cstring>
#include <vector>

namespace {

#if NV_MOD_SVG
using namespace nv::win;
using namespace nv::win::test;
using nv::svg_windows::D2DSvgCache;
using nv::svg_windows::SvgGeometry;
using nv::svg_windows::render_svg_to_d2d;
namespace fixture = nv::svg::fixture;

/// Straight RGBA of a premultiplied 0xAARRGGBB pixel.
fixture::Rgba8 straight(uint32_t argb) {
  const uint32_t a = argb >> 24u;
  const auto un = [a](uint32_t c) { return static_cast<uint8_t>(a == 0u ? 0u : c * 255u / a); };
  return {un((argb >> 16u) & 0xFFu), un((argb >> 8u) & 0xFFu), un(argb & 0xFFu), static_cast<uint8_t>(a)};
}

constexpr uint32_t kNode = 7u;

bool paint(Offscreen& s, D2DSvgCache& cache, std::span<const uint8_t> bytes, std::optional<uint32_t> tint) {
  s.rt->BeginDraw();
  s.rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
  const bool drawn =
      render_svg_to_d2d(s.rt, s.brush, s.factory, cache, kNode,
                        D2D1::RectF(0.0f, 0.0f, static_cast<float>(s.w), static_cast<float>(s.h)), bytes, tint);
  D2D1::Matrix3x2F after{};
  s.rt->GetTransform(&after);
  NV_CHECK(after.IsIdentity());  // transform restored; the pushed clip was popped (EndDraw succeeds)
  NV_CHECK(SUCCEEDED(s.rt->EndDraw()));
  return drawn;
}

bool paint(Offscreen& s, std::span<const uint8_t> bytes, std::optional<uint32_t> tint) {
  D2DSvgCache cache;
  return paint(s, cache, bytes, tint);
}

void test_fixture_pixels() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const auto sampler = [](const Offscreen& s) {
    return [&s](int x, int y) { return straight(s.pixel(static_cast<UINT>(x), static_cast<UINT>(y))); };
  };
  Offscreen square(100, 100);
  NV_CHECK(paint(square, bytes, std::nullopt));
  NV_CHECK(fixture::check_pixels(sampler(square), 0, false, "d2d 100x100") == 0);
  Offscreen wide(200, 100);
  NV_CHECK(paint(wide, bytes, std::nullopt));
  NV_CHECK(fixture::check_pixels(sampler(wide), 50, false, "d2d 200x100") == 0);
  const uint32_t tint = fixture::tint();
  Offscreen tinted(100, 100);
  NV_CHECK(paint(tinted, bytes, tint));
  NV_CHECK(fixture::check_pixels(sampler(tinted), 0, true, "d2d tint") == 0);
  Offscreen doubled(200, 200);
  NV_CHECK(paint(doubled, bytes, std::nullopt));
  // The untinted `currentColor` stroke: black at 60 % (alpha 153).
  NV_CHECK(fixture::near_rgba8(straight(doubled.pixel(50, 117)), {0u, 0u, 0u, 153u}));
  NV_CHECK((doubled.pixel(50, 127) >> 24u) == 0u);

  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 77u;
  for (const std::vector<uint8_t>& bad :
       {std::vector<uint8_t>{}, std::vector<uint8_t>(bytes.begin(), bytes.end() - 4), unknown}) {
    Offscreen s(20, 20);
    NV_CHECK(!paint(s, bad, std::nullopt) && s.pixel(10, 10) == 0u);
  }
}

/// Geometry is recorded once per picture: repaints and tint changes reuse it, a new
/// `content_hash` rebuilds it, a malformed picture drops it, and `prune` drops gone nodes.
void test_geometry_cache() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const auto sample = [](const Offscreen& s) {
    return [&s](int x, int y) { return straight(s.pixel(static_cast<UINT>(x), static_cast<UINT>(y))); };
  };
  Offscreen s(100, 100);
  D2DSvgCache cache;
  NV_CHECK(paint(s, cache, bytes, std::nullopt));
  const SvgGeometry* first = cache.svg(s.factory, kNode, bytes);
  NV_CHECK(first != nullptr && !first->commands.empty());
  const uint64_t first_hash = first->content_hash;
  ID2D1PathGeometry* const geo = first->commands.front().geometry.Get();
  ID2D1StrokeStyle* const round = cache.stroke_style(s.factory, nv::svg::StrokeCap::Round, nv::svg::StrokeJoin::Round);
  NV_CHECK(round != nullptr &&
           round == cache.stroke_style(s.factory, nv::svg::StrokeCap::Round, nv::svg::StrokeJoin::Round));

  const uint32_t tint = fixture::tint();
  NV_CHECK(paint(s, cache, bytes, tint));  // the cached shapes resolve `currentColor` at paint time
  NV_CHECK(fixture::check_pixels(sample(s), 0, true, "d2d cached tint") == 0);
  NV_CHECK(paint(s, cache, bytes, std::nullopt));
  NV_CHECK(fixture::check_pixels(sample(s), 0, false, "d2d cached untinted") == 0);
  NV_CHECK(cache.svg(s.factory, kNode, bytes)->commands.front().geometry.Get() == geo);

  // A republished picture carries a new `content_hash`: the node's geometry is rebuilt.
  namespace picture = nv::svg::picture;
  picture::Header head{};
  NV_CHECK(picture::decode_header(bytes, head) == picture::Error::Ok);
  std::vector<uint8_t> republished = bytes;
  for (size_t at = 0; at + 4u <= republished.size(); at += 4u) {
    uint32_t word = 0u;
    std::memcpy(&word, republished.data() + at, 4u);
    if (word == head.content_hash_lo) {
      word ^= 1u;
      std::memcpy(republished.data() + at, &word, 4u);
      break;
    }
  }
  const SvgGeometry* rebuilt = cache.svg(s.factory, kNode, republished);
  NV_CHECK(rebuilt != nullptr && rebuilt->content_hash != first_hash);
  NV_CHECK(rebuilt != nullptr && rebuilt->commands.front().geometry.Get() != geo);

  NV_CHECK(cache.svg(s.factory, kNode, std::span<const uint8_t>(bytes.data(), bytes.size() - 4u)) == nullptr);
  NV_CHECK(!paint(s, cache, std::span<const uint8_t>(bytes.data(), 8u), std::nullopt) && s.pixel(15, 15) == 0u);

  // Held across `erase`, so the rebuilt geometry cannot reuse its address.
  const Microsoft::WRL::ComPtr<ID2D1PathGeometry> held = cache.svg(s.factory, kNode, bytes)->commands.front().geometry;
  NV_CHECK(cache.svg(s.factory, kNode, bytes)->commands.front().geometry.Get() == held.Get());
  cache.erase(kNode);  // node 7 is gone: its geometry is dropped and rebuilt on demand
  NV_CHECK(cache.svg(s.factory, kNode, bytes)->commands.front().geometry.Get() != held.Get());
}

/// End-to-end D2D scene painting via `WinSvgPaintComponent` registered on `NvWinHost`.
void test_svg_scene_component_pixels() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  nv::host::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  sized(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 100.0f, .height = 100.0f});
  nv::host_modules::register_component_plugins(*host_owner);
  NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
  Offscreen s(100u, 100u);
  NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, host_owner->visual_tree(),
                                            host_owner->text_measurer(), s.cache)));
  const auto sampler = [&s](int x, int y) { return straight(s.pixel(static_cast<UINT>(x), static_cast<UINT>(y))); };
  // A transparent root clears to `COLOR_WINDOW` inside `paint_visual_tree_d2d`.
  const COLORREF sys = ::GetSysColor(COLOR_WINDOW);
  const fixture::Rgba8 backdrop{GetRValue(sys), GetGValue(sys), GetBValue(sys), 255u};
  NV_CHECK(fixture::check_pixels(sampler, 0, false, "d2d scene svg component", backdrop) == 0);
}
#endif

}  // namespace

void nv_test_win_direct2d_svg() {
#if NV_MOD_SVG
  test_fixture_pixels();
  test_geometry_cache();
  test_svg_scene_component_pixels();
#endif
}
