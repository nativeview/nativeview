// Standalone C++20 `NVLT` v2 Lottie player wrapping flat `nv.res.lottie` bytes, optional
// `nv.res.lottie_slots` overrides, named markers, `LottiePlayback`, `LottieEvaluator`,
// `LottieProps`, optional completion callback, and 0 Hz idle via `is_active()`.
#pragma once

#include <nv/lottie/evaluator.hpp>

#include <chrono>
#include <cstdint>
#include <cstring>
#include <functional>
#include <optional>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

#ifdef slots
#pragma push_macro("slots")
#undef slots
#define NV_LOTTIE_PLAYER_POP_SLOTS 1
#endif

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

  bool set_slots(std::span<const uint8_t> bytes) {
    slots_words_.clear();
    slots_view_ = LottieSlotOverridesView{};
    if (bytes.empty()) return true;
    if (bytes.size() < NV_LOTTIE_SLOTS_HEADER_WORDS * 4u || (bytes.size() & 3u) != 0u) return false;
    slots_words_.resize(bytes.size() / 4u);
    std::memcpy(slots_words_.data(), bytes.data(), bytes.size());
    if (!LottieSlotOverridesView::parse(slots_words_, slots_view_)) {
      slots_words_.clear();
      return false;
    }
    return true;
  }

  void clear_slots() noexcept {
    slots_words_.clear();
    slots_view_ = LottieSlotOverridesView{};
  }

  void set_props(const LottieProps& props) noexcept {
    props_ = props;
    refresh_active();
  }
  void set_playing(bool playing) noexcept { props_.playing = playing; refresh_active(); }
  void set_loop_mode(uint32_t loop_mode) noexcept { props_.loop_mode = loop_mode; refresh_active(); }
  void set_fit(uint32_t fit) noexcept { props_.fit = fit; }
  void set_speed(float speed) noexcept { props_.speed = speed; refresh_active(); }
  void set_progress(float progress) noexcept { props_.progress = progress; refresh_active(); }
  void set_segment(float start_frame, float end_frame) noexcept {
    props_.start_frame = start_frame;
    props_.end_frame = end_frame;
    refresh_active();
  }
  bool set_marker(uint64_t key64) noexcept {
    if (!valid_) return false;
    const auto m = find_marker(words_, header_, key64);
    if (!m) return false;
    props_.start_frame = m->start;
    props_.end_frame = m->end;
    refresh_active();
    return true;
  }
  bool set_marker(std::string_view name) noexcept { return set_marker(nv::host::xxh64(name)); }
  void set_tint(std::optional<uint32_t> rgba) noexcept { props_.tint_rgba = rgba; }
  void set_inherited_text_color(std::optional<uint32_t> rgba) noexcept {
    inherited_text_color_ = rgba;
  }
  void set_rtl(bool rtl) noexcept { is_rtl_ = rtl; }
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
    evaluator_.evaluate_frame(words_, header_, st.frame, eval_options());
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
  [[nodiscard]] std::span<const GradientStop> gradient_stops_for(const DrawCommand& cmd) const noexcept {
    return evaluator_.gradient_stops_for(cmd);
  }
  [[nodiscard]] std::span<const float> dashes_for(const DrawCommand& cmd) const noexcept {
    return evaluator_.dashes_for(cmd);
  }
  [[nodiscard]] Affine2D fit_transform(float width, float height) const noexcept {
    return compute_fit_transform(header_.width, header_.height, width, height, props_.fit);
  }

 private:
  [[nodiscard]] LottieEvalOptions eval_options() const noexcept {
    LottieEvalOptions opts{};
    if (!slots_view_.empty()) {
      opts.slots = slots_view_;
    } else if (!props_.slots_words.empty()) {
      (void)LottieSlotOverridesView::parse(props_.slots_words, opts.slots);
    }
    if (props_.tint_rgba.has_value()) {
      opts.has_primary_color = true;
      opts.primary_color = *props_.tint_rgba;
    } else if (props_.inherit_text_color() && inherited_text_color_.has_value()) {
      opts.has_primary_color = true;
      opts.primary_color = *inherited_text_color_;
    }
    opts.mirror_x = props_.mirror_x || (is_rtl_ && props_.mirror_directional());
    return opts;
  }

  void refresh_active() noexcept {
    active_ = valid_ && playback_.wants_tick(props_, header_);
    if (!active_) has_tick_ = false;
  }

  std::vector<uint32_t> words_;
  std::vector<uint32_t> slots_words_;
  LottieSlotOverridesView slots_view_{};
  LottieHeader header_{};
  LottieProps props_{};
  LottiePlayback playback_{};
  LottieEvaluator evaluator_{};
  CompleteCallback on_complete_{};
  std::chrono::steady_clock::time_point last_tick_{};
  std::optional<uint32_t> inherited_text_color_ = std::nullopt;
  bool is_rtl_ = false;
  bool valid_ = false;
  bool has_tick_ = false;
  bool active_ = false;
};

}  // namespace nv::lottie_cxx

#ifdef NV_LOTTIE_PLAYER_POP_SLOTS
#undef NV_LOTTIE_PLAYER_POP_SLOTS
#pragma pop_macro("slots")
#endif
