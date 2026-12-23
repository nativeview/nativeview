// Standalone Qt 6 `DateTextWidget` backed by `nv::date_text_qt::paint_date_text` (zero `NvQtHost` required).
#pragma once

#include <nv/date_text/paint_state.hpp>

#include <QTimer>
#include <QWidget>

#include <cstdint>
#include <optional>

namespace nv::date_text_qt {

/// Standalone `QWidget` rendering live countdowns, timers, relative durations, and UTC dates/times
/// via `QPainter` with automatic 1 Hz `QTimer` updates for time-varying modes.
class DateTextWidget final : public QWidget {
 public:
  explicit DateTextWidget(QWidget* parent = nullptr);

  /// Updates all date-text properties and schedules a repaint if changed.
  void set_entry(const date_text::DateTextEntry& entry);

  /// Pins evaluation time to `epoch_s` (or `std::nullopt` to track the live wall clock).
  void set_fixed_now_epoch_s(std::optional<int64_t> epoch_s);

  /// Returns the current date-text entry.
  [[nodiscard]] const date_text::DateTextEntry& entry() const noexcept { return entry_; }

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  void sync_timer();

  date_text::DateTextEntry entry_{};
  std::optional<int64_t> fixed_now_epoch_s_;
  QTimer tick_timer_;
};

}  // namespace nv::date_text_qt
