// `nve.svg` Windows `PaintComponent` plugin + Direct2D geometry cache/renderer.
#pragma once

#include <NveWinComponent.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#if defined(_WIN32)
#include <nve/svg/svg.hpp>

#include <d2d1.h>
#include <wrl/client.h>

#include <unordered_map>
#include <vector>
#endif

namespace nve::svg_windows {

/// Creates the `nve.svg` `WinPaintComponent` plugin (portable snapshot state + Direct2D painter on Windows).
[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_svg_paint_component();

#if defined(_WIN32)
/// One `nve.svg` shape recorded in `viewBox` space: its Direct2D path geometry (fill mode baked in)
/// and untinted paints (`svg::tinted` applies a node's tint when painting).
struct SvgShape {
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> geometry;
  nve::svg::Paint paint;
};

/// A node's picture as Direct2D geometry, valid for the picture's `content_hash`.
struct SvgGeometry {
  uint64_t content_hash = 0u;
  nve::svg::picture::Header header{};
  std::vector<SvgShape> shapes;
};

/// Factory-owned Direct2D geometry and round-stroke cache for `nve.svg` nodes.
class D2DSvgCache {
 public:
  D2DSvgCache() = default;
  ~D2DSvgCache() { clear(); }
  D2DSvgCache(const D2DSvgCache&) = delete;
  D2DSvgCache& operator=(const D2DSvgCache&) = delete;

  /// Node `node`'s `nve.svg` picture as one `ID2D1PathGeometry` per shape, rebuilt only when the
  /// picture's `content_hash` changes. `nullptr` for a malformed picture or null factory.
  const SvgGeometry* svg(ID2D1Factory* factory, uint32_t node, std::span<const uint8_t> bytes);

  /// Round-capped, round-joined stroke style of `factory` (SVG `stroke-linecap="round"`).
  ID2D1StrokeStyle* round_stroke(ID2D1Factory* factory);

  void erase(uint32_t node) noexcept { svgs_.erase(node); }
  void clear() noexcept;

 private:
  void bind_factory(ID2D1Factory* factory) noexcept;

  ID2D1Factory* factory_ = nullptr;
  std::unordered_map<uint32_t, SvgGeometry> svgs_;
  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> round_stroke_;
};

/// Paints node `node`'s flat `nve.res.svg_picture` into `bounds` (uniform `xMidYMid meet`,
/// `tint` = CSS `color` of `currentColor` paints) from `cache`'s per-shape `ID2D1PathGeometry`
/// (`SetFillMode` alternate / winding, `AddQuadraticBezier` / `AddBezier`) with `FillGeometry` /
/// round-capped `DrawGeometry`. Malformed or undrawable pictures (or null handles) paint nothing (`false`).
bool render_svg_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                       D2DSvgCache& cache, uint32_t node, const D2D1_RECT_F& bounds,
                       std::span<const uint8_t> bytes, std::optional<uint32_t> tint) noexcept;
#endif

}  // namespace nve::svg_windows
