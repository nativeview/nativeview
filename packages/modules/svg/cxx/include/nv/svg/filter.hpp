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
inline constexpr int kMaxLayerDim = 4096;

/// Builds a normalized 1D Gaussian kernel of half-width `rad` (`2 * rad + 1` taps).
inline int build_gaussian_kernel(float sigma, std::array<float, 2 * kMaxBlurRadius + 1>& weights) noexcept {
  if (!std::isfinite(sigma) || sigma <= 0.05f) return 0;
  const int rad = std::clamp(static_cast<int>(std::ceil(sigma * 3.0f)), 1, kMaxBlurRadius);
  const float inv_2s2 = 1.0f / (2.0f * sigma * sigma);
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

/// Applies an in-place separable Gaussian blur (`edgeMode="none"`, zero outside bounds) to a
/// 32-bit native-endian ARGB buffer (`0xAARRGGBB`, alpha-scaled channels).
inline void blur_argb32(uint8_t* data, int width, int height, int stride_bytes, float sigma_px) {
  if (data == nullptr || width <= 0 || height <= 0 || stride_bytes < width * 4) return;
  std::array<float, 2 * kMaxBlurRadius + 1> kernel{};
  const int rad = build_gaussian_kernel(sigma_px, kernel);
  if (rad <= 0) return;

  const size_t pixel_count = static_cast<size_t>(width) * static_cast<size_t>(height);
  std::vector<float> tmp(pixel_count * 4u, 0.0f);

  // Horizontal pass: read ARGB32 rows -> write float RGBA rows in `tmp`.
  for (int y = 0; y < height; ++y) {
    const auto* src_row = reinterpret_cast<const uint32_t*>(data + static_cast<size_t>(y) * static_cast<size_t>(stride_bytes));
    float* dst_row = tmp.data() + static_cast<size_t>(y) * static_cast<size_t>(width) * 4u;
    for (int x = 0; x < width; ++x) {
      float a = 0.0f, r = 0.0f, g = 0.0f, b = 0.0f;
      const int k_min = std::max(-rad, -x);
      const int k_max = std::min(rad, width - 1 - x);
      for (int k = k_min; k <= k_max; ++k) {
        const uint32_t px = src_row[x + k];
        if (px == 0u) continue;
        const float w = kernel[static_cast<size_t>(k + rad)];
        a += static_cast<float>((px >> 24u) & 0xFFu) * w;
        r += static_cast<float>((px >> 16u) & 0xFFu) * w;
        g += static_cast<float>((px >> 8u) & 0xFFu) * w;
        b += static_cast<float>(px & 0xFFu) * w;
      }
      const size_t base = static_cast<size_t>(x) * 4u;
      dst_row[base + 0u] = a;
      dst_row[base + 1u] = r;
      dst_row[base + 2u] = g;
      dst_row[base + 3u] = b;
    }
  }

  // Vertical pass: read `tmp` -> write ARGB32 back to `data`.
  for (int y = 0; y < height; ++y) {
    auto* dst_row = reinterpret_cast<uint32_t*>(data + static_cast<size_t>(y) * static_cast<size_t>(stride_bytes));
    const int k_min = std::max(-rad, -y);
    const int k_max = std::min(rad, height - 1 - y);
    for (int x = 0; x < width; ++x) {
      float a = 0.0f, r = 0.0f, g = 0.0f, b = 0.0f;
      for (int k = k_min; k <= k_max; ++k) {
        const float w = kernel[static_cast<size_t>(k + rad)];
        const size_t idx = (static_cast<size_t>(y + k) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
        a += tmp[idx + 0u] * w;
        r += tmp[idx + 1u] * w;
        g += tmp[idx + 2u] * w;
        b += tmp[idx + 3u] * w;
      }
      const uint8_t a8 = clamp_u8(a);
      const uint8_t r8 = std::min(a8, clamp_u8(r));
      const uint8_t g8 = std::min(a8, clamp_u8(g));
      const uint8_t b8 = std::min(a8, clamp_u8(b));
      dst_row[x] = (uint32_t{a8} << 24u) | (uint32_t{r8} << 16u) | (uint32_t{g8} << 8u) | uint32_t{b8};
    }
  }
}

/// Renders an offset, Gaussian-blurred drop shadow from `src` alpha into `dst` (32-bit ARGB).
inline void drop_shadow_argb32(const uint8_t* src, int src_stride, uint8_t* dst, int dst_stride, int width, int height,
                               float dx_px, float dy_px, float sigma_px, SvgColor shadow_color) {
  if (src == nullptr || dst == nullptr || width <= 0 || height <= 0) return;
  if (src_stride < width * 4 || dst_stride < width * 4) return;
  const size_t pixel_count = static_cast<size_t>(width) * static_cast<size_t>(height);
  std::vector<float> alpha(pixel_count, 0.0f);

  const auto sample_alpha = [&](int sx, int sy) noexcept -> float {
    if (sx < 0 || sy < 0 || sx >= width || sy >= height) return 0.0f;
    const auto* row = reinterpret_cast<const uint32_t*>(src + static_cast<size_t>(sy) * static_cast<size_t>(src_stride));
    return static_cast<float>((row[sx] >> 24u) & 0xFFu) * (1.0f / 255.0f);
  };

  // Shift alpha by (+dx_px, +dy_px) using bilinear sampling.
  for (int y = 0; y < height; ++y) {
    const float sy_f = static_cast<float>(y) - dy_px;
    const int y0 = static_cast<int>(std::floor(sy_f));
    const float fy = sy_f - static_cast<float>(y0);
    for (int x = 0; x < width; ++x) {
      const float sx_f = static_cast<float>(x) - dx_px;
      const int x0 = static_cast<int>(std::floor(sx_f));
      const float fx = sx_f - static_cast<float>(x0);
      const float a00 = sample_alpha(x0, y0);
      const float a10 = sample_alpha(x0 + 1, y0);
      const float a01 = sample_alpha(x0, y0 + 1);
      const float a11 = sample_alpha(x0 + 1, y0 + 1);
      const float top = a00 + (a10 - a00) * fx;
      const float bot = a01 + (a11 - a01) * fx;
      alpha[static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)] = top + (bot - top) * fy;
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
        const int k_min = std::max(-rad, -x);
        const int k_max = std::min(rad, width - 1 - x);
        for (int k = k_min; k <= k_max; ++k) {
          acc += srow[x + k] * kernel[static_cast<size_t>(k + rad)];
        }
        drow[x] = acc;
      }
    }
    for (int y = 0; y < height; ++y) {
      float* drow = alpha.data() + static_cast<size_t>(y) * static_cast<size_t>(width);
      const int k_min = std::max(-rad, -y);
      const int k_max = std::min(rad, height - 1 - y);
      for (int x = 0; x < width; ++x) {
        float acc = 0.0f;
        for (int k = k_min; k <= k_max; ++k) {
          acc += tmp[static_cast<size_t>(y + k) * static_cast<size_t>(width) + static_cast<size_t>(x)] *
                 kernel[static_cast<size_t>(k + rad)];
        }
        drow[x] = acc;
      }
    }
  }

  const float sa = static_cast<float>(shadow_color.a) * (1.0f / 255.0f);
  const float sr = static_cast<float>(shadow_color.r);
  const float sg = static_cast<float>(shadow_color.g);
  const float sb = static_cast<float>(shadow_color.b);
  for (int y = 0; y < height; ++y) {
    auto* dst_row = reinterpret_cast<uint32_t*>(dst + static_cast<size_t>(y) * static_cast<size_t>(dst_stride));
    const float* arow = alpha.data() + static_cast<size_t>(y) * static_cast<size_t>(width);
    for (int x = 0; x < width; ++x) {
      const float out_a = std::clamp(arow[x] * sa, 0.0f, 1.0f);
      const uint8_t a8 = clamp_u8(out_a * 255.0f);
      if (a8 == 0u) {
        dst_row[x] = 0u;
        continue;
      }
      const uint8_t r8 = std::min(a8, clamp_u8(sr * out_a));
      const uint8_t g8 = std::min(a8, clamp_u8(sg * out_a));
      const uint8_t b8 = std::min(a8, clamp_u8(sb * out_a));
      dst_row[x] = (uint32_t{a8} << 24u) | (uint32_t{r8} << 16u) | (uint32_t{g8} << 8u) | uint32_t{b8};
    }
  }
}

}  // namespace nv::svg::filter
