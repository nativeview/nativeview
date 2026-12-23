// Shared C++20 zero-alloc frame evaluator used by Apple CoreGraphics/SwiftUI, Windows Direct2D,
// Linux GTK4 Cairo, and Linux Qt 6.
#pragma once

#include "playback.hpp"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <span>
#include <vector>

namespace nv::lottie_cxx {

struct DrawCommand {
  size_t cmd_start = 0;
  size_t cmd_end = 0;
  bool is_stroke = false;
  uint8_t r = 0, g = 0, b = 0, a = 0;
  bool even_odd = false;
  float stroke_width = 1.0f;
  uint8_t cap = 1;   // 0=butt, 1=round, 2=square
  uint8_t join = 1;  // 0=miter, 1=round, 2=bevel
  float miter_limit = 4.0f;
};

struct ActiveTrim {
  bool present = false;
  float start = 0.0f;
  float end = 100.0f;
  float offset = 0.0f;
  bool individual = false;
};

class LottieEvaluator {
 public:
  LottieEvaluator() {
    commands_.reserve(64);
    path_cmds_.reserve(512);
    geo_cmds_.reserve(512);
    trimmed_cmds_.reserve(512);
    trim_segs_.reserve(512);
    trim_ranges_.reserve(32);
    child_indices_.reserve(64);
  }

  void evaluate_frame(std::span<const uint32_t> words, const LottieHeader& h, float frame) {
    commands_.clear();
    path_cmds_.clear();
    geo_cmds_.clear();
    child_indices_.clear();
    const float safe_f = std::isfinite(frame) ? frame : 0.0f;
    eval_comp(words, h, 0u, safe_f, Affine2D::identity(), 1.0f, 0u);
  }

  std::span<const DrawCommand> commands() const noexcept { return commands_; }
  std::span<const PathCmd> path_cmds_for(const DrawCommand& cmd) const noexcept {
    if (cmd.cmd_start >= cmd.cmd_end || cmd.cmd_end > path_cmds_.size()) return {};
    return std::span<const PathCmd>(path_cmds_.data() + cmd.cmd_start, cmd.cmd_end - cmd.cmd_start);
  }

