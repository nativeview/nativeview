// `nv.slider` Windows `PaintComponent` plugin (`nv::slider_windows`).
#pragma once

#include <nv/slider/state.hpp>
#include <nv/windows/component.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::slider_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_slider_paint_component();

#if defined(_WIN32)
bool render_slider_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                          const slider::SliderEntry& entry) noexcept;
#endif

}  // namespace nv::slider_windows
