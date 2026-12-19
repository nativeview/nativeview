// Flat `nv.res.lottie` header parser, sanitized config, and zero-alloc playback clock shared
// across Apple CoreGraphics/SwiftUI, Windows Direct2D, Linux GTK4, and Linux Qt 6.
#pragma once

#include "geometry.hpp"
#include "trim.hpp"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <span>

namespace nv::lottie_cxx {

inline float bits_to_f32(uint32_t w) noexcept {
  float f = 0.0f;
  std::memcpy(&f, &w, sizeof(float));
  return f;
}

struct LottieHeader {
  uint64_t content_hash = 0;
  float width = 0.0f;
  float height = 0.0f;
  float fps = 60.0f;
  float in_frame = 0.0f;
  float out_frame = 0.0f;
  uint32_t layer_count = 0;
  uint32_t shape_count = 0;
  uint32_t track_count = 0;
  uint32_t keyframe_count = 0;
  uint32_t path_kf_count = 0;
  uint32_t float_count = 0;
  uint32_t comp_count = 0;
  size_t off_comps = 0;
  size_t off_layers = 0;
  size_t off_shapes = 0;
  size_t off_tracks = 0;
  size_t off_keyframes = 0;
  size_t off_path_kfs = 0;
  size_t off_floats = 0;
};

inline bool parse_header(std::span<const uint32_t> words, LottieHeader& out) noexcept {
  if (words.size() < NV_LOTTIE_HEADER_WORDS) return false;
  if (words[0] != NV_LOTTIE_ASSET_MAGIC || words[1] != NV_LOTTIE_ASSET_VERSION) return false;
  out.content_hash = static_cast<uint64_t>(words[2]) | (static_cast<uint64_t>(words[3]) << 32);
  out.width = bits_to_f32(words[4]);
  out.height = bits_to_f32(words[5]);
  out.fps = bits_to_f32(words[6]);
  out.in_frame = bits_to_f32(words[7]);
  out.out_frame = bits_to_f32(words[8]);
  if (!std::isfinite(out.width) || !std::isfinite(out.height) || out.width <= 0.0f ||
      out.height <= 0.0f || !std::isfinite(out.fps) || out.fps <= 0.0f ||
      !std::isfinite(out.in_frame) || !std::isfinite(out.out_frame) ||
      out.out_frame < out.in_frame) {
    return false;
  }
  out.layer_count = words[9];
  out.shape_count = words[10];
  out.track_count = words[11];
  out.keyframe_count = words[12];
  out.path_kf_count = words[13];
  out.float_count = words[14];
  out.comp_count = words[15];
  if (out.comp_count == 0u || out.layer_count > NV_LOTTIE_MAX_LAYERS ||
      out.shape_count > NV_LOTTIE_MAX_SHAPES) {
    return false;
  }
  out.off_comps = NV_LOTTIE_HEADER_WORDS;
  out.off_layers = out.off_comps + static_cast<size_t>(out.comp_count) * NV_LOTTIE_COMP_WORDS;
  out.off_shapes = out.off_layers + static_cast<size_t>(out.layer_count) * NV_LOTTIE_LAYER_WORDS;
  out.off_tracks = out.off_shapes + static_cast<size_t>(out.shape_count) * NV_LOTTIE_SHAPE_WORDS;
  out.off_keyframes = out.off_tracks + static_cast<size_t>(out.track_count) * NV_LOTTIE_TRACK_WORDS;
  out.off_path_kfs =
      out.off_keyframes + static_cast<size_t>(out.keyframe_count) * NV_LOTTIE_KEYFRAME_WORDS;
  out.off_floats =
      out.off_path_kfs + static_cast<size_t>(out.path_kf_count) * NV_LOTTIE_PATH_KF_WORDS;
  return out.off_floats + static_cast<size_t>(out.float_count) == words.size();
}

struct LottieConfig {
  bool playing = true;
  uint32_t loop_mode = NV_LOTTIE_LOOP_MODE_LOOP;
  uint32_t fit = NV_LOTTIE_FIT_CONTAIN;
  uint32_t flags = 0u;
  float speed = 1.0f;
  float progress = -1.0f;
  float start_frame = -1.0f;
  float end_frame = -1.0f;
  float reduced_motion_frame = -1.0f;
  uint32_t play_seq = 0u;

  constexpr bool reduced_motion() const noexcept {
    return (flags & NV_LOTTIE_FLAG_REDUCED_MOTION) != 0u;
  }
  inline bool has_scrub() const noexcept { return std::isfinite(progress) && progress >= 0.0f; }