 private:
  static inline void eval_track(std::span<const uint32_t> words, const LottieHeader& h,
                                uint32_t track_id, float frame, float out[4]) noexcept {
    if (track_id == NV_LOTTIE_NONE_INDEX || track_id >= h.track_count) return;
    const size_t tb = h.off_tracks + static_cast<size_t>(track_id) * NV_LOTTIE_TRACK_WORDS;
    const uint32_t dims = std::min<uint32_t>(words[tb], 4u);
    const size_t first = words[tb + 1];
    const uint32_t kf_count = words[tb + 2];

    if (kf_count == 0u) {
      for (uint32_t i = 0; i < dims; ++i) out[i] = bits_to_f32(words[h.off_floats + first + i]);
      return;
    }
    const size_t fkb = h.off_keyframes + first * NV_LOTTIE_KEYFRAME_WORDS;
    if (frame <= bits_to_f32(words[fkb]) || kf_count == 1u) {
      const size_t vo = words[fkb + 1];
      for (uint32_t i = 0; i < dims; ++i) out[i] = bits_to_f32(words[h.off_floats + vo + i]);
      return;
    }
    const size_t lkb = h.off_keyframes + (first + kf_count - 1u) * NV_LOTTIE_KEYFRAME_WORDS;
    if (frame >= bits_to_f32(words[lkb])) {
      const size_t vo = words[lkb + 1];
      for (uint32_t i = 0; i < dims; ++i) out[i] = bits_to_f32(words[h.off_floats + vo + i]);
      return;
    }

    uint32_t lo = 0u, hi = kf_count - 1u;
    while (lo + 1u < hi) {
      const uint32_t mid = (lo + hi) >> 1u;
      if (bits_to_f32(words[h.off_keyframes + (first + mid) * NV_LOTTIE_KEYFRAME_WORDS]) <= frame) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    const size_t k0 = h.off_keyframes + (first + lo) * NV_LOTTIE_KEYFRAME_WORDS;
    const size_t k1 = h.off_keyframes + (first + lo + 1u) * NV_LOTTIE_KEYFRAME_WORDS;
    const float ta = bits_to_f32(words[k0]);
    const float tb_t = bits_to_f32(words[k1]);
    const size_t vo0 = words[k0 + 1];
    const size_t vo1 = words[k1 + 1];
    const bool hold = (words[k0 + 6] & 1u) != 0u;
    if (hold || std::fabs(tb_t - ta) <= 1e-6f) {
      for (uint32_t i = 0; i < dims; ++i) out[i] = bits_to_f32(words[h.off_floats + vo0 + i]);
      return;
    }
    const float u = std::clamp((frame - ta) / (tb_t - ta), 0.0f, 1.0f);
    const float eased = solve_cubic_bezier_easing(
        u, bits_to_f32(words[k0 + 2]), bits_to_f32(words[k0 + 3]), bits_to_f32(words[k0 + 4]),
        bits_to_f32(words[k0 + 5]));
    for (uint32_t i = 0; i < dims; ++i) {
      const float a = bits_to_f32(words[h.off_floats + vo0 + i]);
      const float b = bits_to_f32(words[h.off_floats + vo1 + i]);
      out[i] = a + (b - a) * eased;
    }
  }

  static inline float eval_1d(std::span<const uint32_t> w, const LottieHeader& h, uint32_t tid,
                              float f, float def) noexcept {
    float v[4] = {def, 0.0f, 0.0f, 0.0f};
    eval_track(w, h, tid, f, v);
    return v[0];
  }
  static inline void eval_2d(std::span<const uint32_t> w, const LottieHeader& h, uint32_t tid,
                             float f, float dx, float dy, float& ox, float& oy) noexcept {
    float v[4] = {dx, dy, 0.0f, 0.0f};
    eval_track(w, h, tid, f, v);
    ox = v[0];
    oy = v[1];
  }
  static inline void eval_3d(std::span<const uint32_t> w, const LottieHeader& h, uint32_t tid,
                             float f, float out[3]) noexcept {
    float v[4] = {0.0f, 0.0f, 0.0f, 0.0f};
    eval_track(w, h, tid, f, v);
    out[0] = v[0];
    out[1] = v[1];
    out[2] = v[2];
  }

  static inline void emit_bezier_seg(const float a[6], const float b[6], const Affine2D& xf,
                                     std::vector<PathCmd>& out) {
    const bool straight = std::fabs(a[4]) < 1e-5f && std::fabs(a[5]) < 1e-5f &&
                          std::fabs(b[2]) < 1e-5f && std::fabs(b[3]) < 1e-5f;
    if (straight) {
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

  static void emit_path_kfs(std::span<const uint32_t> words, const LottieHeader& h,
                            uint32_t first_pk, uint32_t cnt_pk, float frame, const Affine2D& xf,
                            std::vector<PathCmd>& out) {
    if (cnt_pk == 0u || first_pk + cnt_pk > h.path_kf_count) return;
    auto read_v = [&](size_t fo, uint32_t i, float v[6]) {
      const size_t base = h.off_floats + fo + static_cast<size_t>(i) * 6u;
      for (size_t c = 0; c < 6; ++c) v[c] = bits_to_f32(words[base + c]);
    };
    auto emit_single = [&](uint32_t pk_idx) {
      const size_t pb = h.off_path_kfs + static_cast<size_t>(pk_idx) * NV_LOTTIE_PATH_KF_WORDS;
      const uint32_t n = words[pb + 1];
      if (n == 0u) return;
      const size_t fo = words[pb + 2];
      const bool closed = (words[pb + 7] & 2u) != 0u;
      float first_v[6];
      read_v(fo, 0u, first_v);
      float p0x, p0y;
      xf.transform_point(first_v[0], first_v[1], p0x, p0y);
      out.push_back(PathCmd::move_to(p0x, p0y));
      const uint32_t segs = closed ? n : (n > 0u ? n - 1u : 0u);
      for (uint32_t i = 0; i < segs; ++i) {
        float a[6], b[6];
        read_v(fo, i, a);
        read_v(fo, (i + 1u) % n, b);
        emit_bezier_seg(a, b, xf, out);
      }
      if (closed) out.push_back(PathCmd::close());
    };

    if (cnt_pk == 1u) { emit_single(first_pk); return; }
    if (frame <= bits_to_f32(words[h.off_path_kfs + static_cast<size_t>(first_pk) * NV_LOTTIE_PATH_KF_WORDS])) {
      emit_single(first_pk);
      return;
    }
    const uint32_t last_idx = first_pk + cnt_pk - 1u;
    if (frame >= bits_to_f32(words[h.off_path_kfs + static_cast<size_t>(last_idx) * NV_LOTTIE_PATH_KF_WORDS])) {
      emit_single(last_idx);
      return;
    }

    uint32_t lo = 0u, hi = cnt_pk - 1u;
    while (lo + 1u < hi) {
      const uint32_t mid = (lo + hi) >> 1u;
      if (bits_to_f32(words[h.off_path_kfs + static_cast<size_t>(first_pk + mid) * NV_LOTTIE_PATH_KF_WORDS]) <= frame) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    const uint32_t idx0 = first_pk + lo;
    const uint32_t idx1 = idx0 + 1u;
    const size_t p0b = h.off_path_kfs + static_cast<size_t>(idx0) * NV_LOTTIE_PATH_KF_WORDS;
    const size_t p1b = h.off_path_kfs + static_cast<size_t>(idx1) * NV_LOTTIE_PATH_KF_WORDS;
    const uint32_t n0 = words[p0b + 1], n1 = words[p1b + 1];
    const bool hold = (words[p0b + 7] & 1u) != 0u;
    const float ta = bits_to_f32(words[p0b]), tb = bits_to_f32(words[p1b]);
    if (hold || n0 == 0u || n0 != n1 || std::fabs(tb - ta) <= 1e-6f) {
      emit_single(idx0);
      return;
    }
    const float u = std::clamp((frame - ta) / (tb - ta), 0.0f, 1.0f);
    const float eased = solve_cubic_bezier_easing(
        u, bits_to_f32(words[p0b + 3]), bits_to_f32(words[p0b + 4]),
        bits_to_f32(words[p0b + 5]), bits_to_f32(words[p0b + 6]));
    const size_t fo0 = words[p0b + 2], fo1 = words[p1b + 2];
    const bool closed = (words[p0b + 7] & 2u) != 0u;

    auto lerp_v = [&](uint32_t i, float r[6]) {
      float a[6], b[6];
      read_v(fo0, i, a);
      read_v(fo1, i, b);
      for (int c = 0; c < 6; ++c) r[c] = a[c] + (b[c] - a[c]) * eased;
    };
    float first_v[6];
    lerp_v(0u, first_v);
    float spx, spy;
    xf.transform_point(first_v[0], first_v[1], spx, spy);
    out.push_back(PathCmd::move_to(spx, spy));
    const uint32_t segs = closed ? n0 : (n0 > 0u ? n0 - 1u : 0u);
    for (uint32_t i = 0; i < segs; ++i) {
      float a[6], b[6];
      lerp_v(i, a);
      lerp_v((i + 1u) % n0, b);
      emit_bezier_seg(a, b, xf, out);
    }
    if (closed) out.push_back(PathCmd::close());
  }

  static void resolve_layer_xf(std::span<const uint32_t> words, const LottieHeader& h,
                               uint32_t layer_idx, float frame, const Affine2D& parent_xf,
                               float parent_op, Affine2D& out_xf, float& out_op) noexcept {
    std::array<uint32_t, NV_LOTTIE_MAX_PARENT_DEPTH + 1> chain{};
    size_t len = 0;
    uint32_t cur = layer_idx;
    while (cur < h.layer_count && len <= NV_LOTTIE_MAX_PARENT_DEPTH) {
      chain[len++] = cur;
      const uint32_t p = words[h.off_layers + static_cast<size_t>(cur) * NV_LOTTIE_LAYER_WORDS + 1];
      if (p == NV_LOTTIE_NONE_INDEX) break;
      cur = p;
    }
    Affine2D xf = parent_xf;
    for (size_t i = len; i > 0; --i) {
      const size_t lb = h.off_layers + static_cast<size_t>(chain[i - 1]) * NV_LOTTIE_LAYER_WORDS;
      float ax, ay, px, py, sx, sy;
      eval_2d(words, h, words[lb + 5], frame, 0.0f, 0.0f, ax, ay);
      eval_2d(words, h, words[lb + 6], frame, 0.0f, 0.0f, px, py);
      eval_2d(words, h, words[lb + 7], frame, 100.0f, 100.0f, sx, sy);
      const float rot = eval_1d(words, h, words[lb + 8], frame, 0.0f);
      xf = xf.mul(Affine2D::from_lottie_transform(ax, ay, px, py, sx, sy, rot));
    }
    const size_t lb = h.off_layers + static_cast<size_t>(layer_idx) * NV_LOTTIE_LAYER_WORDS;
    const float own_op = std::clamp(eval_1d(words, h, words[lb + 9], frame, 100.0f) * 0.01f, 0.0f, 1.0f);
    out_xf = xf;
    out_op = parent_op * own_op;
  }

  void eval_comp(std::span<const uint32_t> words, const LottieHeader& h, uint32_t comp_idx,
                 float frame, const Affine2D& parent_xf, float parent_op, uint32_t depth) {
    if (depth > NV_LOTTIE_MAX_PRECOMP_DEPTH || comp_idx >= h.comp_count) return;
    const size_t cb = h.off_comps + static_cast<size_t>(comp_idx) * NV_LOTTIE_COMP_WORDS;
    const uint32_t first_l = words[cb];
    const uint32_t cnt_l = words[cb + 1];

    for (uint32_t rev = cnt_l; rev > 0u; --rev) {
      const uint32_t li = first_l + (rev - 1u);
      if (li >= h.layer_count) continue;
      const size_t lb = h.off_layers + static_cast<size_t>(li) * NV_LOTTIE_LAYER_WORDS;
      if ((words[lb + 15] & 1u) != 0u) continue;
      const float ip = bits_to_f32(words[lb + 2]);
      const float op = bits_to_f32(words[lb + 3]);
      if (frame < ip || frame >= op) {
        if (!(frame == op && std::fabs(op - ip) > 1e-4f && frame == h.out_frame)) continue;
      }

      Affine2D layer_xf;
      float layer_op = 1.0f;
      resolve_layer_xf(words, h, li, frame, parent_xf, parent_op, layer_xf, layer_op);
      if (layer_op <= 1e-4f) continue;

      const uint32_t kind = words[lb];
      if (kind == NV_LOTTIE_LAYER_NULL) {
        continue;
      } else if (kind == NV_LOTTIE_LAYER_SOLID) {
        const float sw = bits_to_f32(words[lb + 12]);
        const float sh = bits_to_f32(words[lb + 13]);
        if (sw > 0.0f && sh > 0.0f) {
          const uint32_t raw = words[lb + 11];
          const uint8_t r = static_cast<uint8_t>(raw & 0xFFu);
          const uint8_t g = static_cast<uint8_t>((raw >> 8) & 0xFFu);
          const uint8_t b = static_cast<uint8_t>((raw >> 16) & 0xFFu);
          const uint8_t a = static_cast<uint8_t>(
              std::clamp(std::lround(static_cast<float>((raw >> 24) & 0xFFu) * layer_op), 0L, 255L));
          if (a > 0u) {
            const size_t cs = path_cmds_.size();
            emit_rect_cmds(sw * 0.5f, sh * 0.5f, sw, sh, 0.0f, false, layer_xf, path_cmds_);
            if (path_cmds_.size() > cs) {
              commands_.push_back(DrawCommand{cs, path_cmds_.size(), false, r, g, b, a, false});
            }
          }
        }
      } else if (kind == NV_LOTTIE_LAYER_SHAPE) {
        const uint32_t first_s = words[lb + 10];
        const uint32_t cnt_s = words[lb + 11];
        const size_t geo_base = geo_cmds_.size();
        eval_shape_scope(words, h, first_s, first_s + cnt_s, frame, layer_xf, layer_op,
                         ActiveTrim{}, 0u);
        geo_cmds_.resize(geo_base);
      } else if (kind == NV_LOTTIE_LAYER_PRECOMP) {
        const uint32_t child_comp = words[lb + 10];
        const float st = bits_to_f32(words[lb + 4]);
        const float sr = bits_to_f32(words[lb + 14]);
        if (sr != 0.0f) {
          eval_comp(words, h, child_comp, (frame - st) / sr, layer_xf, layer_op, depth + 1u);
        }
      }
    }
  }

  void eval_shape_scope(std::span<const uint32_t> words, const LottieHeader& h, uint32_t start_si,
                        uint32_t end_si, float frame, const Affine2D& xf, float opacity,
                        ActiveTrim inherited_trim, uint32_t depth) {
    if (depth > NV_LOTTIE_MAX_GROUP_DEPTH || start_si >= end_si || end_si > h.shape_count) return;
    const size_t list_base = child_indices_.size();
    ActiveTrim trim = inherited_trim;
    uint32_t si = start_si;
    while (si < end_si) {
      const size_t sb = h.off_shapes + static_cast<size_t>(si) * NV_LOTTIE_SHAPE_WORDS;
      const uint32_t kind = words[sb];
      const bool hidden = (words[sb + 11] & 1u) != 0u;
      child_indices_.push_back(si);
      if (kind == NV_LOTTIE_SHAPE_GROUP_START) {
        si += 1u + words[sb + 8] + 1u;
      } else if (kind == NV_LOTTIE_SHAPE_GROUP_END) {
        ++si;
      } else {
        if (kind == NV_LOTTIE_SHAPE_TRIM && !hidden) {
          trim.present = true;
          trim.start = eval_1d(words, h, words[sb + 1], frame, 0.0f);
          trim.end = eval_1d(words, h, words[sb + 2], frame, 100.0f);
          trim.offset = eval_1d(words, h, words[sb + 3], frame, 0.0f);
          trim.individual = (words[sb + 10] == 2u);
        }
        ++si;
      }
    }
    const size_t list_end = child_indices_.size();
    const size_t geo_start = geo_cmds_.size();

    for (size_t pos = list_base; pos < list_end; ++pos) {
      const uint32_t idx = child_indices_[pos];
      const size_t sb = h.off_shapes + static_cast<size_t>(idx) * NV_LOTTIE_SHAPE_WORDS;
      if ((words[sb + 11] & 1u) != 0u) continue;
      const uint32_t kind = words[sb];
      if (kind == NV_LOTTIE_SHAPE_PATH) {
        emit_path_kfs(words, h, words[sb + 8], words[sb + 9], frame, xf, geo_cmds_);
      } else if (kind == NV_LOTTIE_SHAPE_RECT) {
        float px, py, sx, sy;
        eval_2d(words, h, words[sb + 1], frame, 0.0f, 0.0f, px, py);
        eval_2d(words, h, words[sb + 2], frame, 0.0f, 0.0f, sx, sy);
        const float r = eval_1d(words, h, words[sb + 3], frame, 0.0f);
        emit_rect_cmds(px, py, sx, sy, r, words[sb + 10] == 3u, xf, geo_cmds_);
      } else if (kind == NV_LOTTIE_SHAPE_ELLIPSE) {
        float px, py, sx, sy;
        eval_2d(words, h, words[sb + 1], frame, 0.0f, 0.0f, px, py);
        eval_2d(words, h, words[sb + 2], frame, 0.0f, 0.0f, sx, sy);
        emit_ellipse_cmds(px, py, sx, sy, words[sb + 10] == 3u, xf, geo_cmds_);
      } else if (kind == NV_LOTTIE_SHAPE_POLYSTAR) {
        float px, py;
        eval_2d(words, h, words[sb + 1], frame, 0.0f, 0.0f, px, py);
        emit_polystar_cmds(words[sb + 10] != 2u, px, py,
                           eval_1d(words, h, words[sb + 2], frame, 5.0f),
                           eval_1d(words, h, words[sb + 3], frame, 0.0f),
                           eval_1d(words, h, words[sb + 4], frame, 25.0f),
                           eval_1d(words, h, words[sb + 5], frame, 50.0f),
                           eval_1d(words, h, words[sb + 6], frame, 0.0f),
                           eval_1d(words, h, words[sb + 7], frame, 0.0f), xf, geo_cmds_);
      }
    }
    const size_t geo_end = geo_cmds_.size();

    for (size_t rev = list_end; rev > list_base; --rev) {
      const uint32_t idx = child_indices_[rev - 1];
      const size_t sb = h.off_shapes + static_cast<size_t>(idx) * NV_LOTTIE_SHAPE_WORDS;
      if ((words[sb + 11] & 1u) != 0u) continue;
      const uint32_t kind = words[sb];
      if (kind == NV_LOTTIE_SHAPE_GROUP_START) {
        float ax, ay, px, py, sx, sy;
        eval_2d(words, h, words[sb + 1], frame, 0.0f, 0.0f, ax, ay);
        eval_2d(words, h, words[sb + 2], frame, 0.0f, 0.0f, px, py);
        eval_2d(words, h, words[sb + 3], frame, 100.0f, 100.0f, sx, sy);
        const float rot = eval_1d(words, h, words[sb + 4], frame, 0.0f);
        const float gop = std::clamp(eval_1d(words, h, words[sb + 5], frame, 100.0f) * 0.01f, 0.0f, 1.0f);
        const float child_op = opacity * gop;
        if (child_op > 1e-4f) {
          eval_shape_scope(words, h, idx + 1u, idx + 1u + words[sb + 8], frame,
                           xf.mul(Affine2D::from_lottie_transform(ax, ay, px, py, sx, sy, rot)),
                           child_op, trim, depth + 1u);
        }
      } else if (kind == NV_LOTTIE_SHAPE_FILL && geo_end > geo_start) {
        float rgb[3];
        eval_3d(words, h, words[sb + 1], frame, rgb);
        const float fo = std::clamp(eval_1d(words, h, words[sb + 2], frame, 100.0f) * 0.01f, 0.0f, 1.0f);
        const uint8_t a = static_cast<uint8_t>(std::clamp(std::lround(opacity * fo * 255.0f), 0L, 255L));
        if (a > 0u) {
          DrawCommand cmd{};
          cmd.is_stroke = false;
          cmd.r = static_cast<uint8_t>(std::clamp(std::lround(std::clamp(rgb[0], 0.0f, 1.0f) * 255.0f), 0L, 255L));
          cmd.g = static_cast<uint8_t>(std::clamp(std::lround(std::clamp(rgb[1], 0.0f, 1.0f) * 255.0f), 0L, 255L));
          cmd.b = static_cast<uint8_t>(std::clamp(std::lround(std::clamp(rgb[2], 0.0f, 1.0f) * 255.0f), 0L, 255L));
          cmd.a = a;
          cmd.even_odd = (words[sb + 10] == 2u);
          emit_paint_cmd(geo_start, geo_end, trim, cmd);
        }
      } else if (kind == NV_LOTTIE_SHAPE_STROKE && geo_end > geo_start) {
        float rgb[3];
        eval_3d(words, h, words[sb + 1], frame, rgb);
        const float so = std::clamp(eval_1d(words, h, words[sb + 2], frame, 100.0f) * 0.01f, 0.0f, 1.0f);
        const float w = std::max(eval_1d(words, h, words[sb + 3], frame, 1.0f), 0.0f) * xf.approx_scale();
        const uint8_t a = static_cast<uint8_t>(std::clamp(std::lround(opacity * so * 255.0f), 0L, 255L));
        if (a > 0u && w > 1e-4f) {
          const uint32_t aux2 = words[sb + 10];
          DrawCommand cmd{};
          cmd.is_stroke = true;
          cmd.r = static_cast<uint8_t>(std::clamp(std::lround(std::clamp(rgb[0], 0.0f, 1.0f) * 255.0f), 0L, 255L));
          cmd.g = static_cast<uint8_t>(std::clamp(std::lround(std::clamp(rgb[1], 0.0f, 1.0f) * 255.0f), 0L, 255L));
          cmd.b = static_cast<uint8_t>(std::clamp(std::lround(std::clamp(rgb[2], 0.0f, 1.0f) * 255.0f), 0L, 255L));
          cmd.a = a;
          cmd.stroke_width = w;
          cmd.cap = static_cast<uint8_t>(aux2 & 0xFu);
          cmd.join = static_cast<uint8_t>((aux2 >> 4) & 0xFu);
          cmd.miter_limit = std::max(static_cast<float>(aux2 >> 8) * 0.1f, 1.0f);
          emit_paint_cmd(geo_start, geo_end, trim, cmd);
        }
      }
    }
    child_indices_.resize(list_base);
    geo_cmds_.resize(geo_start);
  }

  void emit_paint_cmd(size_t geo_start, size_t geo_end, const ActiveTrim& trim, DrawCommand cmd) {
    const size_t cs = path_cmds_.size();
    const auto slice = std::span<const PathCmd>(geo_cmds_.data() + geo_start, geo_end - geo_start);
    if (trim.present) {
      apply_trim_path(slice, trim.start, trim.end, trim.offset, trim.individual, trim_segs_,
                      trim_ranges_, trimmed_cmds_);
      path_cmds_.insert(path_cmds_.end(), trimmed_cmds_.begin(), trimmed_cmds_.end());
    } else {
      path_cmds_.insert(path_cmds_.end(), slice.begin(), slice.end());
    }
    if (path_cmds_.size() > cs) {
      cmd.cmd_start = cs;
      cmd.cmd_end = path_cmds_.size();
      commands_.push_back(cmd);
    }
  }

  std::vector<DrawCommand> commands_;
  std::vector<PathCmd> path_cmds_;
  std::vector<PathCmd> geo_cmds_;
  std::vector<PathCmd> trimmed_cmds_;
  std::vector<TrimSeg> trim_segs_;
  std::vector<TrimSubpathRange> trim_ranges_;
  std::vector<uint32_t> child_indices_;
};

}  // namespace nv::lottie_cxx
