// Canonical flat-word `nv.res.svg_picture` encoder and pixel checks shared by Qt 6 and GTK4 `nv.svg` showcases.
#pragma once

#include <nv/host/api.h>
#include <nv/host/xxh64.hpp>
#include <nv/svg/svg.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <vector>

namespace nv::svg::showcase {

struct EncodedPicture {
  std::vector<uint8_t> bytes;
  uint32_t shape_count = 0u;
  uint32_t op_count = 0u;
  bool has_current_color = false;
};

struct PaintSpec {
  std::optional<SvgColor> fill;
  bool fill_current_color = false;
  uint8_t fill_current_alpha = 255u;
  std::optional<SvgColor> stroke;
  bool stroke_current_color = false;
  uint8_t stroke_current_alpha = 255u;
  float stroke_width = 0.0f;
  bool even_odd = false;
  StrokeCap cap = StrokeCap::Round;
  StrokeJoin join = StrokeJoin::Round;
};

/// Canonical flat-word `nv.res.svg_picture` encoder matching `packages/modules/svg/src/flat.rs`.
class SvgPictureEncoder {
 public:
  SvgPictureEncoder(float vx, float vy, float vw, float vh) {
    words_.reserve(128u);
    words_.push_back(0u);  // word 0: op_count
    words_.push_back(0u);  // word 1: content_hash_lo
    words_.push_back(0u);  // word 2: content_hash_hi
    push_f32(vx);
    push_f32(vy);
    push_f32(vw);
    push_f32(vh);
  }

  SvgPictureEncoder& move_to(float x, float y) {
    words_.push_back(static_cast<uint32_t>(picture::Opcode::MoveTo));
    push_f32(x);
    push_f32(y);
    ++op_count_;
    return *this;
  }

  SvgPictureEncoder& line_to(float x, float y) {
    words_.push_back(static_cast<uint32_t>(picture::Opcode::LineTo));
    push_f32(x);
    push_f32(y);
    ++op_count_;
    return *this;
  }

  SvgPictureEncoder& quad_to(float cx, float cy, float x, float y) {
    words_.push_back(static_cast<uint32_t>(picture::Opcode::QuadTo));
    push_f32(cx);
    push_f32(cy);
    push_f32(x);
    push_f32(y);
    ++op_count_;
    return *this;
  }

  SvgPictureEncoder& cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) {
    words_.push_back(static_cast<uint32_t>(picture::Opcode::CubicTo));
    push_f32(c1x);
    push_f32(c1y);
    push_f32(c2x);
    push_f32(c2y);
    push_f32(x);
    push_f32(y);
    ++op_count_;
    return *this;
  }

  SvgPictureEncoder& close() {
    words_.push_back(static_cast<uint32_t>(picture::Opcode::Close));
    ++op_count_;
    return *this;
  }

  SvgPictureEncoder& paint(const PaintSpec& spec) {
    uint32_t flags = 0u;
    uint32_t fill_word = 0u;
    uint32_t stroke_word = 0u;
    float stroke_w = 0.0f;

    if (spec.fill_current_color) {
      flags |= kPaintFill | kPaintFillCurrentColor;
      fill_word = SvgColor::rgba(0u, 0u, 0u, spec.fill_current_alpha).to_u32();
      has_current_color_ = true;
    } else if (spec.fill.has_value()) {
      flags |= kPaintFill;
      fill_word = spec.fill->to_u32();
    }

    if (spec.even_odd) {
      flags |= kPaintEvenOdd;
    }

    const bool has_stroke = spec.stroke_current_color || spec.stroke.has_value();
    if (has_stroke) {
      flags |= kPaintStroke;
      stroke_w = std::max(0.0f, spec.stroke_width);
      if (spec.stroke_current_color) {
        flags |= kPaintStrokeCurrentColor;
        stroke_word = SvgColor::rgba(0u, 0u, 0u, spec.stroke_current_alpha).to_u32();
        has_current_color_ = true;
      } else {
        stroke_word = spec.stroke->to_u32();
      }
      if (spec.cap == StrokeCap::Butt) flags |= kPaintStrokeCapButt;
      if (spec.cap == StrokeCap::Square) flags |= kPaintStrokeCapSquare;
      if (spec.join == StrokeJoin::Miter) flags |= kPaintStrokeJoinMiter;
      if (spec.join == StrokeJoin::Bevel) flags |= kPaintStrokeJoinBevel;
    }

    words_.push_back(static_cast<uint32_t>(picture::Opcode::PaintPath));
    words_.push_back(flags);
    words_.push_back(fill_word);
    words_.push_back(stroke_word);
    push_f32(stroke_w);
    ++op_count_;
    ++shape_count_;
    return *this;
  }

  void add_rect(float x, float y, float w, float h) {
    move_to(x, y).line_to(x + w, y).line_to(x + w, y + h).line_to(x, y + h).close();
  }

  void add_polygon(std::span<const std::array<float, 2>> pts) {
    if (pts.empty()) return;
    move_to(pts[0][0], pts[0][1]);
    for (size_t i = 1u; i < pts.size(); ++i) {
      line_to(pts[i][0], pts[i][1]);
    }
    close();
  }

  void add_regular_star(float cx, float cy, float outer_r, float inner_r, size_t points) {
    constexpr float kPi = 3.14159265358979323846f;
    constexpr float kHalfPi = 1.57079632679489661923f;
    std::vector<std::array<float, 2>> pts;
    pts.reserve(points * 2u);
    const float step = kPi / static_cast<float>(points);
    for (size_t i = 0u; i < points * 2u; ++i) {
      const float r = (i % 2u == 0u) ? outer_r : inner_r;
      const float angle = -kHalfPi + static_cast<float>(i) * step;
      pts.push_back({cx + r * std::cos(angle), cy + r * std::sin(angle)});
    }
    add_polygon(pts);
  }

