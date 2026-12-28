// Shared C++20 zero-alloc `NVLT` v2 frame evaluator used by Apple CoreGraphics/SwiftUI,
// Windows Direct2D, Linux GTK4 Cairo, and Linux Qt 6.
#pragma once

#include "tracks.hpp"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <span>
#include <vector>

namespace nv::lottie_cxx {

enum class DrawPaintKind : uint8_t {
  Fill,
  Stroke,
  GradientFill,
  GradientStroke,
  BeginMatteLayer,
  BeginMatteMask,
  EndMatteLayer,
};

struct DrawCommand {
  size_t cmd_start = 0, cmd_end = 0;
  DrawPaintKind paint_kind = DrawPaintKind::Fill;
  uint8_t r = 0, g = 0, b = 0, a = 0;
  bool even_odd = false, radial = false, matte_inverted = false;
  float stroke_width = 1.0f;
  uint8_t cap = 1, join = 1;
  float miter_limit = 4.0f;
  size_t dash_start = 0, dash_end = 0;
  float dash_offset = 0.0f;
  float grad_sx = 0.0f, grad_sy = 0.0f, grad_ex = 0.0f, grad_ey = 0.0f, grad_fx = 0.0f, grad_fy = 0.0f;
  size_t stop_start = 0, stop_end = 0;

  constexpr bool is_stroke() const noexcept {
    return paint_kind == DrawPaintKind::Stroke || paint_kind == DrawPaintKind::GradientStroke;
  }
};

struct ActiveTrim {
  bool present = false;
  float start = 0.0f, end = 100.0f, offset = 0.0f;
  bool individual = false;
};

class LottieEvaluator {
 public:
  LottieEvaluator() {
    commands_.reserve(64);
    path_cmds_.reserve(512);
    gradient_stops_.reserve(64);
    dash_floats_.reserve(32);
    geo_cmds_.reserve(512);
    trimmed_cmds_.reserve(512);
    trim_segs_.reserve(512);
    trim_ranges_.reserve(32);
    child_indices_.reserve(64);
  }

  void evaluate_frame(std::span<const uint32_t> words, const LottieHeader& h, float frame,
                      const LottieEvalOptions& opts = LottieEvalOptions{}) {
    commands_.clear();
    path_cmds_.clear();
    gradient_stops_.clear();
    dash_floats_.clear();
    geo_cmds_.clear();
    child_indices_.clear();
    const float safe_f = std::isfinite(frame) ? frame : 0.0f;
    const Affine2D root_xf =
        opts.mirror_x ? Affine2D{-1.0f, 0.0f, 0.0f, 1.0f, h.width, 0.0f} : Affine2D::identity();
    uint32_t layer_budget = detail::kMaxExpandedLayers;
    eval_comp(words, h, 0u, safe_f, root_xf, 1.0f, 0u, 0u, layer_budget, opts);
  }

  std::span<const DrawCommand> commands() const noexcept { return commands_; }
  std::span<const PathCmd> path_cmds_for(const DrawCommand& cmd) const noexcept {
    if (cmd.cmd_start >= cmd.cmd_end || cmd.cmd_end > path_cmds_.size()) return {};
    return {path_cmds_.data() + cmd.cmd_start, cmd.cmd_end - cmd.cmd_start};
  }
  std::span<const GradientStop> gradient_stops_for(const DrawCommand& cmd) const noexcept {
    if (cmd.stop_start >= cmd.stop_end || cmd.stop_end > gradient_stops_.size()) return {};
    return {gradient_stops_.data() + cmd.stop_start, cmd.stop_end - cmd.stop_start};
  }
  std::span<const float> dashes_for(const DrawCommand& cmd) const noexcept {
    if (cmd.dash_start >= cmd.dash_end || cmd.dash_end > dash_floats_.size()) return {};
    return {dash_floats_.data() + cmd.dash_start, cmd.dash_end - cmd.dash_start};
  }

