// Standalone Windows Direct2D + DirectWrite chart renderer (`nv::charts_windows`).
// Shares the exact same D2D renderer as `make_charts_paint_component()`.
#pragma once

#include <nv/charts/chart_view_state.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::charts_windows {

/// Standalone stateful Direct2D + DirectWrite chart renderer (requires zero `NvSceneView` or
/// `WinPaintComponent`).
class NvChartRenderer {
 public:
  NvChartRenderer();
  ~NvChartRenderer();
  NvChartRenderer(const NvChartRenderer&) = delete;
  NvChartRenderer& operator=(const NvChartRenderer&) = delete;
  NvChartRenderer(NvChartRenderer&&) = delete;
  NvChartRenderer& operator=(NvChartRenderer&&) = delete;

  bool set_spec_bytes(std::span<const uint8_t> spec_bytes);
  void set_palette(const charts::ChartPalette& palette) noexcept;
  bool set_palette_bytes(std::span<const uint8_t> palette_bytes);
  void set_selected(std::optional<charts::ChartSelection> selected) noexcept;
  void clear() noexcept;
  void prune_resources() noexcept;

  [[nodiscard]] bool has_spec() const noexcept;
  [[nodiscard]] const charts::ChartPalette& palette() const noexcept;
  [[nodiscard]] std::optional<charts::ChartSelection> selected() const noexcept;

  [[nodiscard]] std::optional<charts::ChartSelection> hit_test(float width, float height, float x, float y) const;

#if defined(_WIN32)
  bool render(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
              const D2D1_RECT_F& bounds) noexcept;
#endif

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::charts_windows
