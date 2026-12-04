// `nve.chart` Windows `PaintComponent` plugin (`nve::charts_windows`).
#pragma once

#include <NveWinComponent.hpp>
#include <nve/charts/paint_state.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nve::charts_windows {

[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_charts_paint_component();

#if defined(_WIN32)
bool render_chart_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, const charts::ChartSpecModelView& spec,
                         const charts::ChartPalette& palette, charts::ChartLayoutCache* cache = nullptr,
                         uint64_t spec_generation = 0u,
                         std::optional<charts::ChartSelection> selected = std::nullopt) noexcept;

bool render_chart_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                         const D2D1_RECT_F& bounds, std::span<const uint8_t> spec_bytes,
                         const charts::ChartPalette& palette,
                         std::optional<charts::ChartSelection> selected = std::nullopt) noexcept;
#endif

}  // namespace nve::charts_windows