 private:
  static void eval_gradient_geometry(std::span<const uint32_t> words, const LottieHeader& h,
                                     bool radial, uint32_t s_tid, uint32_t e_tid, uint32_t hl_tid,
                                     uint32_t ha_tid, float frame, const Affine2D& xf,
                                     const LottieEvalOptions& opts, DrawCommand& cmd) noexcept {
    float slx, sly, elx, ely;
    eval_2d(words, h, s_tid, frame, 0.0f, 0.0f, opts, slx, sly);
    eval_2d(words, h, e_tid, frame, 100.0f, 0.0f, opts, elx, ely);
    float flx = slx, fly = sly;
    if (radial && hl_tid != NV_LOTTIE_NONE_INDEX) {
      const float dx = elx - slx, dy = ely - sly, radius = std::hypot(dx, dy);
      const float hl_pct = std::clamp(eval_1d(words, h, hl_tid, frame, 0.0f, opts), -99.0f, 99.0f) * 0.01f;
      if (radius > 1e-5f && std::fabs(hl_pct) > 1e-5f) {
        const float ang = std::atan2(dy, dx) + eval_1d(words, h, ha_tid, frame, 0.0f, opts) * (kPi / 180.0f);
        flx = slx + std::cos(ang) * radius * hl_pct;
        fly = sly + std::sin(ang) * radius * hl_pct;
      }
    }
    xf.transform_point(slx, sly, cmd.grad_sx, cmd.grad_sy);
    xf.transform_point(elx, ely, cmd.grad_ex, cmd.grad_ey);
    xf.transform_point(flx, fly, cmd.grad_fx, cmd.grad_fy);
    if (radial) {
      const float r = std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy);
      const float fdx = cmd.grad_fx - cmd.grad_sx;
      const float fdy = cmd.grad_fy - cmd.grad_sy;
      const float fd = std::hypot(fdx, fdy);
      const float max_fd = 0.99f * r;
      if (r <= 1e-5f) {
        cmd.grad_fx = cmd.grad_sx;
        cmd.grad_fy = cmd.grad_sy;
      } else if (fd > max_fd && fd > 1e-5f) {
        const float sc = max_fd / fd;
        cmd.grad_fx = cmd.grad_sx + fdx * sc;
        cmd.grad_fy = cmd.grad_sy + fdy * sc;
      }
    }
  }

  static inline void unpack_stroke(uint32_t aux2, DrawCommand& cmd) noexcept {
    cmd.cap = static_cast<uint8_t>(aux2 & 0xFu);
    cmd.join = static_cast<uint8_t>((aux2 >> 4u) & 0xFu);
    cmd.miter_limit = std::max(static_cast<float>(aux2 >> 8u) * 0.1f, 1.0f);
  }

  void eval_comp(std::span<const uint32_t> words, const LottieHeader& h, uint32_t comp_idx,
                 float frame, const Affine2D& parent_xf, float parent_op, uint32_t depth,
                 uint32_t matte_depth, uint32_t& budget, const LottieEvalOptions& opts) {
    if (depth > NV_LOTTIE_MAX_PRECOMP_DEPTH || comp_idx >= h.comp_count || budget == 0u) return;
    const size_t cb = h.off_comps + static_cast<size_t>(comp_idx) * NV_LOTTIE_COMP_WORDS;
    const uint32_t first_l = words[cb], cnt_l = words[cb + 1];
    for (uint32_t rev = cnt_l; rev > 0u && budget > 0u; --rev) {
      const uint32_t li = first_l + (rev - 1u);
      if (li >= h.layer_count) continue;
      const size_t lb = h.off_layers + static_cast<size_t>(li) * NV_LOTTIE_LAYER_WORDS;
      if ((words[lb + 15] & (NV_LOTTIE_LAYER_FLAG_HIDDEN | NV_LOTTIE_LAYER_FLAG_MATTE_SOURCE)) != 0u) continue;
      eval_layer_with_matte(words, h, li, frame, parent_xf, parent_op, depth, matte_depth, budget, opts);
    }
  }

