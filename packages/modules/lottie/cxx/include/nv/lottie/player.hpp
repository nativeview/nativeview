// Standalone C++20 Lottie player wrapping flat `nv.res.lottie` bytes, `LottiePlayback`,
// `LottieEvaluator`, `LottieProps`, optional completion callback, and 0 Hz idle via `is_active()`.
#pragma once

#include <nv/lottie/evaluator.hpp>

#include <chrono>
#include <cstdint>
#include <cstring>
#include <functional>
#include <span>
#include <utility>
#include <vector>

namespace nv::lottie_cxx {

using LottieProps = LottieConfig;
using LottiePlayback = LottiePlaybackState;

class LottiePlayer {
 public:
  using CompleteCallback = std::function<void()>;

  bool set_asset(std::span<const uint8_t> bytes) {
    words_.clear();
    valid_ = false;
    has_tick_ = false;
    active_ = false;
    if (bytes.size() < NV_LOTTIE_HEADER_WORDS * 4u || (bytes.size() & 3u) != 0u) return false;
    words_.resize(bytes.size() / 4u);
    std::memcpy(words_.data(), bytes.data(), bytes.size());
    if (!parse_header(words_, header_)) {
      words_.clear();
      return false;
    }
    valid_ = true;
    refresh_active();
    return true;
  }

  void clear_asset() noexcept {
    words_.clear();
    header_ = LottieHeader{};
    playback_ = LottiePlayback{};
    valid_ = false;
    has_tick_ = false;
    active_ = false;
  }

  void set_props(const LottieProps& props) noexcept {
    props_ = props;
    refresh_active();
  }
  void set_playing(bool playing) noexcept {
    props_.playing = playing;
    refresh_active();
  }
  void set_loop_mode(uint32_t loop_mode) noexcept {
    props_.loop_mode = loop_mode;
    refresh_active();
  }
  void set_fit(uint32_t fit) noexcept { props_.fit = fit; }
  void set_speed(float speed) noexcept {
    props_.speed = speed;
    refresh_active();
  }
  void set_progress(float progress) noexcept {
    props_.progress = progress;
    refresh_active();
  }
  void set_segment(float start_frame, float end_frame) noexcept {
    props_.start_frame = start_frame;
    props_.end_frame = end_frame;
    refresh_active();
  }
  void set_reduced_motion(bool enabled, float frame = -1.0f) noexcept {
    const uint32_t flag = static_cast<uint32_t>(NV_LOTTIE_FLAG_REDUCED_MOTION);
    if (enabled) props_.flags |= flag;
    else props_.flags &= ~flag;
    props_.reduced_motion_frame = frame;
    refresh_active();
  }
  void replay() noexcept {
    ++props_.play_seq;
    props_.playing = true;
    refresh_active();
  }
  void set_on_complete(CompleteCallback cb) noexcept { on_complete_ = std::move(cb); }

  PlaybackStep step_dt(float dt_s) {
    if (!valid_) return PlaybackStep{};
    const PlaybackStep st = playback_.step(props_, header_, dt_s);
    active_ = st.active;
    evaluator_.evaluate_frame(words_, header_, st.frame);
    if (st.completed && on_complete_) {
      on_complete_();
      active_ = valid_ && playback_.wants_tick(props_, header_);
    }
    return st;
  }

  PlaybackStep step_now() {
    if (!valid_) return PlaybackStep{};
    const auto now = std::chrono::steady_clock::now();
    const float dt_s = has_tick_ ? std::chrono::duration<float>(now - last_tick_).count() : 0.0f;
    const PlaybackStep st = step_dt(dt_s);
    if (active_) {
      last_tick_ = now;
      has_tick_ = true;
    } else {
      has_tick_ = false;
    }
    return st;
  }

  [[nodiscard]] bool valid() const noexcept { return valid_; }
  [[nodiscard]] bool is_active() const noexcept {
    return valid_ && (active_ || playback_.wants_tick(props_, header_));
  }
  [[nodiscard]] const LottieHeader& header() const noexcept { return header_; }
  [[nodiscard]] const LottieProps& props() const noexcept { return props_; }
  [[nodiscard]] float current_frame() const noexcept { return playback_.frame; }
  [[nodiscard]] const LottieEvaluator& evaluator() const noexcept { return evaluator_; }
  [[nodiscard]] std::span<const DrawCommand> commands() const noexcept {
    return evaluator_.commands();
  }
  [[nodiscard]] std::span<const PathCmd> path_cmds_for(const DrawCommand& cmd) const noexcept {
    return evaluator_.path_cmds_for(cmd);
  }
  [[nodiscard]] Affine2D fit_transform(float width, float height) const noexcept {
    return compute_fit_transform(header_.width, header_.height, width, height, props_.fit);
  }

 private:
  void refresh_active() noexcept {
    active_ = valid_ && playback_.wants_tick(props_, header_);
    if (!active_) has_tick_ = false;
  }

  std::vector<uint32_t> words_;
  LottieHeader header_{};
  LottieProps props_{};
  LottiePlayback playback_{};
  LottieEvaluator evaluator_{};
  CompleteCallback on_complete_{};
  std::chrono::steady_clock::time_point last_tick_{};
  bool valid_ = false;
  bool has_tick_ = false;
  bool active_ = false;
};

}  // namespace nv::lottie_cxx
