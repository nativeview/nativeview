// `nve.toggle` Windows `PaintComponent` plugin (`nve::toggle_windows`).
#pragma once

#include <NveWinComponent.hpp>
#include <nve/toggle/paint_state.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nve::toggle_windows {

[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_toggle_paint_component();

#if defined(_WIN32)
bool render_toggle_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                          const toggle::ToggleEntry& entry) noexcept;
#endif

}  // namespace nve::toggle_windows
