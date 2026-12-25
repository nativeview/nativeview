// Flat `nv.res.lottie` (`NVLT` v2) & `nv.res.lottie_slots` (`NVLS` v1) parsers, sanitized config,
// named markers, and zero-alloc playback clock shared across Apple, Windows, GTK4, and Qt 6.
#pragma once

#include "geometry.hpp"
#include "trim.hpp"

#include <nv/host/xxh64.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>

namespace nv::lottie_cxx {

inline constexpr uint64_t kKeyColorPrimary = nv::host::const_id("color.primary");

inline float bits_to_f32(uint32_t w) noexcept {
  float f = 0.0f;
  std::memcpy(&f, &w, sizeof(float));
  return f;
}

inline uint64_t read_u64_pair(std::span<const uint32_t> words, size_t base) noexcept {
  return static_cast<uint64_t>(words[base]) | (static_cast<uint64_t>(words[base + 1]) << 32);
}

struct LottieMarkerRange {
  float start = 0.0f;
  float end = 0.0f;
};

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
  uint32_t marker_count = 0;
  uint32_t slot_count = 0;
  uint32_t gradient_count = 0;
  uint32_t dash_count = 0;
  size_t off_comps = 0;
  size_t off_layers = 0;
  size_t off_shapes = 0;
  size_t off_tracks = 0;
  size_t off_keyframes = 0;
  size_t off_path_kfs = 0;
  size_t off_markers = 0;
  size_t off_slots = 0;
  size_t off_gradients = 0;
  size_t off_dashes = 0;
  size_t off_floats = 0;
};

}  // namespace nv::lottie_cxx

#include "validate.hpp"

namespace nv::lottie_cxx {

inline bool parse_header(std::span<const uint32_t> words, LottieHeader& out) noexcept {
  if (words.size() < NV_LOTTIE_HEADER_WORDS) return false;
  if (words[0] != NV_LOTTIE_ASSET_MAGIC || words[1] != NV_LOTTIE_ASSET_VERSION) return false;
  out.content_hash = read_u64_pair(words, 2u);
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
  out.marker_count = words[16];
  out.slot_count = words[17];
  out.gradient_count = words[18];
  out.dash_count = words[19];
  if (out.comp_count == 0u || out.layer_count > NV_LOTTIE_MAX_LAYERS ||
      out.shape_count > NV_LOTTIE_MAX_SHAPES || out.marker_count > NV_LOTTIE_MAX_MARKERS ||
      out.slot_count > NV_LOTTIE_MAX_SLOTS || out.gradient_count > NV_LOTTIE_MAX_GRADIENTS ||
      out.dash_count > NV_LOTTIE_MAX_DASHES) {
    return false;
  }
  const uint64_t total_u64 =
      static_cast<uint64_t>(NV_LOTTIE_HEADER_WORDS) +
      static_cast<uint64_t>(out.comp_count) * NV_LOTTIE_COMP_WORDS +
      static_cast<uint64_t>(out.layer_count) * NV_LOTTIE_LAYER_WORDS +
      static_cast<uint64_t>(out.shape_count) * NV_LOTTIE_SHAPE_WORDS +
      static_cast<uint64_t>(out.track_count) * NV_LOTTIE_TRACK_WORDS +
      static_cast<uint64_t>(out.keyframe_count) * NV_LOTTIE_KEYFRAME_WORDS +
      static_cast<uint64_t>(out.path_kf_count) * NV_LOTTIE_PATH_KF_WORDS +
      static_cast<uint64_t>(out.marker_count) * NV_LOTTIE_MARKER_WORDS +
      static_cast<uint64_t>(out.slot_count) * NV_LOTTIE_SLOT_WORDS +
      static_cast<uint64_t>(out.gradient_count) * NV_LOTTIE_GRADIENT_WORDS +
      static_cast<uint64_t>(out.dash_count) * NV_LOTTIE_DASH_WORDS +
      static_cast<uint64_t>(out.float_count);
  if (total_u64 != static_cast<uint64_t>(words.size())) return false;
  out.off_comps = NV_LOTTIE_HEADER_WORDS;
  out.off_layers = out.off_comps + static_cast<size_t>(out.comp_count) * NV_LOTTIE_COMP_WORDS;
  out.off_shapes = out.off_layers + static_cast<size_t>(out.layer_count) * NV_LOTTIE_LAYER_WORDS;
  out.off_tracks = out.off_shapes + static_cast<size_t>(out.shape_count) * NV_LOTTIE_SHAPE_WORDS;
  out.off_keyframes = out.off_tracks + static_cast<size_t>(out.track_count) * NV_LOTTIE_TRACK_WORDS;
  out.off_path_kfs =
      out.off_keyframes + static_cast<size_t>(out.keyframe_count) * NV_LOTTIE_KEYFRAME_WORDS;
  out.off_markers =
      out.off_path_kfs + static_cast<size_t>(out.path_kf_count) * NV_LOTTIE_PATH_KF_WORDS;
  out.off_slots = out.off_markers + static_cast<size_t>(out.marker_count) * NV_LOTTIE_MARKER_WORDS;
  out.off_gradients = out.off_slots + static_cast<size_t>(out.slot_count) * NV_LOTTIE_SLOT_WORDS;
  out.off_dashes =
      out.off_gradients + static_cast<size_t>(out.gradient_count) * NV_LOTTIE_GRADIENT_WORDS;
  out.off_floats = out.off_dashes + static_cast<size_t>(out.dash_count) * NV_LOTTIE_DASH_WORDS;
  return detail::validate_sections(words, out);
}

// O(log M) binary search over sorted named markers in a validated `NVLT` v2 word slab.
inline std::optional<LottieMarkerRange> find_marker(std::span<const uint32_t> words,
                                                    const LottieHeader& h,
                                                    uint64_t key64) noexcept {
  if (h.marker_count == 0u || h.off_markers + static_cast<size_t>(h.marker_count) * NV_LOTTIE_MARKER_WORDS > words.size()) {
    return std::nullopt;
  }
  uint32_t lo = 0u, hi = h.marker_count;
  while (lo < hi) {
    const uint32_t mid = lo + ((hi - lo) >> 1u);
    const size_t base = h.off_markers + static_cast<size_t>(mid) * NV_LOTTIE_MARKER_WORDS;
    const uint64_t k = read_u64_pair(words, base);
    if (k == key64) {
      const float t = bits_to_f32(words[base + 2]);
      const float dur = std::max(bits_to_f32(words[base + 3]), 0.0f);
      return LottieMarkerRange{t, t + dur};
    }
    if (k < key64) lo = mid + 1u;
    else hi = mid;
  }
  return std::nullopt;
}

// Zero-copy O(log N) reader over validated `nv.res.lottie_slots` (`NVLS` v1) flat words.
class LottieSlotOverridesView {
 public:
  static inline bool parse(std::span<const uint32_t> words, LottieSlotOverridesView& out) noexcept {
    out = LottieSlotOverridesView{};
    if (words.size() < NV_LOTTIE_SLOTS_HEADER_WORDS) return false;
    if (words[0] != NV_LOTTIE_SLOTS_MAGIC || words[1] != NV_LOTTIE_SLOTS_VERSION) return false;
    const uint32_t count = words[2];
    if (count > NV_LOTTIE_MAX_SLOT_OVERRIDES) return false;
    const size_t expected =
        NV_LOTTIE_SLOTS_HEADER_WORDS + static_cast<size_t>(count) * NV_LOTTIE_SLOTS_ENTRY_WORDS;
    if (words.size() != expected) return false;
    uint64_t prev = 0u;
    for (uint32_t i = 0u; i < count; ++i) {
      const size_t base =
          NV_LOTTIE_SLOTS_HEADER_WORDS + static_cast<size_t>(i) * NV_LOTTIE_SLOTS_ENTRY_WORDS;
      const uint64_t key = read_u64_pair(words, base);
      if (i > 0u && key <= prev) return false;
      prev = key;
      if (words[base + 2] > NV_LOTTIE_SLOT_VEC4) return false;
      for (size_t c = 0u; c < 4u; ++c) {
        if (!std::isfinite(bits_to_f32(words[base + 3u + c]))) return false;
      }
    }
    out.words_ = words;
    out.count_ = count;
    return true;
  }