  inline void resolve_segment(float in_f, float out_f, float& seg_s, float& seg_e) const noexcept {
    const float lo = std::min(in_f, out_f);
    const float hi = std::max(in_f, out_f);
    const float s = (std::isfinite(start_frame) && start_frame >= 0.0f)
                        ? std::clamp(start_frame, lo, hi)
                        : lo;
    const float e = (std::isfinite(end_frame) && end_frame >= 0.0f)
                        ? std::clamp(end_frame, lo, hi)
                        : hi;
    seg_s = std::min(s, e);
    seg_e = std::max(s, e);
  }
};

struct PlaybackStep {
  float frame = 0.0f;
  bool active = false;
  bool completed = false;
};

struct LottiePlaybackState {
  float frame = 0.0f;
  float ping_dir = 1.0f;
  bool initialized = false;
  bool completed = false;
  uint32_t last_play_seq = 0u;
  uint64_t last_asset_hash = 0u;

  inline bool wants_tick(const LottieConfig& cfg, const LottieHeader& h) const noexcept {
    if (cfg.reduced_motion() || cfg.has_scrub() || !cfg.playing) return false;
    const float sp = std::isfinite(cfg.speed) ? std::clamp(cfg.speed, -16.0f, 16.0f) : 1.0f;
    if (sp == 0.0f) return false;
    float seg_s = 0.0f, seg_e = 0.0f;
    cfg.resolve_segment(h.in_frame, h.out_frame, seg_s, seg_e);
    if ((seg_e - seg_s) <= 1e-4f) return false;
    if (cfg.loop_mode == NV_LOTTIE_LOOP_MODE_ONCE && initialized && completed &&
        last_play_seq == cfg.play_seq && last_asset_hash == h.content_hash) {
      return false;
    }
    return true;
  }

  inline PlaybackStep step(const LottieConfig& cfg, const LottieHeader& h, float dt_s) noexcept {
    float seg_s = 0.0f, seg_e = 0.0f;
    cfg.resolve_segment(h.in_frame, h.out_frame, seg_s, seg_e);
    const float span = std::max(seg_e - seg_s, 0.0f);
    const float speed = std::isfinite(cfg.speed) ? std::clamp(cfg.speed, -16.0f, 16.0f) : 1.0f;

    if (!initialized || last_asset_hash != h.content_hash || last_play_seq != cfg.play_seq) {
      initialized = true;
      last_asset_hash = h.content_hash;
      last_play_seq = cfg.play_seq;
      completed = false;
      ping_dir = 1.0f;
      frame = (speed < 0.0f) ? seg_e : seg_s;
    }

    if (cfg.reduced_motion()) {
      const float poster =
          (std::isfinite(cfg.reduced_motion_frame) && cfg.reduced_motion_frame >= 0.0f)
              ? std::clamp(cfg.reduced_motion_frame, seg_s, seg_e)
              : seg_s;
      frame = poster;
      return PlaybackStep{frame, false, false};
    }

    if (cfg.has_scrub()) {
      const float p = std::clamp(cfg.progress, 0.0f, 1.0f);
      frame = seg_s + p * span;
      completed = false;
      return PlaybackStep{frame, false, false};
    }

    frame = std::clamp(frame, seg_s, seg_e);
    if (!cfg.playing || speed == 0.0f || span <= 1e-4f) {
      return PlaybackStep{frame, false, false};
    }
    if (cfg.loop_mode == NV_LOTTIE_LOOP_MODE_ONCE && completed) {
      return PlaybackStep{frame, false, false};
    }

    const float max_dt = static_cast<float>(NV_LOTTIE_MAX_DT_MS) * 0.001f;
    const float dt = (std::isfinite(dt_s) && dt_s > 0.0f) ? std::min(dt_s, max_dt) : 0.0f;
    const float dir = (cfg.loop_mode == NV_LOTTIE_LOOP_MODE_PING_PONG) ? ping_dir : 1.0f;
    float next = frame + dt * h.fps * speed * dir;
    bool just_completed = false;

    if (cfg.loop_mode == NV_LOTTIE_LOOP_MODE_ONCE) {
      if (speed > 0.0f && next >= seg_e) {
        next = seg_e;
        completed = true;
        just_completed = true;
      } else if (speed < 0.0f && next <= seg_s) {
        next = seg_s;
        completed = true;
        just_completed = true;
      }
    } else if (cfg.loop_mode == NV_LOTTIE_LOOP_MODE_LOOP) {
      completed = false;
      next = seg_s + pos_fmod(next - seg_s, span);
    } else {
      completed = false;
      const float period = span * 2.0f;
      float rel = next - seg_s;
      if (rel > span || rel < 0.0f) {
        const float phase = pos_fmod(rel, period);
        if (phase > span) {
          rel = period - phase;
          ping_dir = -ping_dir;
        } else {
          rel = phase;
          if (next < seg_s) ping_dir = -ping_dir;
        }
      }
      next = seg_s + std::clamp(rel, 0.0f, span);
    }

    frame = std::clamp(next, seg_s, seg_e);
    const bool active = !(cfg.loop_mode == NV_LOTTIE_LOOP_MODE_ONCE && completed);
    return PlaybackStep{frame, active, just_completed};
  }
};

}  // namespace nv::lottie_cxx
