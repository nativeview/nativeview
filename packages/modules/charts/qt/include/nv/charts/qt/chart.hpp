// Standalone Qt 6 `QPainter` chart renderer (and optional `QWidget` wrapper when `QT_WIDGETS_LIB`
// is active) sharing the exact same renderer as `make_charts_paint_component()`.
#pragma once

#include <nv/charts/chart_view_state.hpp>

#include <QPainter>
#include <QPointF>
#include <QRectF>

#if defined(QT_WIDGETS_LIB)
#include <QMouseEvent>
#include <QWidget>
#include <functional>
#endif

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nv::charts_qt {

/// Standalone stateful `QPainter` chart renderer (requires zero `NvSceneView` or `QtPaintComponent`).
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

  bool paint(QPainter& p, const QRectF& bounds);
  [[nodiscard]] std::optional<charts::ChartSelection> hit_test(const QRectF& bounds, const QPointF& pos) const;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

#if defined(QT_WIDGETS_LIB)
/// Standalone `QWidget` chart view delegating paint and click hit-testing to `NvChartRenderer`.
class NvChartWidget : public QWidget {
 public:
  using SelectCallback = std::function<void(charts::ChartSelection)>;

  explicit NvChartWidget(QWidget* parent = nullptr) : QWidget(parent) {}

  bool set_spec_bytes(std::span<const uint8_t> spec_bytes) {
    const bool ok = renderer_.set_spec_bytes(spec_bytes);
    update();
    return ok;
  }

  void set_palette(const charts::ChartPalette& palette) {
    renderer_.set_palette(palette);
    update();
  }

  bool set_palette_bytes(std::span<const uint8_t> palette_bytes) {
    const bool ok = renderer_.set_palette_bytes(palette_bytes);
    update();
    return ok;
  }

  void set_selected(std::optional<charts::ChartSelection> selected) {
    renderer_.set_selected(selected);
    update();
  }

  void set_on_select(SelectCallback callback) { on_select_ = std::move(callback); }

  void clear() {
    renderer_.clear();
    update();
  }

  [[nodiscard]] NvChartRenderer& renderer() noexcept { return renderer_; }
  [[nodiscard]] const NvChartRenderer& renderer() const noexcept { return renderer_; }

 protected:
  void paintEvent(QPaintEvent*) override {
    QPainter p(this);
    renderer_.paint(p, QRectF(rect()));
  }

  void mouseReleaseEvent(QMouseEvent* event) override {
    if (event != nullptr && event->button() == Qt::LeftButton && on_select_) {
      const auto hit = renderer_.hit_test(QRectF(rect()), event->position());
      if (hit) {
        on_select_(*hit);
        event->accept();
        return;
      }
    }
    QWidget::mouseReleaseEvent(event);
  }

 private:
  NvChartRenderer renderer_;
  SelectCallback on_select_;
};
#endif

}  // namespace nv::charts_qt
