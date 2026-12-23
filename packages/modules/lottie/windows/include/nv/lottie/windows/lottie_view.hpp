// Standalone Windows Direct2D Lottie view (`nv::lottie_windows::LottieView`) and shared
// Direct2D command replay helper backed by `nv::lottie_cxx::LottiePlayer`.
#pragma once

#include <nv/lottie/player.hpp>

#include <cstdint>
#include <span>
#include <utility>

struct ID2D1RenderTarget;

namespace nv::lottie_windows {

[[nodiscard]] bool paint_lottie_d2d(ID2D1RenderTarget* rt, const lottie_cxx::LottiePlayer& player,
                                    float x, float y, float width, float height) noexcept;

class LottieView final {
 public:
  [[nodiscard]] lottie_cxx::LottiePlayer& player() noexcept { return player_; }
  [[nodiscard]] const lottie_cxx::LottiePlayer& player() const noexcept { return player_; }

  bool set_asset(std::span<const uint8_t> bytes) { return player_.set_asset(bytes); }
  void set_props(const lottie_cxx::LottieProps& props) noexcept { player_.set_props(props); }
  void set_on_complete(lottie_cxx::LottiePlayer::CompleteCallback cb) noexcept {
    player_.set_on_complete(std::move(cb));
  }
  [[nodiscard]] bool is_active() const noexcept { return player_.is_active(); }

  bool paint(ID2D1RenderTarget* rt, float x, float y, float width, float height) {
    if (!player_.valid()) return false;
    player_.step_now();
    return paint_lottie_d2d(rt, player_, x, y, width, height);
  }

  bool paint_dt(ID2D1RenderTarget* rt, float dt_s, float x, float y, float width, float height) {
    if (!player_.valid()) return false;
    player_.step_dt(dt_s);
    return paint_lottie_d2d(rt, player_, x, y, width, height);
  }

 private:
  lottie_cxx::LottiePlayer player_{};
};

}  // namespace nv::lottie_windows