  void eval_layer_with_matte(std::span<const uint32_t> words, const LottieHeader& h, uint32_t li,
                             float frame, const Affine2D& parent_xf, float parent_op,
                             uint32_t depth, uint32_t matte_depth, uint32_t& budget, const LottieEvalOptions& opts) {
    if (budget == 0u) return;
    --budget;
    const size_t lb = h.off_layers + static_cast<size_t>(li) * NV_LOTTIE_LAYER_WORDS;
    const uint32_t mode = words[lb + 16], ml = words[lb + 17];
    if (mode == NV_LOTTIE_MATTE_NONE || ml == NV_LOTTIE_NONE_INDEX || ml >= h.layer_count ||
        matte_depth >= NV_LOTTIE_MAX_MATTE_DEPTH) {
      eval_layer_body(words, h, li, frame, parent_xf, parent_op, depth, matte_depth, budget, opts);
      return;
    }
    const size_t begin_idx = commands_.size();
    DrawCommand marker{};
    marker.paint_kind = DrawPaintKind::BeginMatteLayer;
    commands_.push_back(marker);
    const size_t content_start = commands_.size();
    eval_layer_body(words, h, li, frame, parent_xf, parent_op, depth, matte_depth, budget, opts);
    if (commands_.size() == content_start) { commands_.resize(begin_idx); return; }
    marker.paint_kind = DrawPaintKind::BeginMatteMask;
    marker.matte_inverted = (mode == NV_LOTTIE_MATTE_ALPHA_INVERTED || mode == NV_LOTTIE_MATTE_LUMA_INVERTED);
    commands_.push_back(marker);
    const size_t mlb = h.off_layers + static_cast<size_t>(ml) * NV_LOTTIE_LAYER_WORDS;
    if ((words[mlb + 15] & NV_LOTTIE_LAYER_FLAG_HIDDEN) == 0u) {
      eval_layer_with_matte(words, h, ml, frame, parent_xf, 1.0f, depth, matte_depth + 1u, budget, opts);
    }
    marker.paint_kind = DrawPaintKind::EndMatteLayer;
    marker.matte_inverted = false;
    commands_.push_back(marker);
  }

  void eval_layer_body(std::span<const uint32_t> words, const LottieHeader& h, uint32_t li,
                       float frame, const Affine2D& parent_xf, float parent_op, uint32_t depth,
                       uint32_t matte_depth, uint32_t& budget, const LottieEvalOptions& opts) {
    const size_t lb = h.off_layers + static_cast<size_t>(li) * NV_LOTTIE_LAYER_WORDS;
    const float ip = bits_to_f32(words[lb + 2]), op = bits_to_f32(words[lb + 3]);
    if ((frame < ip || frame >= op) &&
        !(frame == op && std::fabs(op - ip) > 1e-4f && frame == h.out_frame)) return;
    Affine2D layer_xf;
    float layer_op = 1.0f;
    resolve_layer_xf(words, h, li, frame, parent_xf, parent_op, opts, layer_xf, layer_op);
    if (layer_op <= 1e-4f) return;

    const uint32_t kind = words[lb];
    if (kind == NV_LOTTIE_LAYER_SOLID) {
      const float sw = bits_to_f32(words[lb + 12]), sh = bits_to_f32(words[lb + 13]);
      if (sw > 0.0f && sh > 0.0f) {
        const uint32_t raw = words[lb + 11];
        const uint8_t a = static_cast<uint8_t>(
            std::clamp(std::lround(static_cast<float>((raw >> 24u) & 0xFFu) * layer_op), 0L, 255L));
        if (a > 0u) {
          const size_t cs = path_cmds_.size();
          emit_rect_cmds(sw * 0.5f, sh * 0.5f, sw, sh, 0.0f, false, layer_xf, path_cmds_);
          if (path_cmds_.size() > cs) {
            DrawCommand cmd{};
            cmd.cmd_start = cs; cmd.cmd_end = path_cmds_.size();
            cmd.r = static_cast<uint8_t>(raw & 0xFFu);
            cmd.g = static_cast<uint8_t>((raw >> 8u) & 0xFFu);
            cmd.b = static_cast<uint8_t>((raw >> 16u) & 0xFFu);
            cmd.a = a;
            commands_.push_back(cmd);
          }
        }
      }
    } else if (kind == NV_LOTTIE_LAYER_SHAPE) {
      const size_t geo_base = geo_cmds_.size();
      eval_shape_scope(words, h, words[lb + 10], words[lb + 10] + words[lb + 11], frame, layer_xf,
                       layer_op, ActiveTrim{}, 0u, opts);
      geo_cmds_.resize(geo_base);
    } else if (kind == NV_LOTTIE_LAYER_PRECOMP) {
      const float st = bits_to_f32(words[lb + 4]), sr = bits_to_f32(words[lb + 14]);
      if (sr != 0.0f) {
        eval_comp(words, h, words[lb + 10], (frame - st) / sr, layer_xf, layer_op, depth + 1u,
                  matte_depth, budget, opts);
      }
    }
  }

