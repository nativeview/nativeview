// Standalone Qt 6 `GaugeWidget` backed by `nv::gauge_qt::paint_gauge` (zero `NvQtHost` required).
#pragma once

#include <nv/gauge/paint_state.hpp>

#include <QWidget>

namespace nv::gauge_qt {

/// Standalone `QWidget` rendering a circular or linear gauge via `QPainter`.
class GaugeWidget final : public QWidget {
 public:
  explicit GaugeWidget(QWidget* parent = nullptr);

  /// Updates all gauge properties and schedules a repaint if changed.
  void set_entry(const gauge::GaugeEntry& entry);

  /// Updates the current reading and schedules a repaint if changed.
  void set_value(float value);

  /// Returns the current gauge entry.
  [[nodiscard]] const gauge::GaugeEntry& entry() const noexcept { return entry_; }

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  gauge::GaugeEntry entry_{};
};

}  // namespace nv::gauge_qt
