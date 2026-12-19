// Zero-allocation arc-length cubic-bezier trim paths (`tm`) for `nv.lottie` C++20 hosts.
#pragma once

#include "geometry.hpp"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <span>
#include <vector>

namespace nv::lottie_cxx {

struct TrimSeg {
  float p0x, p0y;
  float p1x, p1y;
  float p2x, p2y;
  float p3x, p3y;
  float len;
  uint32_t subpath;
};

struct TrimSubpathRange {
  size_t start;
  size_t end;
  float total_len;
};

inline float cubic_chord_length(float p0x, float p0y, float p1x, float p1y, float p2x, float p2y,
                                float p3x, float p3y) noexcept {
  float prev_x = p0x;
  float prev_y = p0y;
  float sum = 0.0f;
  for (int i = 1; i <= 8; ++i) {
    const float t = static_cast<float>(i) * 0.125f;
    const float mt = 1.0f - t;
    const float mt2 = mt * mt;
    const float t2 = t * t;
    const float a = mt2 * mt;
    const float b = 3.0f * mt2 * t;
    const float c = 3.0f * mt * t2;
    const float d = t2 * t;
    const float cx = a * p0x + b * p1x + c * p2x + d * p3x;
    const float cy = a * p0y + b * p1y + c * p2y + d * p3y;
    const float dx = cx - prev_x;
    const float dy = cy - prev_y;
    sum += std::sqrt(dx * dx + dy * dy);
    prev_x = cx;
    prev_y = cy;
  }
  return sum;
}

inline void split_cubic(const TrimSeg& s, float t, float out_l[8], float out_r[8]) noexcept {
  auto lerp = [t](float a, float b) noexcept { return a + (b - a) * t; };
  const float q0x = lerp(s.p0x, s.p1x), q0y = lerp(s.p0y, s.p1y);
  const float q1x = lerp(s.p1x, s.p2x), q1y = lerp(s.p1y, s.p2y);
  const float q2x = lerp(s.p2x, s.p3x), q2y = lerp(s.p2y, s.p3y);
  const float r0x = lerp(q0x, q1x), r0y = lerp(q0y, q1y);
  const float r1x = lerp(q1x, q2x), r1y = lerp(q1y, q2y);
  const float sx = lerp(r0x, r1x), sy = lerp(r0y, r1y);
  out_l[0] = s.p0x; out_l[1] = s.p0y;
  out_l[2] = q0x;   out_l[3] = q0y;
  out_l[4] = r0x;   out_l[5] = r0y;
  out_l[6] = sx;    out_l[7] = sy;
  out_r[0] = sx;    out_r[1] = sy;
  out_r[2] = r1x;   out_r[3] = r1y;
  out_r[4] = q2x;   out_r[5] = q2y;
  out_r[6] = s.p3x; out_r[7] = s.p3y;
}

inline void emit_trimmed_range(std::span<const TrimSeg> segs, float range_start, float range_end,
                               std::vector<PathCmd>& out) {
  if (range_end - range_start <= 1e-5f) return;
  float acc = 0.0f;
  bool pen_open = false;
  uint32_t last_sub = UINT32_MAX;

  for (const auto& seg : segs) {
    const float seg_start = acc;
    const float seg_end = acc + seg.len;
    acc = seg_end;
    if (seg.len <= 1e-6f || seg_end <= range_start || seg_start >= range_end) {
      if (seg_start >= range_end) break;
      pen_open = false;
      continue;
    }
    const float t0 = std::clamp((range_start - seg_start) / seg.len, 0.0f, 1.0f);
    const float t1 = std::clamp((range_end - seg_start) / seg.len, 0.0f, 1.0f);
    float left[8], right[8], mid[8], discard[8];
    split_cubic(seg, t0, left, right);
    const float local_t1 = (std::fabs(1.0f - t0) > 1e-6f)
                               ? std::clamp((t1 - t0) / (1.0f - t0), 0.0f, 1.0f)
                               : 1.0f;
    TrimSeg rseg{right[0], right[1], right[2], right[3], right[4], right[5], right[6], right[7],
                 0.0f, seg.subpath};
    split_cubic(rseg, local_t1, mid, discard);
    if (!pen_open || last_sub != seg.subpath) {
      out.push_back(PathCmd::move_to(mid[0], mid[1]));
      pen_open = true;
      last_sub = seg.subpath;
    }
    out.push_back(PathCmd::cubic_to(mid[2], mid[3], mid[4], mid[5], mid[6], mid[7]));
  }
}

inline float pos_fmod(float x, float m) noexcept {
  const float r = std::fmod(x, m);
  return r < 0.0f ? (r + m) : r;
}

inline void apply_trim_path(std::span<const PathCmd> input, float start_pct, float end_pct,
                            float offset_deg, bool individual, std::vector<TrimSeg>& seg_buf,
                            std::vector<TrimSubpathRange>& ranges, std::vector<PathCmd>& out) {
  out.clear();
  const float s_raw = std::clamp(start_pct, 0.0f, 100.0f) * 0.01f;
  const float e_raw = std::clamp(end_pct, 0.0f, 100.0f) * 0.01f;
  const float lo = std::min(s_raw, e_raw);
  const float hi = std::max(s_raw, e_raw);
  if ((hi - lo) <= 1e-5f) return;
  if ((hi - lo) >= 1.0f - 1e-5f) {
    out.insert(out.end(), input.begin(), input.end());
    return;
  }

  const float off = pos_fmod(offset_deg / 360.0f, 1.0f);
  const float a = pos_fmod(lo + off, 1.0f);
  const float b = pos_fmod(hi + off, 1.0f);

  seg_buf.clear();
  ranges.clear();
  float cur_x = 0.0f, cur_y = 0.0f;
  float st_x = 0.0f, st_y = 0.0f;
  bool has_pen = false;
  uint32_t sub_idx = 0u;
  size_t sub_start = 0u;
  float sub_len = 0.0f;

  auto flush = [&]() {
    if (seg_buf.size() > sub_start) {
      ranges.push_back(TrimSubpathRange{sub_start, seg_buf.size(), sub_len});
      sub_start = seg_buf.size();
      sub_len = 0.0f;
      ++sub_idx;
    }
  };

  auto push_line = [&](float x0, float y0, float x3, float y3) {
    const float dx = x3 - x0;
    const float dy = y3 - y0;
    const float len = std::sqrt(dx * dx + dy * dy);
    if (len > 1e-6f) {
      seg_buf.push_back(TrimSeg{x0, y0, x0 + dx / 3.0f, y0 + dy / 3.0f, x0 + dx * (2.0f / 3.0f),
                                y0 + dy * (2.0f / 3.0f), x3, y3, len, sub_idx});
      sub_len += len;
    }
  };

  for (const auto& cmd : input) {
    switch (cmd.kind) {
      case PathCmdKind::MoveTo:
        flush();
        cur_x = st_x = cmd.x1;
        cur_y = st_y = cmd.y1;
        has_pen = true;
        break;
      case PathCmdKind::LineTo:
        if (!has_pen) {
          cur_x = st_x = cmd.x1;
          cur_y = st_y = cmd.y1;
          has_pen = true;
          break;
        }
        push_line(cur_x, cur_y, cmd.x1, cmd.y1);
        cur_x = cmd.x1;
        cur_y = cmd.y1;
        break;
      case PathCmdKind::CubicTo:
        if (!has_pen) {
          cur_x = st_x = cmd.x3;
          cur_y = st_y = cmd.y3;
          has_pen = true;
          break;
        }
        {
          const float len = cubic_chord_length(cur_x, cur_y, cmd.x1, cmd.y1, cmd.x2, cmd.y2,
                                               cmd.x3, cmd.y3);
          if (len > 1e-6f) {
            seg_buf.push_back(TrimSeg{cur_x, cur_y, cmd.x1, cmd.y1, cmd.x2, cmd.y2, cmd.x3,
                                      cmd.y3, len, sub_idx});
            sub_len += len;
          }
          cur_x = cmd.x3;
          cur_y = cmd.y3;
        }
        break;
      case PathCmdKind::Close:
        if (has_pen) {
          push_line(cur_x, cur_y, st_x, st_y);
          cur_x = st_x;
          cur_y = st_y;
        }
        flush();
        has_pen = false;
        break;
    }
  }
  flush();
  if (seg_buf.empty()) return;

  if (!individual) {
    for (const auto& r : ranges) {
      if (r.total_len <= 1e-6f) continue;
      const auto slice = std::span<const TrimSeg>(seg_buf.data() + r.start, r.end - r.start);
      if (a < b) {
        emit_trimmed_range(slice, a * r.total_len, b * r.total_len, out);
      } else {
        emit_trimmed_range(slice, a * r.total_len, r.total_len, out);
        emit_trimmed_range(slice, 0.0f, b * r.total_len, out);
      }
    }
  } else {
    float total_len = 0.0f;
    for (const auto& r : ranges) total_len += r.total_len;
    if (total_len <= 1e-6f) return;
    if (a < b) {
      emit_trimmed_range(seg_buf, a * total_len, b * total_len, out);
    } else {
      emit_trimmed_range(seg_buf, a * total_len, total_len, out);
      emit_trimmed_range(seg_buf, 0.0f, b * total_len, out);
    }
  }
}

}  // namespace nv::lottie_cxx
