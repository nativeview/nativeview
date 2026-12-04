// `nve.gauge` Windows `PaintComponent` plugin (`nve::gauge_windows`).
#pragma once

#include <NveWinComponent.hpp>
#include <nve/gauge/paint_state.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nve::gauge_windows {

[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_gauge_paint_component();

#if defined(_WIN32)
bool render_gauge_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, const gauge::GaugeEntry& entry) noexcept;
#endif

}  // namespace nve::gauge_windows
