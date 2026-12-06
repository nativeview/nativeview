// `nv.toggle` Windows `PaintComponent` plugin (`nv::toggle_windows`).
#pragma once

#include <nv/windows/component.hpp>
#include <nv/toggle/paint_state.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::toggle_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_toggle_paint_component();

#if defined(_WIN32)
bool render_toggle_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                          const toggle::ToggleEntry& entry) noexcept;
#endif

}  // namespace nv::toggle_windows
