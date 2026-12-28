// Zero-allocation `NVLT` v2 keyframe track, property slot override, gradient stop, dash pattern,
// bezier path keyframe, and layer transform evaluation helpers.
#pragma once

#include "playback.hpp"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <span>
#include <vector>

#ifdef slots
#pragma push_macro("slots")
#undef slots
#define NV_LOTTIE_TRACKS_POP_SLOTS 1
#endif

namespace nv::lottie_cxx {

struct GradientStop {
  float offset = 0.0f;
  uint8_t r = 0, g = 0, b = 0, a = 0;
};

struct LottieEvalOptions {
  LottieSlotOverridesView slots{};
  bool has_primary_color = false;
  uint32_t primary_color = 0u;  // packed RGBA8888: r | g<<8 | b<<16 | a<<24
  bool mirror_x = false;
};

inline uint8_t norm_to_u8(float x) noexcept {
  return static_cast<uint8_t>(std::clamp(std::lround(std::clamp(x, 0.0f, 1.0f) * 255.0f), 0L, 255L));
}

// Shared O(log K) keyframe bracket lookup across numeric tracks, gradient tracks, and path KFs.
struct KfBracket {
  uint32_t i0 = 0u;
  uint32_t i1 = 0u;
  bool single = true;
};

inline KfBracket find_kf_bracket(std::span<const uint32_t> words, size_t section_off, size_t stride,
                                 uint32_t first, uint32_t count, float frame) noexcept {
  auto time_at = [&](uint32_t k) noexcept {
    return bits_to_f32(words[section_off + static_cast<size_t>(first + k) * stride]);
  };
  if (count <= 1u || frame <= time_at(0u)) return {first, first, true};
  if (frame >= time_at(count - 1u)) return {first + count - 1u, first + count - 1u, true};
  uint32_t lo = 0u, hi = count - 1u;
  while (lo + 1u < hi) {
    const uint32_t mid = (lo + hi) >> 1u;
    if (time_at(mid) <= frame) lo = mid; else hi = mid;
  }
  return {first + lo, first + lo + 1u, false};
}

inline bool slot_kind_matches(uint32_t expected_kind, uint32_t entry_kind,
                              uint32_t track_dims) noexcept {
  if (track_dims >= 3u) {
    const bool exp_c4 =
        (expected_kind == NV_LOTTIE_SLOT_COLOR || expected_kind == NV_LOTTIE_SLOT_VEC4);
    const bool ent_c4 =
        (entry_kind == NV_LOTTIE_SLOT_COLOR || entry_kind == NV_LOTTIE_SLOT_VEC4);
    return exp_c4 && ent_c4;
  }
  if (track_dims == 2u) {
    return expected_kind == NV_LOTTIE_SLOT_VEC2 && entry_kind == NV_LOTTIE_SLOT_VEC2;
  }
  return expected_kind == NV_LOTTIE_SLOT_SCALAR && entry_kind == NV_LOTTIE_SLOT_SCALAR;
}

inline bool eval_track(std::span<const uint32_t> words, const LottieHeader& h, uint32_t track_id,
                       float frame, const LottieEvalOptions& opts, float out[4], bool& has_alpha,
                       bool allow_slot = true) noexcept {
  has_alpha = false;
  if (track_id == NV_LOTTIE_NONE_INDEX || track_id >= h.track_count) return false;
  const size_t tb = h.off_tracks + static_cast<size_t>(track_id) * NV_LOTTIE_TRACK_WORDS;
  const uint32_t dims = std::min<uint32_t>(words[tb], 4u);
  if (allow_slot) {
    const uint32_t slot_idx = words[tb + 3];
    if (slot_idx != NV_LOTTIE_NONE_INDEX && slot_idx < h.slot_count) {
      const size_t sb = h.off_slots + static_cast<size_t>(slot_idx) * NV_LOTTIE_SLOT_WORDS;
      const uint64_t key = read_u64_pair(words, sb);
      const uint32_t expected_kind = words[sb + 2];
      float tmp[4] = {};
      uint32_t entry_kind = 0u;
      if (!opts.slots.empty() && opts.slots.get(key, tmp, &entry_kind) &&
          slot_kind_matches(expected_kind, entry_kind, dims)) {
        for (size_t c = 0u; c < 4u; ++c) out[c] = tmp[c];
        has_alpha = (entry_kind == NV_LOTTIE_SLOT_COLOR || entry_kind == NV_LOTTIE_SLOT_VEC4);
        return true;
      }
      if (key == kKeyColorPrimary && opts.has_primary_color && dims >= 3u &&
          (expected_kind == NV_LOTTIE_SLOT_COLOR || expected_kind == NV_LOTTIE_SLOT_VEC4)) {
        out[0] = static_cast<float>(opts.primary_color & 0xFFu) / 255.0f;
        out[1] = static_cast<float>((opts.primary_color >> 8u) & 0xFFu) / 255.0f;
        out[2] = static_cast<float>((opts.primary_color >> 16u) & 0xFFu) / 255.0f;
        out[3] = static_cast<float>((opts.primary_color >> 24u) & 0xFFu) / 255.0f;
        has_alpha = true;
        return true;
      }
      const uint32_t def_t = words[sb + 3];
      if (def_t != NV_LOTTIE_NONE_INDEX && def_t != track_id && def_t < h.track_count) {
        return eval_track(words, h, def_t, frame, opts, out, has_alpha, false);
      }
    }
  }

  const uint32_t first = words[tb + 1];
  const uint32_t kf_count = words[tb + 2];
  has_alpha = (dims >= 4u);
  auto read_f = [&](size_t foff) noexcept {
    for (uint32_t i = 0; i < dims; ++i) out[i] = bits_to_f32(words[h.off_floats + foff + i]);
  };
  if (kf_count == 0u) { read_f(first); return true; }

  const KfBracket br = find_kf_bracket(words, h.off_keyframes, NV_LOTTIE_KEYFRAME_WORDS, first, kf_count, frame);
  const size_t k0 = h.off_keyframes + static_cast<size_t>(br.i0) * NV_LOTTIE_KEYFRAME_WORDS;
  if (br.single) { read_f(words[k0 + 1]); return true; }
  const size_t k1 = h.off_keyframes + static_cast<size_t>(br.i1) * NV_LOTTIE_KEYFRAME_WORDS;
  const float ta = bits_to_f32(words[k0]), tb_t = bits_to_f32(words[k1]);
  const size_t vo0 = words[k0 + 1], vo1 = words[k1 + 1];
  if ((words[k0 + 6] & 1u) != 0u || std::fabs(tb_t - ta) <= 1e-6f) { read_f(vo0); return true; }
  const float u = std::clamp((frame - ta) / (tb_t - ta), 0.0f, 1.0f);
  const float e = solve_cubic_bezier_easing(
      u, bits_to_f32(words[k0 + 2]), bits_to_f32(words[k0 + 3]), bits_to_f32(words[k0 + 4]),
      bits_to_f32(words[k0 + 5]));
  for (uint32_t i = 0; i < dims; ++i) {
    const float a = bits_to_f32(words[h.off_floats + vo0 + i]);
    out[i] = a + (bits_to_f32(words[h.off_floats + vo1 + i]) - a) * e;
  }
  return true;
}

inline float eval_1d(std::span<const uint32_t> w, const LottieHeader& h, uint32_t tid, float f,
                     float def, const LottieEvalOptions& opts) noexcept {
  float v[4] = {def, 0.0f, 0.0f, 0.0f};
  bool ha = false;
  eval_track(w, h, tid, f, opts, v, ha);
  return v[0];
}

inline void eval_2d(std::span<const uint32_t> w, const LottieHeader& h, uint32_t tid, float f,
                    float dx, float dy, const LottieEvalOptions& opts, float& ox, float& oy) noexcept {
  float v[4] = {dx, dy, 0.0f, 0.0f};
  bool ha = false;
  eval_track(w, h, tid, f, opts, v, ha);
  ox = v[0]; oy = v[1];
}

inline void eval_color_track(std::span<const uint32_t> w, const LottieHeader& h, uint32_t tid,
                             float f, const LottieEvalOptions& opts, float out[4]) noexcept {
  out[0] = 0.0f; out[1] = 0.0f; out[2] = 0.0f; out[3] = 1.0f;
  bool ha = false;
  if (eval_track(w, h, tid, f, opts, out, ha) && !ha) out[3] = 1.0f;
}

inline void eval_gradient_stops(std::span<const uint32_t> words, const LottieHeader& h, uint32_t gi,
                                float frame, float op_mul, std::vector<GradientStop>& out,
                                size_t& stop_start, size_t& stop_end) {
  stop_start = stop_end = out.size();
  if (gi >= h.gradient_count) return;
  const size_t gb = h.off_gradients + static_cast<size_t>(gi) * NV_LOTTIE_GRADIENT_WORDS;
  const uint32_t count = words[gb], first = words[gb + 1], kf_count = words[gb + 2];
  auto push = [&](float off, float r, float g, float b, float a) {
    out.push_back(GradientStop{std::clamp(off, 0.0f, 1.0f), norm_to_u8(r), norm_to_u8(g),
                               norm_to_u8(b), norm_to_u8(std::clamp(a, 0.0f, 1.0f) * op_mul)});
  };
  auto emit_stops = [&](size_t foff) {
    for (uint32_t i = 0u; i < count; ++i) {
      const size_t b = h.off_floats + foff + static_cast<size_t>(i) * 5u;
      push(bits_to_f32(words[b]), bits_to_f32(words[b + 1]), bits_to_f32(words[b + 2]),
           bits_to_f32(words[b + 3]), bits_to_f32(words[b + 4]));
    }
  };
  if (kf_count == 0u) {
    emit_stops(first);
  } else {
    const KfBracket br = find_kf_bracket(words, h.off_keyframes, NV_LOTTIE_KEYFRAME_WORDS, first, kf_count, frame);
    const size_t k0 = h.off_keyframes + static_cast<size_t>(br.i0) * NV_LOTTIE_KEYFRAME_WORDS;
    const size_t k1 = h.off_keyframes + static_cast<size_t>(br.i1) * NV_LOTTIE_KEYFRAME_WORDS;
    const float ta = bits_to_f32(words[k0]), tb_t = bits_to_f32(words[k1]);
    if (br.single || (words[k0 + 6] & 1u) != 0u || std::fabs(tb_t - ta) <= 1e-6f) {
      emit_stops(words[k0 + 1]);
    } else {
      const float u = std::clamp((frame - ta) / (tb_t - ta), 0.0f, 1.0f);
      const float e = solve_cubic_bezier_easing(
          u, bits_to_f32(words[k0 + 2]), bits_to_f32(words[k0 + 3]),
          bits_to_f32(words[k0 + 4]), bits_to_f32(words[k0 + 5]));
      const size_t vo0 = words[k0 + 1], vo1 = words[k1 + 1];
      for (uint32_t i = 0u; i < count; ++i) {
        const size_t b0 = h.off_floats + vo0 + static_cast<size_t>(i) * 5u;
        const size_t b1 = h.off_floats + vo1 + static_cast<size_t>(i) * 5u;
        auto lc = [&](size_t c) { const float a = bits_to_f32(words[b0 + c]); return a + (bits_to_f32(words[b1 + c]) - a) * e; };
        push(lc(0), lc(1), lc(2), lc(3), lc(4));
      }
    }
  }
  stop_end = out.size();
}

inline void eval_dashes(std::span<const uint32_t> words, const LottieHeader& h, uint32_t first_dash,
                        uint32_t dash_count, uint32_t offset_tid, float frame, float scale,
                        const LottieEvalOptions& opts, std::vector<float>& out,
                        size_t& dash_start, size_t& dash_end, float& dash_offset) {
  dash_start = dash_end = 0u;
  dash_offset = 0.0f;
  if (dash_count == 0u || first_dash + dash_count > h.dash_count) return;
  const size_t ds = out.size();
  float sum = 0.0f;
  for (uint32_t i = 0u; i < dash_count; ++i) {
    const size_t db = h.off_dashes + static_cast<size_t>(first_dash + i) * NV_LOTTIE_DASH_WORDS;
    const float v = std::max(eval_1d(words, h, words[db + 1], frame, 0.0f, opts) * scale, 0.0f);
    sum += v;
    out.push_back(v);
  }
  if (sum <= 1e-4f) { out.resize(ds); return; }
  const size_t raw_len = out.size() - ds;
  if ((raw_len & 1u) != 0u) {
    for (size_t i = 0; i < raw_len; ++i) out.push_back(out[ds + i]);
  }
  dash_start = ds;
  dash_end = out.size();
  dash_offset = eval_1d(words, h, offset_tid, frame, 0.0f, opts) * scale;
}

inline void emit_bezier_seg(const float a[6], const float b[6], const Affine2D& xf,
                            std::vector<PathCmd>& out) {
  if (std::fabs(a[4]) < 1e-5f && std::fabs(a[5]) < 1e-5f &&
      std::fabs(b[2]) < 1e-5f && std::fabs(b[3]) < 1e-5f) {
    float px, py;
    xf.transform_point(b[0], b[1], px, py);
    out.push_back(PathCmd::line_to(px, py));
  } else {
    float c1x, c1y, c2x, c2y, px, py;
    xf.transform_point(a[0] + a[4], a[1] + a[5], c1x, c1y);
    xf.transform_point(b[0] + b[2], b[1] + b[3], c2x, c2y);
    xf.transform_point(b[0], b[1], px, py);
    out.push_back(PathCmd::cubic_to(c1x, c1y, c2x, c2y, px, py));
  }
}

inline void emit_path_kfs(std::span<const uint32_t> words, const LottieHeader& h,
                          uint32_t first_pk, uint32_t cnt_pk, float frame, const Affine2D& xf,
                          std::vector<PathCmd>& out) {
  if (cnt_pk == 0u || first_pk + cnt_pk > h.path_kf_count) return;
  auto read_v = [&](size_t fo, uint32_t i, float v[6]) {
    const size_t base = h.off_floats + fo + static_cast<size_t>(i) * 6u;
    for (size_t c = 0; c < 6; ++c) v[c] = bits_to_f32(words[base + c]);
  };
  auto emit_verts = [&](uint32_t n, bool closed, auto&& get_v) {
    if (n == 0u) return;
    float fv[6];
    get_v(0u, fv);
    float p0x, p0y;
    xf.transform_point(fv[0], fv[1], p0x, p0y);
    out.push_back(PathCmd::move_to(p0x, p0y));
    const uint32_t segs = closed ? n : (n - 1u);
    for (uint32_t i = 0; i < segs; ++i) {
      float a[6], b[6];
      get_v(i, a);
      get_v((i + 1u) % n, b);
      emit_bezier_seg(a, b, xf, out);
    }
    if (closed) out.push_back(PathCmd::close());
  };

  const KfBracket br = find_kf_bracket(words, h.off_path_kfs, NV_LOTTIE_PATH_KF_WORDS, first_pk, cnt_pk, frame);
  const size_t p0b = h.off_path_kfs + static_cast<size_t>(br.i0) * NV_LOTTIE_PATH_KF_WORDS;
  const size_t p1b = h.off_path_kfs + static_cast<size_t>(br.i1) * NV_LOTTIE_PATH_KF_WORDS;
  const uint32_t n0 = words[p0b + 1], n1 = words[p1b + 1];
  const float ta = bits_to_f32(words[p0b]), tb = bits_to_f32(words[p1b]);
  const size_t fo0 = words[p0b + 2], fo1 = words[p1b + 2];
  const bool closed = (words[p0b + 7] & 2u) != 0u;
  if (br.single || (words[p0b + 7] & 1u) != 0u || n0 == 0u || n0 != n1 || std::fabs(tb - ta) <= 1e-6f) {
    emit_verts(n0, closed, [&](uint32_t i, float r[6]) { read_v(fo0, i, r); });
    return;
  }
  const float u = std::clamp((frame - ta) / (tb - ta), 0.0f, 1.0f);
  const float eased = solve_cubic_bezier_easing(
      u, bits_to_f32(words[p0b + 3]), bits_to_f32(words[p0b + 4]),
      bits_to_f32(words[p0b + 5]), bits_to_f32(words[p0b + 6]));
  emit_verts(n0, closed, [&](uint32_t i, float r[6]) {
    float a[6], b[6];
    read_v(fo0, i, a);
    read_v(fo1, i, b);
    for (int c = 0; c < 6; ++c) r[c] = a[c] + (b[c] - a[c]) * eased;
  });
}

inline void resolve_layer_xf(std::span<const uint32_t> words, const LottieHeader& h,
                             uint32_t layer_idx, float frame, const Affine2D& parent_xf,
                             float parent_op, const LottieEvalOptions& opts, Affine2D& out_xf,
                             float& out_op) noexcept {
  std::array<uint32_t, NV_LOTTIE_MAX_PARENT_DEPTH + 1> chain{};
  size_t len = 0;
  for (uint32_t cur = layer_idx; cur < h.layer_count && len <= NV_LOTTIE_MAX_PARENT_DEPTH;) {
    chain[len++] = cur;
    const uint32_t p = words[h.off_layers + static_cast<size_t>(cur) * NV_LOTTIE_LAYER_WORDS + 1];
    if (p == NV_LOTTIE_NONE_INDEX) break;
    cur = p;
  }
  Affine2D xf = parent_xf;
  for (size_t i = len; i > 0; --i) {
    const size_t lb = h.off_layers + static_cast<size_t>(chain[i - 1]) * NV_LOTTIE_LAYER_WORDS;
    float ax, ay, px, py, sx, sy;
    eval_2d(words, h, words[lb + 5], frame, 0.0f, 0.0f, opts, ax, ay);
    eval_2d(words, h, words[lb + 6], frame, 0.0f, 0.0f, opts, px, py);
    eval_2d(words, h, words[lb + 7], frame, 100.0f, 100.0f, opts, sx, sy);
    xf = xf.mul(Affine2D::from_lottie_transform(ax, ay, px, py, sx, sy,
                                                eval_1d(words, h, words[lb + 8], frame, 0.0f, opts)));
  }
  const size_t lb = h.off_layers + static_cast<size_t>(layer_idx) * NV_LOTTIE_LAYER_WORDS;
  out_xf = xf;
  out_op = parent_op * std::clamp(eval_1d(words, h, words[lb + 9], frame, 100.0f, opts) * 0.01f, 0.0f, 1.0f);
}

}  // namespace nv::lottie_cxx

#ifdef NV_LOTTIE_TRACKS_POP_SLOTS
#undef NV_LOTTIE_TRACKS_POP_SLOTS
#pragma pop_macro("slots")
#endif