  void add_circle(float cx, float cy, float r) {
    constexpr float kKappa = 0.5522847498f;
    const float k = r * kKappa;
    move_to(cx + r, cy);
    cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
    cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
    cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
    cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
    close();
  }

  EncodedPicture finish() {
    words_[0u] = op_count_;
    host::Xxh64Hasher hasher(0u);
    for (size_t i = 3u; i < words_.size(); ++i) {
      hasher.update_u32(words_[i]);
    }
    const uint64_t digest = hasher.digest();
    words_[1u] = static_cast<uint32_t>(digest & 0xFFFFFFFFULL);
    words_[2u] = static_cast<uint32_t>(digest >> 32u);

    std::vector<uint8_t> bytes(words_.size() * 4u);
    for (size_t i = 0u; i < words_.size(); ++i) {
      nv_store_u32_le(bytes.data() + i * 4u, words_[i]);
    }
    return EncodedPicture{std::move(bytes), shape_count_, op_count_, has_current_color_};
  }

 private:
  void push_f32(float v) {
    const float finite = std::isfinite(v) ? v : 0.0f;
    uint32_t bits = 0u;
    std::memcpy(&bits, &finite, sizeof(uint32_t));
    words_.push_back(bits);
  }

  std::vector<uint32_t> words_;
  uint32_t op_count_ = 0u;
  uint32_t shape_count_ = 0u;
  bool has_current_color_ = false;
};

inline size_t count_non_zero_bytes(std::span<const uint8_t> rgba) noexcept {
  size_t count = 0u;
  for (uint8_t b : rgba) {
    if (b != 0u) ++count;
  }
  return count;
}

inline size_t count_differing_pixels(std::span<const uint8_t> a, std::span<const uint8_t> b) noexcept {
  const size_t n = std::min(a.size(), b.size()) / 4u;
  size_t diff = 0u;
  for (size_t i = 0u; i < n; ++i) {
    const size_t o = i * 4u;
    if (a[o] != b[o] || a[o + 1u] != b[o + 1u] || a[o + 2u] != b[o + 2u] || a[o + 3u] != b[o + 3u]) {
      ++diff;
    }
  }
  return diff;
}

/// Verifies horizontal pixel mirror symmetry: `ltr(x, y)` matches `rtl(width - 1 - x, y)`
/// across nearly all pixels AND the horizontal center of mass flips across the midpoint.
inline bool verify_horizontal_mirror_flip(std::span<const uint8_t> ltr, std::span<const uint8_t> rtl, int width,
                                          int height, std::string* failure = nullptr) {
  const size_t expected_size = static_cast<size_t>(width) * static_cast<size_t>(height) * 4u;
  if (width <= 0 || height <= 0 || ltr.size() < expected_size || rtl.size() < expected_size) {
    if (failure) *failure = "invalid buffer size";
    return false;
  }
  size_t total = 0u;
  size_t matched = 0u;
  double ltr_weighted_x = 0.0;
  double ltr_mass = 0.0;
  double rtl_weighted_x = 0.0;
  double rtl_mass = 0.0;

  for (int y = 0; y < height; ++y) {
    for (int x = 0; x < width; ++x) {
      const size_t lo = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
      const size_t ro =
          (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(width - 1 - x)) * 4u;
      const uint8_t la = ltr[lo + 3u];
      const uint8_t ra = rtl[lo + 3u];
      ltr_weighted_x += static_cast<double>(x) * static_cast<double>(la);
      ltr_mass += static_cast<double>(la);
      rtl_weighted_x += static_cast<double>(x) * static_cast<double>(ra);
      rtl_mass += static_cast<double>(ra);

      ++total;
      const bool close = std::abs(static_cast<int>(ltr[lo]) - static_cast<int>(rtl[ro])) <= 8 &&
                         std::abs(static_cast<int>(ltr[lo + 1u]) - static_cast<int>(rtl[ro + 1u])) <= 8 &&
                         std::abs(static_cast<int>(ltr[lo + 2u]) - static_cast<int>(rtl[ro + 2u])) <= 8 &&
                         std::abs(static_cast<int>(ltr[lo + 3u]) - static_cast<int>(rtl[ro + 3u])) <= 8;
      if (close) ++matched;
    }
  }

  if (ltr_mass <= 0.0 || rtl_mass <= 0.0) {
    if (failure) *failure = "empty alpha mass";
    return false;
  }
  const double ltr_cx = ltr_weighted_x / ltr_mass;
  const double rtl_cx = rtl_weighted_x / rtl_mass;
  const double mid = static_cast<double>(width) * 0.5;
  const double mirror_ratio = static_cast<double>(matched) / static_cast<double>(total);

  if (ltr_cx >= mid || rtl_cx <= mid) {
    if (failure) {
      *failure = "centroid did not flip across midpoint (ltr_cx=" + std::to_string(ltr_cx) +
                 ", rtl_cx=" + std::to_string(rtl_cx) + ", mid=" + std::to_string(mid) + ")";
    }
    return false;
  }
  if (mirror_ratio < 0.96) {
    if (failure) {
      *failure = "horizontal mirror symmetry ratio too low: " + std::to_string(mirror_ratio);
    }
    return false;
  }
  return true;
}

}  // namespace nv::svg::showcase
