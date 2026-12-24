// Standalone GTK4 / Cairo chart renderer and `GtkDrawingArea` widget (`nv::charts_gtk`).
// Shares the exact same Cairo + Pango renderer as `make_charts_paint_component()`.
#pragma once

#include <cairo.h>
#include <gtk/gtk.h>
#include <nv/charts/chart_view_state.hpp>

#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <span>

namespace nv::charts_gtk {

/// Standalone stateful Cairo + Pango chart renderer (requires zero `GtkWidget` or `NvSceneView`).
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

  bool render(cairo_t* cr, double width, double height) noexcept;
  [[nodiscard]] std::optional<charts::ChartSelection> hit_test(double width, double height, double x, double y) const;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

/// Standalone GTK4 `GtkDrawingArea` chart widget backed by `NvChartRenderer` with
/// `GtkGestureClick` hit-test selection. Requires zero `NvSceneView` or `GtkPaintComponent`.
class NvChartWidget {
 public:
  using SelectCallback = std::function<void(charts::ChartSelection)>;

  NvChartWidget();
  ~NvChartWidget();
  NvChartWidget(const NvChartWidget&) = delete;
  NvChartWidget& operator=(const NvChartWidget&) = delete;
  NvChartWidget(NvChartWidget&&) = delete;
  NvChartWidget& operator=(NvChartWidget&&) = delete;

  /// Returns the underlying `GtkWidget*` (`GtkDrawingArea`) owned by this wrapper.
  [[nodiscard]] GtkWidget* widget() const noexcept;

  bool set_spec_bytes(std::span<const uint8_t> spec_bytes);
  void set_palette(const charts::ChartPalette& palette);
  bool set_palette_bytes(std::span<const uint8_t> palette_bytes);
  void set_selected(std::optional<charts::ChartSelection> selected);
  void set_on_select(SelectCallback callback);
  void clear();

  [[nodiscard]] NvChartRenderer& renderer() noexcept;
  [[nodiscard]] const NvChartRenderer& renderer() const noexcept;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::charts_gtk
