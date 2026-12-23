// Standalone Qt 6 `CanvasWidget` backed by `nv::canvas_qt::paint_draw_list` (zero `NvQtHost` required).
#pragma once

#include <nv/canvas/draw_list.hpp>

#include <QWidget>

#include <cstdint>
#include <span>
#include <vector>

namespace nv::canvas_qt {

/// Standalone `QWidget` rendering flat `nv.res.draw_list` bytes via `QPainter`.
class CanvasWidget final : public QWidget {
 public:
  explicit CanvasWidget(QWidget* parent = nullptr);

  /// Validates and replaces the `nv.res.draw_list` byte payload and schedules a repaint.
  [[nodiscard]] canvas::DrawListDecodeResult set_draw_list(std::span<const uint8_t> bytes);

  /// Clears the currently attached draw list.
  void clear();

  /// Returns the currently stored validated draw-list bytes.
  [[nodiscard]] std::span<const uint8_t> draw_list() const noexcept { return bytes_; }

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  std::vector<uint8_t> bytes_;
};

}  // namespace nv::canvas_qt