  void eval_shape_scope(std::span<const uint32_t> words, const LottieHeader& h, uint32_t start_si,
                        uint32_t end_si, float frame, const Affine2D& xf, float opacity,
                        ActiveTrim inherited_trim, uint32_t depth, const LottieEvalOptions& opts) {
    if (depth > NV_LOTTIE_MAX_GROUP_DEPTH || start_si >= end_si || end_si > h.shape_count) return;
    const size_t list_base = child_indices_.size();
    ActiveTrim trim = inherited_trim;
    for (uint32_t si = start_si; si < end_si;) {
      const size_t sb = h.off_shapes + static_cast<size_t>(si) * NV_LOTTIE_SHAPE_WORDS;
      const uint32_t kind = words[sb];
      if (kind == NV_LOTTIE_SHAPE_GROUP_START) {
        const uint32_t child_cnt = words[sb + 8];
        if (child_cnt >= end_si - si - 1u) break;
        child_indices_.push_back(si);
        si += 1u + child_cnt + 1u;
      } else {
        child_indices_.push_back(si);
        if (kind == NV_LOTTIE_SHAPE_TRIM && (words[sb + 11] & 1u) == 0u) {
          trim = {true, eval_1d(words, h, words[sb + 1], frame, 0.0f, opts),
                  eval_1d(words, h, words[sb + 2], frame, 100.0f, opts),
                  eval_1d(words, h, words[sb + 3], frame, 0.0f, opts), words[sb + 10] == 2u};
        }
        ++si;
      }
    }
    const size_t list_end = child_indices_.size(), geo_start = geo_cmds_.size();

    for (size_t pos = list_base; pos < list_end; ++pos) {
      const size_t sb = h.off_shapes + static_cast<size_t>(child_indices_[pos]) * NV_LOTTIE_SHAPE_WORDS;
      if ((words[sb + 11] & 1u) != 0u) continue;
      const uint32_t kind = words[sb];
      if (kind == NV_LOTTIE_SHAPE_PATH) {
        emit_path_kfs(words, h, words[sb + 8], words[sb + 9], frame, xf, geo_cmds_);
      } else if (kind == NV_LOTTIE_SHAPE_RECT || kind == NV_LOTTIE_SHAPE_ELLIPSE) {
        float px, py, sx, sy;
        eval_2d(words, h, words[sb + 1], frame, 0.0f, 0.0f, opts, px, py);
        eval_2d(words, h, words[sb + 2], frame, 0.0f, 0.0f, opts, sx, sy);
        if (kind == NV_LOTTIE_SHAPE_RECT) {
          emit_rect_cmds(px, py, sx, sy, eval_1d(words, h, words[sb + 3], frame, 0.0f, opts),
                         words[sb + 10] == 3u, xf, geo_cmds_);
        } else {
          emit_ellipse_cmds(px, py, sx, sy, words[sb + 10] == 3u, xf, geo_cmds_);
        }
      } else if (kind == NV_LOTTIE_SHAPE_POLYSTAR) {
        float px, py;
        eval_2d(words, h, words[sb + 1], frame, 0.0f, 0.0f, opts, px, py);
        emit_polystar_cmds(words[sb + 10] != 2u, px, py,
                           eval_1d(words, h, words[sb + 2], frame, 5.0f, opts),
                           eval_1d(words, h, words[sb + 3], frame, 0.0f, opts),
                           eval_1d(words, h, words[sb + 4], frame, 25.0f, opts),
                           eval_1d(words, h, words[sb + 5], frame, 50.0f, opts),
                           eval_1d(words, h, words[sb + 6], frame, 0.0f, opts),
                           eval_1d(words, h, words[sb + 7], frame, 0.0f, opts), xf, geo_cmds_);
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
        eval_2d(words, h, words[sb + 1], frame, 0.0f, 0.0f, opts, ax, ay);
        eval_2d(words, h, words[sb + 2], frame, 0.0f, 0.0f, opts, px, py);
        eval_2d(words, h, words[sb + 3], frame, 100.0f, 100.0f, opts, sx, sy);
        const float gop = std::clamp(eval_1d(words, h, words[sb + 5], frame, 100.0f, opts) * 0.01f, 0.0f, 1.0f);
        const uint32_t child_cnt = words[sb + 8];
        if (child_cnt < end_si - idx - 1u && opacity * gop > 1e-4f) {
          eval_shape_scope(words, h, idx + 1u, idx + 1u + child_cnt, frame,
                           xf.mul(Affine2D::from_lottie_transform(
                               ax, ay, px, py, sx, sy, eval_1d(words, h, words[sb + 4], frame, 0.0f, opts))),
                           opacity * gop, trim, depth + 1u, opts);
        }
      } else if (geo_end <= geo_start) {
        continue;
      } else if (kind == NV_LOTTIE_SHAPE_FILL || kind == NV_LOTTIE_SHAPE_STROKE) {
        float rgba[4];
        eval_color_track(words, h, words[sb + 1], frame, opts, rgba);
        const float op_s = std::clamp(eval_1d(words, h, words[sb + 2], frame, 100.0f, opts) * 0.01f, 0.0f, 1.0f);
        const uint8_t a = norm_to_u8(opacity * op_s * std::clamp(rgba[3], 0.0f, 1.0f));
        if (a == 0u) continue;
        DrawCommand cmd{};
        cmd.r = norm_to_u8(rgba[0]); cmd.g = norm_to_u8(rgba[1]); cmd.b = norm_to_u8(rgba[2]); cmd.a = a;
        if (kind == NV_LOTTIE_SHAPE_FILL) {
          cmd.even_odd = (words[sb + 10] == 2u);
        } else {
          const float scale = xf.approx_scale();
          const float w = std::max(eval_1d(words, h, words[sb + 3], frame, 1.0f, opts), 0.0f) * scale;
          if (w <= 1e-4f) continue;
          cmd.paint_kind = DrawPaintKind::Stroke;
          cmd.stroke_width = w;
          unpack_stroke(words[sb + 10], cmd);
          eval_dashes(words, h, words[sb + 8], words[sb + 9], words[sb + 4], frame, scale, opts,
                      dash_floats_, cmd.dash_start, cmd.dash_end, cmd.dash_offset);
        }
        emit_paint_cmd(geo_start, geo_end, trim, cmd);
      } else if (kind == NV_LOTTIE_SHAPE_GRADIENT_FILL || kind == NV_LOTTIE_SHAPE_GRADIENT_STROKE) {
        const float eff_op = opacity * std::clamp(eval_1d(words, h, words[sb + 3], frame, 100.0f, opts) * 0.01f, 0.0f, 1.0f);
        if (eff_op <= 1e-4f) continue;
        DrawCommand cmd{};
        if (kind == NV_LOTTIE_SHAPE_GRADIENT_FILL) {
          const uint32_t g_type = words[sb + 9];
          cmd.paint_kind = DrawPaintKind::GradientFill;
          cmd.radial = (g_type == NV_LOTTIE_GRADIENT_RADIAL);
          cmd.even_odd = (words[sb + 10] == 2u);
          eval_gradient_geometry(words, h, cmd.radial, words[sb + 1], words[sb + 2],
                                 words[sb + 4], words[sb + 5], frame, xf, opts, cmd);
        } else {
          const float scale = xf.approx_scale();
          const float w = std::max(eval_1d(words, h, words[sb + 4], frame, 1.0f, opts), 0.0f) * scale;
          if (w <= 1e-4f) continue;
          const uint32_t flags = words[sb + 11];
          cmd.paint_kind = DrawPaintKind::GradientStroke;
          cmd.radial = (flags & 2u) != 0u;
          cmd.stroke_width = w;
          unpack_stroke(words[sb + 10], cmd);
          eval_gradient_geometry(words, h, cmd.radial, words[sb + 1], words[sb + 2],
                                 words[sb + 6], words[sb + 7], frame, xf, opts, cmd);
          eval_dashes(words, h, words[sb + 9], (flags >> 8u) & 0xFFu, words[sb + 5], frame, scale,
                      opts, dash_floats_, cmd.dash_start, cmd.dash_end, cmd.dash_offset);
        }
        eval_gradient_stops(words, h, words[sb + 8], frame, eff_op, gradient_stops_,
                            cmd.stop_start, cmd.stop_end);
        if (cmd.stop_end > cmd.stop_start) emit_paint_cmd(geo_start, geo_end, trim, cmd);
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
  std::vector<GradientStop> gradient_stops_;
  std::vector<float> dash_floats_;
  std::vector<PathCmd> geo_cmds_;
  std::vector<PathCmd> trimmed_cmds_;
  std::vector<TrimSeg> trim_segs_;
  std::vector<TrimSubpathRange> trim_ranges_;
  std::vector<uint32_t> child_indices_;
};

}  // namespace nv::lottie_cxx
