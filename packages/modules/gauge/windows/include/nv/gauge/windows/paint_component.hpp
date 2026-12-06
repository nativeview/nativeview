// `nv.gauge` Windows `PaintComponent` plugin (`nv::gauge_windows`).
#pragma once

#include <nv/windows/component.hpp>
#include <nv/gauge/paint_state.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::gauge_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_gauge_paint_component();

#if defined(_WIN32)
bool render_gauge_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, const gauge::GaugeEntry& entry) noexcept;
#endif

}  // namespace nv::gauge_windows
