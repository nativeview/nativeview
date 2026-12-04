// `nve.canvas` Windows `PaintComponent` plugin + Direct2D draw-list renderer.
#pragma once

#include <NveWinComponent.hpp>

#include <cstdint>
#include <memory>
#include <span>

#if defined(_WIN32)
#include <nve/canvas/draw_list.hpp>
#include <d2d1.h>
#endif

namespace nve::canvas_windows {

/// Creates the `nve.canvas` `WinPaintComponent` plugin (portable snapshot state + Direct2D painter on Windows).
[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_canvas_paint_component();

#if defined(_WIN32)
/// Paints all 8 flat `nve.res.draw_list` opcodes into `bounds` (validated first; clip stack
/// balanced even for corrupt payloads or unbalanced clips). `factory` builds polylines / stroke
/// styles (nullable).
nve::canvas::DrawListDecodeResult render_draw_list_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush,
                                                          ID2D1Factory* factory, const D2D1_RECT_F& bounds,
                                                          std::span<const uint8_t> bytes) noexcept;
#endif

}  // namespace nve::canvas_windows
