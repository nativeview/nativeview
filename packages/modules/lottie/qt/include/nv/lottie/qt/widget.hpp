// Standalone Qt 6 Lottie widget (`nv::lottie_qt::LottieWidget`) and shared QPainter command
// replay helper backed by `nv::lottie_cxx::LottiePlayer` with 0 Hz idle timer management.
#pragma once

#include <nv/lottie/player.hpp>

#include <QTimer>
#include <QWidget>

#include <cstdint>
#include <span>

class QPainter;

namespace nv::lottie_qt {

[[nodiscard]] bool paint_lottie_qt(QPainter& painter, const lottie_cxx::LottiePlayer& player,
                                   float x, float y, float width, float height);

class LottieWidget final : public QWidget {
 public:
  explicit LottieWidget(QWidget* parent = nullptr);
  ~LottieWidget() override = default;

  [[nodiscard]] lottie_cxx::LottiePlayer& player() noexcept { return player_; }
  [[nodiscard]] const lottie_cxx::LottiePlayer& player() const noexcept { return player_; }

  bool set_asset(std::span<const uint8_t> bytes);
  void set_props(const lottie_cxx::LottieProps& props);
  void set_on_complete(lottie_cxx::LottiePlayer::CompleteCallback cb);
  void sync_timer();

 protected:
  void paintEvent(QPaintEvent* event) override;
  void showEvent(QShowEvent* event) override;
  void hideEvent(QHideEvent* event) override;

 private:
  lottie_cxx::LottiePlayer player_{};
  QTimer timer_;
};

}  // namespace nv::lottie_qt
