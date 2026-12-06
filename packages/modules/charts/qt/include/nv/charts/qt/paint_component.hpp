// `nv.chart` Qt 6 `PaintComponent` plugin (`nv::charts_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <nv/qt/component.hpp>
#include <nv/charts/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nv::charts_qt {

bool paint_chart(QPainter& p, const QRectF& bounds, const charts::ChartSpecModelView& spec,
                 const charts::ChartPalette& palette, charts::ChartLayoutCache* cache = nullptr,
                 uint64_t spec_generation = 0u,
                 std::optional<charts::ChartSelection> selected = std::nullopt);

bool paint_chart(QPainter& p, const QRectF& bounds, std::span<const uint8_t> spec_bytes,
                 const charts::ChartPalette& palette,
                 std::optional<charts::ChartSelection> selected = std::nullopt);

[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_charts_paint_component();

}  // namespace nv::charts_qt
