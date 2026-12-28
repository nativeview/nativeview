// Shared separable Gaussian blur and drop-shadow image filters for 32-bit native-endian
// alpha-scaled ARGB buffers (`CAIRO_FORMAT_ARGB32`, `QImage::Format_ARGB32_Premultiplied`).
#pragma once

#include <nv/svg/svg.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <vector>

namespace nv::svg::filter {

inline constexpr int kMaxBlurRadius = 64;
inline constexpr float kMaxBlurSigma = 256.0f;
inline constexpr int kMaxMorphRadius = 128;
inline constexpr int kMaxLayerDim = 4096;

/// Clamps morphology/spread radius `r * scale` into `[0, kMaxMorphRadius]`.
[[nodiscard]] inline float clamp_morph_px(float r, double scale) noexcept {
  if (!std::isfinite(r) || r <= 0.0f || !std::isfinite(scale) || scale <= 0.0) return 0.0f;
  const double scaled = static_cast<double>(r) * scale;
  if (!std::isfinite(scaled)) return static_cast<float>(kMaxMorphRadius);
  return static_cast<float>(std::clamp(scaled, 0.0, static_cast<double>(kMaxMorphRadius)));
}

/// Clamps `sigma * scale` in double space into `[0, kMaxBlurSigma]` without float overflow.
[[nodiscard]] inline float clamp_sigma_px(float sigma, double scale) noexcept {
  if (!std::isfinite(sigma) || sigma <= 0.0f || !std::isfinite(scale) || scale <= 0.0) return 0.0f;
  const double scaled = static_cast<double>(sigma) * scale;
  if (!std::isfinite(scaled)) return kMaxBlurSigma;
  return static_cast<float>(std::clamp(scaled, 0.0, static_cast<double>(kMaxBlurSigma)));
}

/// Clamped pixel dimensions and padding for an offscreen blur/shadow layer bitmap.
struct LayerBounds {
  int width_px = 1;
  int height_px = 1;
  int pad_px_x = 0;
  int pad_px_y = 0;
};

/// Computes bounded offscreen layer dimensions (`<= kMaxLayerDim`) and per-axis padding using the
/// combined `blur_sigma + shadow_sigma` outset + `|shadow_dx|` / `|shadow_dy|`. Clamping padding
/// in double space against `(kMaxLayerDim - active) / 2` before casting to `int` prevents
/// float-to-`int` UB, signed-`int` overflow, and offscreen composite translation drift.
[[nodiscard]] inline LayerBounds compute_layer_bounds(const LayerSpec& spec, double target_w, double target_h,
                                                      double dev_sx, double dev_sy, float view_scale) noexcept {
  const double sx = (std::isfinite(dev_sx) && dev_sx > 0.0) ? dev_sx : 1.0;
  const double sy = (std::isfinite(dev_sy) && dev_sy > 0.0) ? dev_sy : 1.0;
  const double vs = (std::isfinite(view_scale) && view_scale > 0.0f) ? static_cast<double>(view_scale) : 0.0;
  const double raw_w = (std::isfinite(target_w) && target_w > 0.0) ? std::ceil(target_w * sx) : 1.0;
  const double raw_h = (std::isfinite(target_h) && target_h > 0.0) ? std::ceil(target_h * sy) : 1.0;
  const double clamped_w = std::isfinite(raw_w) ? std::clamp(raw_w, 1.0, static_cast<double>(kMaxLayerDim))
                                                : static_cast<double>(kMaxLayerDim);
  const double clamped_h = std::isfinite(raw_h) ? std::clamp(raw_h, 1.0, static_cast<double>(kMaxLayerDim))
                                                : static_cast<double>(kMaxLayerDim);
  const int active_w = static_cast<int>(clamped_w);
  const int active_h = static_cast<int>(clamped_h);
  const int max_pad_x = std::max(0, (kMaxLayerDim - active_w) / 2);
  const int max_pad_y = std::max(0, (kMaxLayerDim - active_h) / 2);

  const double scale_px = vs * std::max(sx, sy);
  const double blur_s = spec.has_blur() ? static_cast<double>(clamp_sigma_px(spec.blur_sigma, scale_px)) : 0.0;
  const double sh_s = spec.has_shadow() ? static_cast<double>(clamp_sigma_px(spec.shadow_sigma, scale_px)) : 0.0;
  const double morph_x = spec.has_morphology() ? static_cast<double>(clamp_morph_px(spec.morph_rx, vs * sx)) : 0.0;
  const double morph_y = spec.has_morphology() ? static_cast<double>(clamp_morph_px(spec.morph_ry, vs * sy)) : 0.0;
  const double spread_p = (spec.has_shadow() && std::isfinite(spec.shadow_spread) && spec.shadow_spread > 0.0f)
                              ? static_cast<double>(clamp_morph_px(spec.shadow_spread, scale_px))
                              : 0.0;
  const double sigma_pad = (blur_s + sh_s) * 3.0 + spread_p;
  const double dx_abs = (spec.has_shadow() && std::isfinite(spec.shadow_dx))
                            ? std::fabs(static_cast<double>(spec.shadow_dx) * vs * sx)
                            : 0.0;
  const double dy_abs = (spec.has_shadow() && std::isfinite(spec.shadow_dy))
                            ? std::fabs(static_cast<double>(spec.shadow_dy) * vs * sy)
                            : 0.0;
  const double raw_pad_x = std::ceil(sigma_pad + morph_x + dx_abs);
  const double raw_pad_y = std::ceil(sigma_pad + morph_y + dy_abs);
  const double clamped_pad_x = std::isfinite(raw_pad_x)
                                   ? std::clamp(raw_pad_x, 0.0, static_cast<double>(max_pad_x))
                                   : static_cast<double>(max_pad_x);
  const double clamped_pad_y = std::isfinite(raw_pad_y)
                                   ? std::clamp(raw_pad_y, 0.0, static_cast<double>(max_pad_y))
                                   : static_cast<double>(max_pad_y);
  const int pad_px_x = static_cast<int>(clamped_pad_x);
  const int pad_px_y = static_cast<int>(clamped_pad_y);
  return LayerBounds{active_w + 2 * pad_px_x, active_h + 2 * pad_px_y, pad_px_x, pad_px_y};
}

/// Builds a normalized 1D Gaussian kernel of half-width `rad` (`2 * rad + 1` taps).
inline int build_gaussian_kernel(float sigma, std::array<float, 2 * kMaxBlurRadius + 1>& weights) noexcept {
  if (!std::isfinite(sigma) || sigma <= 0.05f) return 0;
  const float clamped_sigma = std::min(sigma, kMaxBlurSigma);
  const float clamped_r = std::clamp(std::ceil(clamped_sigma * 3.0f), 1.0f, static_cast<float>(kMaxBlurRadius));
  const int rad = static_cast<int>(clamped_r);
  const float inv_2s2 = 1.0f / (2.0f * clamped_sigma * clamped_sigma);
  float sum = 0.0f;
  for (int i = -rad; i <= rad; ++i) {
    const float w = std::exp(-static_cast<float>(i * i) * inv_2s2);
    weights[static_cast<size_t>(i + rad)] = w;
    sum += w;
  }
  const float inv_sum = (sum > 0.0f) ? (1.0f / sum) : 1.0f;
  for (int i = 0; i <= 2 * rad; ++i) {
    weights[static_cast<size_t>(i)] *= inv_sum;
  }
  return rad;
}

inline uint8_t clamp_u8(float v) noexcept {
  const long r = std::lround(std::clamp(v, 0.0f, 255.0f));
  return static_cast<uint8_t>(std::clamp(r, 0L, 255L));
}

namespace detail {

struct Argb32Premul {
  static inline void load(const uint8_t* row, int x, uint8_t& a, uint8_t& r, uint8_t& g, uint8_t& b) noexcept {
    const uint32_t px = reinterpret_cast<const uint32_t*>(row)[x];
    a = static_cast<uint8_t>((px >> 24u) & 0xFFu);
    r = static_cast<uint8_t>((px >> 16u) & 0xFFu);
    g = static_cast<uint8_t>((px >> 8u) & 0xFFu);
    b = static_cast<uint8_t>(px & 0xFFu);
  }
  static inline void store(uint8_t* row, int x, uint8_t a, uint8_t r, uint8_t g, uint8_t b) noexcept {
    reinterpret_cast<uint32_t*>(row)[x] =
        (uint32_t{a} << 24u) | (uint32_t{std::min(a, r)} << 16u) | (uint32_t{std::min(a, g)} << 8u) | uint32_t{std::min(a, b)};
  }
  static inline float alpha_f(const uint8_t* row, int x) noexcept {
    return static_cast<float>((reinterpret_cast<const uint32_t*>(row)[x] >> 24u) & 0xFFu) * (1.0f / 255.0f);
  }
};

struct Rgba8Premul {
  static inline void load(const uint8_t* row, int x, uint8_t& a, uint8_t& r, uint8_t& g, uint8_t& b) noexcept {
    const size_t o = static_cast<size_t>(x) * 4u;
    r = row[o]; g = row[o + 1u]; b = row[o + 2u]; a = row[o + 3u];
  }
  static inline void store(uint8_t* row, int x, uint8_t a, uint8_t r, uint8_t g, uint8_t b) noexcept {
    const size_t o = static_cast<size_t>(x) * 4u;
    row[o] = std::min(a, r); row[o + 1u] = std::min(a, g); row[o + 2u] = std::min(a, b); row[o + 3u] = a;
  }
  static inline float alpha_f(const uint8_t* row, int x) noexcept {
    return static_cast<float>(row[static_cast<size_t>(x) * 4u + 3u]) * (1.0f / 255.0f);
  }
};

template <class Fmt>
inline void blur_impl(uint8_t* data, int width, int height, int stride_bytes, float sigma_px) {
  if (data == nullptr || width <= 0 || height <= 0 || stride_bytes < width * 4) return;
  std::array<float, 2 * kMaxBlurRadius + 1> kernel{};
  const int rad = build_gaussian_kernel(sigma_px, kernel);
  if (rad <= 0) return;
  const size_t pixel_count = static_cast<size_t>(width) * static_cast<size_t>(height);
  std::vector<float> tmp(pixel_count * 4u, 0.0f);
  for (int y = 0; y < height; ++y) {
    const uint8_t* srow = data + static_cast<size_t>(y) * static_cast<size_t>(stride_bytes);
    float* drow = tmp.data() + static_cast<size_t>(y) * static_cast<size_t>(width) * 4u;
    for (int x = 0; x < width; ++x) {
      float a = 0.0f, r = 0.0f, g = 0.0f, b = 0.0f;
      for (int k = std::max(-rad, -x), end = std::min(rad, width - 1 - x); k <= end; ++k) {
        uint8_t ca, cr, cg, cb;
        Fmt::load(srow, x + k, ca, cr, cg, cb);
        if (ca == 0u && cr == 0u && cg == 0u && cb == 0u) continue;
        const float w = kernel[static_cast<size_t>(k + rad)];
        a += static_cast<float>(ca) * w; r += static_cast<float>(cr) * w;
        g += static_cast<float>(cg) * w; b += static_cast<float>(cb) * w;
      }
      const size_t base = static_cast<size_t>(x) * 4u;
      drow[base] = a; drow[base + 1u] = r; drow[base + 2u] = g; drow[base + 3u] = b;
    }
  }
  for (int y = 0; y < height; ++y) {
    uint8_t* drow = data + static_cast<size_t>(y) * static_cast<size_t>(stride_bytes);
    const int k_min = std::max(-rad, -y), k_max = std::min(rad, height - 1 - y);
    for (int x = 0; x < width; ++x) {
      float a = 0.0f, r = 0.0f, g = 0.0f, b = 0.0f;
      for (int k = k_min; k <= k_max; ++k) {
        const float w = kernel[static_cast<size_t>(k + rad)];
        const size_t idx = (static_cast<size_t>(y + k) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
        a += tmp[idx] * w; r += tmp[idx + 1u] * w; g += tmp[idx + 2u] * w; b += tmp[idx + 3u] * w;
      }
      Fmt::store(drow, x, clamp_u8(a), clamp_u8(r), clamp_u8(g), clamp_u8(b));
    }
  }
}

template <typename T>
inline void morph_1d(const T* src, T* dst, int len, size_t stride, int r, bool dilate, int* q) noexcept {
  int head = 0, tail = 0;
  const auto push = [&](int p) noexcept {
    const T v = src[static_cast<size_t>(p) * stride];
    if (dilate) { while (tail > head && src[static_cast<size_t>(q[tail - 1]) * stride] <= v) --tail; }
    else { while (tail > head && src[static_cast<size_t>(q[tail - 1]) * stride] >= v) --tail; }
    q[tail++] = p;
  };
  for (int p = 0, lim = std::min(r, len); p < lim; ++p) push(p);
  for (int i = 0; i < len; ++i) {
    if (i + r < len) push(i + r);
    while (head < tail && q[head] + r < i) ++head;
    dst[static_cast<size_t>(i) * stride] = (!dilate && (i < r || i + r >= len)) ? T{0} : src[static_cast<size_t>(q[head]) * stride];
  }
}

template <class Fmt>
inline void morph_impl(uint8_t* data, int width, int height, int stride_bytes, uint32_t morph_op, float rx_px, float ry_px) {
  if (data == nullptr || width <= 0 || height <= 0 || stride_bytes < width * 4) return;
  const auto clamp_r = [](float v) noexcept -> int {
    return (!std::isfinite(v) || v <= 0.0f) ? 0
           : static_cast<int>(std::lround(std::clamp(static_cast<double>(v), 0.0, static_cast<double>(kMaxMorphRadius))));
  };
  const int rx = clamp_r(rx_px), ry = clamp_r(ry_px);
  if (rx <= 0 && ry <= 0) return;
  const bool dilate = morph_op == 1u;
  const size_t nbytes = static_cast<size_t>(width) * static_cast<size_t>(height) * 4u;
  std::vector<uint8_t> buf(nbytes, 0u), tmp(nbytes, 0u);
  std::vector<int> q(static_cast<size_t>(std::max(width, height)), 0);
  const size_t row_bytes = static_cast<size_t>(width) * 4u;
  for (int y = 0; y < height; ++y) {
    const uint8_t* srow = data + static_cast<size_t>(y) * static_cast<size_t>(stride_bytes);
    uint8_t* drow = buf.data() + static_cast<size_t>(y) * row_bytes;
    for (int x = 0; x < width; ++x) { uint8_t a, r, g, b; Fmt::load(srow, x, a, r, g, b); Rgba8Premul::store(drow, x, a, r, g, b); }
  }
  const uint8_t* h_out = buf.data();
  if (rx > 0) {
    for (int y = 0; y < height; ++y)
      for (size_t c = 0; c < 4u; ++c) morph_1d(buf.data() + static_cast<size_t>(y) * row_bytes + c, tmp.data() + static_cast<size_t>(y) * row_bytes + c, width, 4u, rx, dilate, q.data());
    h_out = tmp.data();
  }
  const uint8_t* final_buf = h_out;
  if (ry > 0) {
    uint8_t* v_dst = (h_out == tmp.data()) ? buf.data() : tmp.data();
    for (int x = 0; x < width; ++x)
      for (size_t c = 0; c < 4u; ++c) morph_1d(h_out + static_cast<size_t>(x) * 4u + c, v_dst + static_cast<size_t>(x) * 4u + c, height, row_bytes, ry, dilate, q.data());
    final_buf = v_dst;
  }
  for (int y = 0; y < height; ++y) {
    uint8_t* drow = data + static_cast<size_t>(y) * static_cast<size_t>(stride_bytes);
    const uint8_t* srow = final_buf + static_cast<size_t>(y) * row_bytes;
    for (int x = 0; x < width; ++x) { uint8_t a, r, g, b; Rgba8Premul::load(srow, x, a, r, g, b); Fmt::store(drow, x, a, r, g, b); }
  }
}

template <class Fmt>
inline void drop_shadow_impl(const uint8_t* src, int src_stride, uint8_t* dst, int dst_stride, int width, int height,
                             float dx_px, float dy_px, float sigma_px, SvgColor shadow_color, float spread_px) {
  if (src == nullptr || dst == nullptr || width <= 0 || height <= 0 || src_stride < width * 4 || dst_stride < width * 4) return;
  const size_t pixel_count = static_cast<size_t>(width) * static_cast<size_t>(height);
  std::vector<float> alpha(pixel_count, 0.0f);
  const auto sample_alpha = [&](int sx, int sy) noexcept -> float {
    if (sx < 0 || sy < 0 || sx >= width || sy >= height) return 0.0f;
    return Fmt::alpha_f(src + static_cast<size_t>(sy) * static_cast<size_t>(src_stride), sx);
  };
  const float w_f = static_cast<float>(width), h_f = static_cast<float>(height);
  if (std::isfinite(dx_px) && std::isfinite(dy_px)) {
    for (int y = 0; y < height; ++y) {
      const float sy_f = static_cast<float>(y) - dy_px;
      if (!std::isfinite(sy_f) || sy_f < -1.0f || sy_f >= h_f) continue;
      const int y0 = static_cast<int>(std::floor(sy_f));
      const float fy = sy_f - static_cast<float>(y0);
      for (int x = 0; x < width; ++x) {
        const float sx_f = static_cast<float>(x) - dx_px;
        if (!std::isfinite(sx_f) || sx_f < -1.0f || sx_f >= w_f) continue;
        const int x0 = static_cast<int>(std::floor(sx_f));
        const float fx = sx_f - static_cast<float>(x0);
        const float top = sample_alpha(x0, y0) + (sample_alpha(x0 + 1, y0) - sample_alpha(x0, y0)) * fx;
        const float bot = sample_alpha(x0, y0 + 1) + (sample_alpha(x0 + 1, y0 + 1) - sample_alpha(x0, y0 + 1)) * fx;
        alpha[static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)] = top + (bot - top) * fy;
      }
    }
  }
  if (std::isfinite(spread_px) && spread_px != 0.0f) {
    const int sr = static_cast<int>(std::lround(std::clamp(std::fabs(static_cast<double>(spread_px)), 0.0, static_cast<double>(kMaxMorphRadius))));
    if (sr > 0) {
      const bool dil = spread_px > 0.0f;
      std::vector<float> tmp(pixel_count, 0.0f);
      std::vector<int> q(static_cast<size_t>(std::max(width, height)), 0);
      for (int y = 0; y < height; ++y)
        morph_1d(alpha.data() + static_cast<size_t>(y) * static_cast<size_t>(width), tmp.data() + static_cast<size_t>(y) * static_cast<size_t>(width), width, 1u, sr, dil, q.data());
      for (int x = 0; x < width; ++x)
        morph_1d(tmp.data() + static_cast<size_t>(x), alpha.data() + static_cast<size_t>(x), height, static_cast<size_t>(width), sr, dil, q.data());
    }
  }
  std::array<float, 2 * kMaxBlurRadius + 1> kernel{};
  const int rad = build_gaussian_kernel(sigma_px, kernel);
  if (rad > 0) {
    std::vector<float> tmp(pixel_count, 0.0f);
    for (int y = 0; y < height; ++y) {
      const float* srow = alpha.data() + static_cast<size_t>(y) * static_cast<size_t>(width);
      float* drow = tmp.data() + static_cast<size_t>(y) * static_cast<size_t>(width);
      for (int x = 0; x < width; ++x) {
        float acc = 0.0f;
        for (int k = std::max(-rad, -x), end = std::min(rad, width - 1 - x); k <= end; ++k) acc += srow[x + k] * kernel[static_cast<size_t>(k + rad)];
        drow[x] = acc;
      }
    }
    for (int y = 0; y < height; ++y) {
      float* drow = alpha.data() + static_cast<size_t>(y) * static_cast<size_t>(width);
      for (int x = 0; x < width; ++x) {
        float acc = 0.0f;
        for (int k = std::max(-rad, -y), end = std::min(rad, height - 1 - y); k <= end; ++k) {
          acc += tmp[static_cast<size_t>(y + k) * static_cast<size_t>(width) + static_cast<size_t>(x)] * kernel[static_cast<size_t>(k + rad)];
        }
        drow[x] = acc;
      }
    }
  }
  const float sa = static_cast<float>(shadow_color.a) * (1.0f / 255.0f);
  const float sr = static_cast<float>(shadow_color.r), sg = static_cast<float>(shadow_color.g), sb = static_cast<float>(shadow_color.b);
  for (int y = 0; y < height; ++y) {
    uint8_t* drow = dst + static_cast<size_t>(y) * static_cast<size_t>(dst_stride);
    const float* arow = alpha.data() + static_cast<size_t>(y) * static_cast<size_t>(width);
    for (int x = 0; x < width; ++x) {
      const float out_a = std::clamp(arow[x] * sa, 0.0f, 1.0f);
      const uint8_t a8 = clamp_u8(out_a * 255.0f);
      if (a8 == 0u) { Fmt::store(drow, x, 0u, 0u, 0u, 0u); continue; }
      Fmt::store(drow, x, a8, clamp_u8(sr * out_a), clamp_u8(sg * out_a), clamp_u8(sb * out_a));
    }
  }
}

}  // namespace detail

inline void blur_argb32(uint8_t* data, int w, int h, int stride, float sigma_px) {
  detail::blur_impl<detail::Argb32Premul>(data, w, h, stride, sigma_px);
}
inline void blur_rgba8_premul(uint8_t* data, int w, int h, int stride, float sigma_px) {
  detail::blur_impl<detail::Rgba8Premul>(data, w, h, stride, sigma_px);
}
inline void morph_argb32(uint8_t* data, int w, int h, int stride, uint32_t morph_op, float rx_px, float ry_px) {
  detail::morph_impl<detail::Argb32Premul>(data, w, h, stride, morph_op, rx_px, ry_px);
}
inline void morph_rgba8_premul(uint8_t* data, int w, int h, int stride, uint32_t morph_op, float rx_px, float ry_px) {
  detail::morph_impl<detail::Rgba8Premul>(data, w, h, stride, morph_op, rx_px, ry_px);
}
inline void drop_shadow_argb32(const uint8_t* src, int src_stride, uint8_t* dst, int dst_stride, int w, int h,
                               float dx_px, float dy_px, float sigma_px, SvgColor shadow_color, float spread_px = 0.0f) {
  detail::drop_shadow_impl<detail::Argb32Premul>(src, src_stride, dst, dst_stride, w, h, dx_px, dy_px, sigma_px, shadow_color, spread_px);
}
inline void drop_shadow_rgba8_premul(const uint8_t* src, int src_stride, uint8_t* dst, int dst_stride, int w, int h,
                                     float dx_px, float dy_px, float sigma_px, SvgColor shadow_color, float spread_px = 0.0f) {
  detail::drop_shadow_impl<detail::Rgba8Premul>(src, src_stride, dst, dst_stride, w, h, dx_px, dy_px, sigma_px, shadow_color, spread_px);
}

/// Composites premultiplied RGBA8 `fg` over premultiplied RGBA8 `dst` in place (`src-over`).
inline void source_over_rgba8_premul(const uint8_t* fg, int fg_stride, uint8_t* dst, int dst_stride, int w, int h) noexcept {
  if (fg == nullptr || dst == nullptr || w <= 0 || h <= 0 || fg_stride < w * 4 || dst_stride < w * 4) return;
  for (int y = 0; y < h; ++y) {
    const uint8_t* frow = fg + static_cast<size_t>(y) * static_cast<size_t>(fg_stride);
    uint8_t* drow = dst + static_cast<size_t>(y) * static_cast<size_t>(dst_stride);
    for (int x = 0; x < w; ++x) {
      const size_t o = static_cast<size_t>(x) * 4u;
      const uint32_t inv_a = 255u - uint32_t{frow[o + 3u]};
      for (size_t c = 0u; c < 4u; ++c) {
        const uint32_t v = uint32_t{frow[o + c]} + (uint32_t{drow[o + c]} * inv_a + 127u) / 255u;
        drow[o + c] = static_cast<uint8_t>(std::min(v, 255u));
      }
    }
  }
}

}  // namespace nv::svg::filter
