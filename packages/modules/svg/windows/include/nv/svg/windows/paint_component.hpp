// `nv.svg` Windows `PaintComponent` plugin + Direct2D geometry cache/renderer.
#pragma once

#include <nv/windows/component.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#if defined(_WIN32)
#include <nv/svg/svg.hpp>

#include <d2d1.h>
#include <wrl/client.h>

#include <array>
#include <unordered_map>
#include <vector>
#endif

namespace nv::svg_windows {

/// Creates the `nv.svg` `WinPaintComponent` plugin (portable snapshot state + Direct2D painter on Windows).
[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_svg_paint_component();

#if defined(_WIN32)
enum class SvgCommandKind : uint8_t {
  Shape = 0u,
  PushClip = 1u,
  PopClip = 2u,
  PushLayer = 3u,
  PopLayer = 4u,
};

/// One `nv.svg` command recorded in `viewBox` space: a path shape, clip scope push/pop, or
/// isolated layer scope push/pop (`svg::tinted` applies a node's tint when painting).
struct SvgCommand {
  SvgCommandKind kind = SvgCommandKind::Shape;
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> geometry;
  nv::svg::ShapePaint paint{};
  nv::svg::LayerSpec layer{};
};

/// A node's picture as recorded Direct2D commands, valid for the picture's `content_hash`.
struct SvgGeometry {
  uint64_t content_hash = 0u;
  nv::svg::picture::Header header{};
  std::vector<SvgCommand> commands;
};

/// Factory-owned Direct2D geometry and stroke-style cache for `nv.svg` nodes.
class D2DSvgCache {
 public:
  D2DSvgCache() = default;
  ~D2DSvgCache() { clear(); }
  D2DSvgCache(const D2DSvgCache&) = delete;
  D2DSvgCache& operator=(const D2DSvgCache&) = delete;

  /// Node `node`'s `nv.svg` picture as recorded Direct2D commands, rebuilt only when the
  /// picture's `content_hash` changes. `nullptr` for a malformed picture or null factory.
  const SvgGeometry* svg(ID2D1Factory* factory, uint32_t node, std::span<const uint8_t> bytes);

  /// Stroke style of `factory` for `(cap, join)` (cached per 3x3 cap/join pair).
  ID2D1StrokeStyle* stroke_style(ID2D1Factory* factory, nv::svg::StrokeCap cap, nv::svg::StrokeJoin join);

  void erase(uint32_t node) noexcept { svgs_.erase(node); }
  void clear() noexcept;

 private:
  void bind_factory(ID2D1Factory* factory) noexcept;

  ID2D1Factory* factory_ = nullptr;
  std::unordered_map<uint32_t, SvgGeometry> svgs_;
  std::array<Microsoft::WRL::ComPtr<ID2D1StrokeStyle>, 9> stroke_styles_;
};

/// Paints node `node`'s flat `nv.res.svg_picture` into `bounds` (uniform `xMidYMid meet`,
/// `tint` = CSS `color` of `currentColor` paints) from `cache`'s recorded `ID2D1PathGeometry`
/// commands (linear/radial gradients, custom dashed strokes, geometry clips, and isolated
/// opacity/blur/drop-shadow layers). Malformed or undrawable pictures paint nothing (`false`).
bool render_svg_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                       D2DSvgCache& cache, uint32_t node, const D2D1_RECT_F& bounds,
                       std::span<const uint8_t> bytes, std::optional<uint32_t> tint,
                       bool mirror_horizontal = false) noexcept;
#endif

}  // namespace nv::svg_windows