  inline bool get(uint64_t key64, float out[4], uint32_t* out_kind = nullptr) const noexcept {
    if (count_ == 0u) return false;
    uint32_t lo = 0u, hi = count_;
    while (lo < hi) {
      const uint32_t mid = lo + ((hi - lo) >> 1u);
      const size_t base =
          NV_LOTTIE_SLOTS_HEADER_WORDS + static_cast<size_t>(mid) * NV_LOTTIE_SLOTS_ENTRY_WORDS;
      const uint64_t k = read_u64_pair(words_, base);
      if (k == key64) {
        if (out_kind != nullptr) *out_kind = words_[base + 2];
        for (size_t c = 0u; c < 4u; ++c) out[c] = bits_to_f32(words_[base + 3u + c]);
        return true;
      }
      if (k < key64) lo = mid + 1u;
      else hi = mid;
    }
    return false;
  }

  constexpr bool empty() const noexcept { return count_ == 0u; }
  constexpr uint32_t size() const noexcept { return count_; }

 private:
  std::span<const uint32_t> words_{};
  uint32_t count_ = 0u;
};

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
  std::optional<uint32_t> tint_rgba = std::nullopt;
  std::span<const uint32_t> slots_words{};
  bool mirror_x = false;

  constexpr bool reduced_motion() const noexcept {
    return (flags & NV_LOTTIE_FLAG_REDUCED_MOTION) != 0u;
  }
  constexpr bool mirror_directional() const noexcept {
    return (flags & NV_LOTTIE_FLAG_MIRROR_DIRECTIONAL) != 0u;
  }
  constexpr bool inherit_text_color() const noexcept {
    return (flags & NV_LOTTIE_FLAG_INHERIT_TEXT_COLOR) != 0u;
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
      const float lo = std::min(h.in_frame, h.out_frame);
      const float hi = std::max(h.in_frame, h.out_frame);
      const float poster =
          (std::isfinite(cfg.reduced_motion_frame) && cfg.reduced_motion_frame >= 0.0f)
              ? std::clamp(cfg.reduced_motion_frame, lo, hi)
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
