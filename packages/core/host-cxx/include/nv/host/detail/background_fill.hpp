// NV host runtime: decoder, encoder, and CSS Color 4 conversion helpers for `nv.res.background_fill`
// (word-identical to `nativeview_tables::tables::resources::paint_res` and `wide_color`):
//
//   tag 0 (Solid):      [0, u32 rgba8888]                                            (8 bytes)
//   tag 1 (Linear):     [1, f32 angle_deg, u32 count, (f32 offset, u32 rgba)*]
//   tag 2 (Radial):     [2, f32 cx, f32 cy, f32 radius, u32 count, (f32 off, u32)*]
//   tag 3 (WideSolid):  [3, u32 color_space (0..=4), f32 r, f32 g, f32 b, f32 a]     (24 bytes)
//                       all 4 floats finite, none -0.0 (0x80000000), 0.0 <= a <= 1.0.
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "../../generated/nv_tables.generated.h"
#include "../api.h"
#include "../xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kBackgroundFillKind = Key64::of("nv.res.background_fill");
static_assert(kBackgroundFillKind.value == NV_TABLE_VISUAL_BACKGROUND_FILL_RESOURCE_KIND,
              "kBackgroundFillKind must match generated NV_TABLE_VISUAL_BACKGROUND_FILL_RESOURCE_KIND");

/// Supported color spaces matching `nativeview_tables::wide_color::ColorSpace`.
enum class ColorSpace : uint8_t {
  Srgb = 0u,
  DisplayP3 = 1u,
  Rec2020 = 2u,
  LinearSrgb = 3u,
  LinearDisplayP3 = 4u,
};

[[nodiscard]] constexpr std::optional<ColorSpace> color_space_from_u32(uint32_t raw) noexcept {
  return raw <= 4u ? std::optional<ColorSpace>(static_cast<ColorSpace>(raw)) : std::nullopt;
}

[[nodiscard]] constexpr std::string_view color_space_css_name(ColorSpace space) noexcept {
  switch (space) {
    case ColorSpace::Srgb: return "srgb";
    case ColorSpace::DisplayP3: return "display-p3";
    case ColorSpace::Rec2020: return "rec2020";
    case ColorSpace::LinearSrgb: return "srgb-linear";
    case ColorSpace::LinearDisplayP3: return "display-p3-linear";
  }
  return "srgb";
}

/// Extended-range floating-point RGBA color tagged with its `ColorSpace`.
struct WideColor {
  float r = 0.0f;
  float g = 0.0f;
  float b = 0.0f;
  float a = 0.0f;
  ColorSpace space = ColorSpace::Srgb;

  [[nodiscard]] bool is_visible() const noexcept { return std::isfinite(a) && a > 0.0f; }
  friend bool operator==(const WideColor&, const WideColor&) noexcept = default;
};

/// Decoded `nv.res.background_fill` resource matching `nativeview_tables::BackgroundFillRes`.
struct BackgroundFill {
  enum class Kind : uint8_t { Solid = 0u, Linear = 1u, Radial = 2u, WideSolid = 3u, Conic = 4u };

  struct GradientStop {
    float offset = 0.0f;
    uint32_t color = 0u;
    friend bool operator==(const GradientStop&, const GradientStop&) noexcept = default;
  };

  Kind kind = Kind::Solid;
  uint32_t solid_rgba = 0u;
  WideColor wide_solid{};
  float angle_deg = 180.0f;
  float center_x = 0.5f;
  float center_y = 0.5f;
  float radius = 1.0f;
  float start_angle_rad = 0.0f;
  std::vector<GradientStop> stops;

  friend bool operator==(const BackgroundFill&, const BackgroundFill&) noexcept = default;
};

namespace detail {

[[nodiscard]] inline double srgb_to_linear_f64(double c) noexcept {
  const double sign = c < 0.0 ? -1.0 : 1.0;
  const double a = std::fabs(c);
  return a <= 0.04045 ? c / 12.92 : sign * std::pow((a + 0.055) / 1.055, 2.4);
}

[[nodiscard]] inline double linear_to_srgb_f64(double c) noexcept {
  const double sign = c < 0.0 ? -1.0 : 1.0;
  const double a = std::fabs(c);
  return a <= 0.0031308 ? 12.92 * c : sign * (1.055 * std::pow(a, 1.0 / 2.4) - 0.055);
}

[[nodiscard]] inline double rec2020_to_linear_f64(double c) noexcept {
  constexpr double kAlpha = 1.09929682680944;
  constexpr double kBeta = 0.018053968510807;
  const double sign = c < 0.0 ? -1.0 : 1.0;
  const double a = std::fabs(c);
  return a < 4.5 * kBeta ? c / 4.5 : sign * std::pow((a + kAlpha - 1.0) / kAlpha, 1.0 / 0.45);
}

[[nodiscard]] inline double linear_to_rec2020_f64(double c) noexcept {
  constexpr double kAlpha = 1.09929682680944;
  constexpr double kBeta = 0.018053968510807;
  const double sign = c < 0.0 ? -1.0 : 1.0;
  const double a = std::fabs(c);
  return a < kBeta ? 4.5 * c : sign * (kAlpha * std::pow(a, 0.45) - (kAlpha - 1.0));
}

using Mat3 = std::array<std::array<double, 3>, 3>;
using Vec3 = std::array<double, 3>;

[[nodiscard]] constexpr Vec3 mat3_mul(const Mat3& m, const Vec3& v) noexcept {
  return {
      m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
      m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
      m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
  };
}

// Exact CSS Color 4 D65 matrices (matching `packages/core/tables/src/wide_color/mod.rs`).
inline constexpr Mat3 kLinSrgbToXyz = {{
    {0.4123907992659595, 0.357584339383878, 0.1804807884018343},
    {0.21263900587151036, 0.715168678767756, 0.07219231536073371},
    {0.01933081871559185, 0.11919477979462599, 0.9505321522496607},
}};
inline constexpr Mat3 kXyzToLinSrgb = {{
    {3.2409699419045213, -1.5373831775700935, -0.4986107602930033},
    {-0.9692436362808798, 1.8759675015077206, 0.04155505740717561},
    {0.05563007969699361, -0.20397695888897657, 1.0569715142428786},
}};
inline constexpr Mat3 kLinP3ToXyz = {{
    {0.4865709486482162, 0.26566769316909306, 0.1982172852343625},
    {0.2289745640697488, 0.6917385218365064, 0.079286914093745},
    {0.0, 0.04511338185890264, 1.043944368900976},
}};
inline constexpr Mat3 kXyzToLinP3 = {{
    {2.493496911941425, -0.9313836179191239, -0.40271078445071684},
    {-0.8294889695615747, 1.7626640603183463, 0.023624685841943577},
    {0.03584583024378447, -0.07617238926804182, 0.9568845240076872},
}};
inline constexpr Mat3 kLinRec2020ToXyz = {{
    {0.6369580483012914, 0.14461690358620832, 0.1688809751641721},
    {0.2627002120112671, 0.6779980715188708, 0.05930171646986196},
    {0.0, 0.028072693049087428, 1.060985057710791},
}};
inline constexpr Mat3 kXyzToLinRec2020 = {{
    {1.7166511879712674, -0.35567078377639233, -0.25336628137365974},
    {-0.6666843518324892, 1.6164812366349395, 0.01576854581391113},
    {0.017639857445310783, -0.042770613257808524, 0.9421031212354738},
}};

[[nodiscard]] inline Vec3 lin_srgb_to_oklab(const Vec3& rgb) noexcept {
  const double l = std::cbrt(0.4122214708 * rgb[0] + 0.5363325363 * rgb[1] + 0.0514459929 * rgb[2]);
  const double m = std::cbrt(0.2119034982 * rgb[0] + 0.6806995451 * rgb[1] + 0.1073969566 * rgb[2]);
  const double s = std::cbrt(0.0883024619 * rgb[0] + 0.2817188376 * rgb[1] + 0.6299787005 * rgb[2]);
  return {
      0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
      1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
      0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
  };
}

[[nodiscard]] inline Vec3 oklab_to_lin_srgb(const Vec3& lab) noexcept {
  const double l_ = lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2];
  const double m_ = lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2];
  const double s_ = lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2];
  const double l = l_ * l_ * l_;
  const double m = m_ * m_ * m_;
  const double s = s_ * s_ * s_;
  return {
      4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
      -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
      -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
  };
}

[[nodiscard]] inline bool in_unit_gamut(const Vec3& rgb) noexcept {
  constexpr double kEps = 1e-6;
  return rgb[0] >= -kEps && rgb[0] <= 1.0 + kEps && rgb[1] >= -kEps && rgb[1] <= 1.0 + kEps && rgb[2] >= -kEps &&
         rgb[2] <= 1.0 + kEps;
}

[[nodiscard]] inline float clean_wide_f32(float v) noexcept { return std::isfinite(v) ? (v == 0.0f ? 0.0f : v) : 0.0f; }

inline void append_fixed_f32(std::string& out, float raw, int precision) {
  const float v = clean_wide_f32(raw);
  char buf[48];
  const int n = std::snprintf(buf, sizeof(buf), "%.*f", precision, static_cast<double>(v));
  if (n > 0) {
    const size_t len = std::min<size_t>(static_cast<size_t>(n), sizeof(buf) - 1u);
    for (size_t i = 0u; i < len; ++i) out.push_back(buf[i] == ',' ? '.' : buf[i]);
  } else {
    out.push_back('0');
  }
}

}  // namespace detail

/// Validates and decodes `nv.res.background_fill` (tags 0..=3) bit-identically to Rust `BackgroundFillRes`.
[[nodiscard]] inline std::optional<BackgroundFill> decode_background_fill(std::span<const uint8_t> bytes) {
  constexpr uint32_t kMaxStops = 4096u;
  constexpr uint32_t kNegZeroBits = 0x80000000u;
  if ((bytes.size() & 3u) != 0u || bytes.size() < 4u) return std::nullopt;
  const size_t words = bytes.size() / 4u;
  const auto word = [&](size_t idx) noexcept -> uint32_t { return nv_load_u32_le(bytes.data() + idx * 4u); };
  const auto fword = [&](size_t idx) noexcept -> float { return std::bit_cast<float>(word(idx)); };

  BackgroundFill out;
  switch (word(0u)) {
    case 0u: {
      if (words != 2u) return std::nullopt;
      out.kind = BackgroundFill::Kind::Solid;
      out.solid_rgba = word(1u);
      return out;
    }
    case 1u: {
      if (words < 3u) return std::nullopt;
      const float angle = fword(1u);
      const uint32_t count = word(2u);
      if (count > kMaxStops || !std::isfinite(angle) || words != size_t{3u} + size_t{count} * 2u) return std::nullopt;
      out.kind = BackgroundFill::Kind::Linear;
      out.angle_deg = angle;
      out.stops.reserve(std::min<uint32_t>(count, 16u));
      for (uint32_t i = 0u; i < count; ++i) {
        const float off = fword(size_t{3u} + size_t{i} * 2u);
        if (!std::isfinite(off)) return std::nullopt;
        out.stops.push_back(BackgroundFill::GradientStop{off, word(size_t{4u} + size_t{i} * 2u)});
      }
      return out;
    }
    case 2u: {
      if (words < 5u) return std::nullopt;
      const float cx = fword(1u), cy = fword(2u), rad = fword(3u);
      const uint32_t count = word(4u);
      if (count > kMaxStops || !std::isfinite(cx) || !std::isfinite(cy) || !std::isfinite(rad) || rad < 0.0f ||
          words != size_t{5u} + size_t{count} * 2u) {
        return std::nullopt;
      }
      out.kind = BackgroundFill::Kind::Radial;
      out.center_x = cx;
      out.center_y = cy;
      out.radius = rad;
      out.stops.reserve(std::min<uint32_t>(count, 16u));
      for (uint32_t i = 0u; i < count; ++i) {
        const float off = fword(size_t{5u} + size_t{i} * 2u);
        if (!std::isfinite(off)) return std::nullopt;
        out.stops.push_back(BackgroundFill::GradientStop{off, word(size_t{6u} + size_t{i} * 2u)});
      }
      return out;
    }
    case 3u: {
      if (words != 6u) return std::nullopt;
      const auto space = color_space_from_u32(word(1u));
      if (!space) return std::nullopt;
      const uint32_t rw = word(2u), gw = word(3u), bw = word(4u), aw = word(5u);
      if (rw == kNegZeroBits || gw == kNegZeroBits || bw == kNegZeroBits || aw == kNegZeroBits) return std::nullopt;
      const float r = std::bit_cast<float>(rw), g = std::bit_cast<float>(gw);
      const float b = std::bit_cast<float>(bw), a = std::bit_cast<float>(aw);
      if (!std::isfinite(r) || !std::isfinite(g) || !std::isfinite(b) || !std::isfinite(a) || a < 0.0f || a > 1.0f) {
        return std::nullopt;
      }
      out.kind = BackgroundFill::Kind::WideSolid;
      out.wide_solid = WideColor{r, g, b, a, *space};
      return out;
    }
    case 4u: {
      if (words < 5u) return std::nullopt;
      const float cx = fword(1u), cy = fword(2u), start_rad = fword(3u);
      const uint32_t count = word(4u);
      if (count < 2u || count > kMaxStops || !std::isfinite(cx) || !std::isfinite(cy) || !std::isfinite(start_rad) ||
          words != size_t{5u} + size_t{count} * 2u) {
        return std::nullopt;
      }
      // Strict ingress validation BEFORE any allocation (zero-reserve-on-invalid).
      float prev = 0.0f;
      for (uint32_t i = 0u; i < count; ++i) {
        const float off = fword(size_t{5u} + size_t{i} * 2u);
        if (!std::isfinite(off) || off < 0.0f || off > 1.0f || off < prev) return std::nullopt;
        prev = off;
      }
      out.kind = BackgroundFill::Kind::Conic;
      out.center_x = cx;
      out.center_y = cy;
      out.start_angle_rad = start_rad;
      out.stops.reserve(count);
      for (uint32_t i = 0u; i < count; ++i) {
        out.stops.push_back(BackgroundFill::GradientStop{
            fword(size_t{5u} + size_t{i} * 2u), word(size_t{6u} + size_t{i} * 2u)});
      }
      return out;
    }
    default: return std::nullopt;
  }
}

[[nodiscard]] inline std::vector<uint8_t> encode_solid_fill(uint32_t rgba) {
  std::vector<uint8_t> out;
  out.reserve(8u);
  auto put = [&out](uint32_t w) {
    for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
  };
  put(0u);
  put(rgba);
  return out;
}

/// Encodes a canonical `WideSolid` (`tag = 3`) payload; canonicalizes `-0.0` to `+0.0` and clamps alpha to `[0, 1]`.
[[nodiscard]] inline std::vector<uint8_t> encode_wide_solid_fill(WideColor c) {
  std::vector<uint8_t> out;
  out.reserve(24u);
  auto put = [&out](uint32_t w) {
    for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
  };
  const float r = detail::clean_wide_f32(c.r);
  const float g = detail::clean_wide_f32(c.g);
  const float b = detail::clean_wide_f32(c.b);
  const float a = std::clamp(detail::clean_wide_f32(c.a), 0.0f, 1.0f);
  put(3u);
  put(static_cast<uint32_t>(c.space));
  put(std::bit_cast<uint32_t>(r));
  put(std::bit_cast<uint32_t>(g));
  put(std::bit_cast<uint32_t>(b));
  put(std::bit_cast<uint32_t>(a));
  return out;
}

/// Encodes a canonical `Conic` (`tag = 4`) payload matching `BackgroundFillRes`.
[[nodiscard]] inline std::vector<uint8_t> encode_conic_fill(
    float cx, float cy, float start_angle_rad, std::span<const BackgroundFill::GradientStop> stops) {
  std::vector<uint8_t> out;
  out.reserve((5u + stops.size() * 2u) * 4u);
  auto put = [&out](uint32_t w) {
    for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
  };
  put(4u);
  put(std::bit_cast<uint32_t>(cx));
  put(std::bit_cast<uint32_t>(cy));
  put(std::bit_cast<uint32_t>(start_angle_rad));
  put(static_cast<uint32_t>(stops.size()));
  for (const auto& st : stops) {
    put(std::bit_cast<uint32_t>(st.offset));
    put(st.color);
  }
  return out;
}

/// Converts `c` into `target` color space using exact CSS Color 4 D65 matrices (preserving HDR > 1.0).
[[nodiscard]] inline WideColor wide_color_to_space(WideColor c, ColorSpace target) noexcept {
  const float r = detail::clean_wide_f32(c.r);
  const float g = detail::clean_wide_f32(c.g);
  const float b = detail::clean_wide_f32(c.b);
  const float a = std::clamp(detail::clean_wide_f32(c.a), 0.0f, 1.0f);
  if (c.space == target) return WideColor{r, g, b, a, target};
  detail::Vec3 xyz{};
  switch (c.space) {
    case ColorSpace::Srgb:
      xyz = detail::mat3_mul(detail::kLinSrgbToXyz,
                             {detail::srgb_to_linear_f64(r), detail::srgb_to_linear_f64(g), detail::srgb_to_linear_f64(b)});
      break;
    case ColorSpace::DisplayP3:
      xyz = detail::mat3_mul(detail::kLinP3ToXyz,
                             {detail::srgb_to_linear_f64(r), detail::srgb_to_linear_f64(g), detail::srgb_to_linear_f64(b)});
      break;
    case ColorSpace::Rec2020:
      xyz = detail::mat3_mul(detail::kLinRec2020ToXyz, {detail::rec2020_to_linear_f64(r),
                                                        detail::rec2020_to_linear_f64(g), detail::rec2020_to_linear_f64(b)});
      break;
    case ColorSpace::LinearSrgb: xyz = detail::mat3_mul(detail::kLinSrgbToXyz, {r, g, b}); break;
    case ColorSpace::LinearDisplayP3: xyz = detail::mat3_mul(detail::kLinP3ToXyz, {r, g, b}); break;
  }
  detail::Vec3 dst{};
  switch (target) {
    case ColorSpace::Srgb: {
      const auto lin = detail::mat3_mul(detail::kXyzToLinSrgb, xyz);
      dst = {detail::linear_to_srgb_f64(lin[0]), detail::linear_to_srgb_f64(lin[1]), detail::linear_to_srgb_f64(lin[2])};
      break;
    }
    case ColorSpace::DisplayP3: {
      const auto lin = detail::mat3_mul(detail::kXyzToLinP3, xyz);
      dst = {detail::linear_to_srgb_f64(lin[0]), detail::linear_to_srgb_f64(lin[1]), detail::linear_to_srgb_f64(lin[2])};
      break;
    }
    case ColorSpace::Rec2020: {
      const auto lin = detail::mat3_mul(detail::kXyzToLinRec2020, xyz);
      dst = {detail::linear_to_rec2020_f64(lin[0]), detail::linear_to_rec2020_f64(lin[1]),
             detail::linear_to_rec2020_f64(lin[2])};
      break;
    }
    case ColorSpace::LinearSrgb: dst = detail::mat3_mul(detail::kXyzToLinSrgb, xyz); break;
    case ColorSpace::LinearDisplayP3: dst = detail::mat3_mul(detail::kXyzToLinP3, xyz); break;
  }
  return WideColor{detail::clean_wide_f32(static_cast<float>(dst[0])), detail::clean_wide_f32(static_cast<float>(dst[1])),
                   detail::clean_wide_f32(static_cast<float>(dst[2])), a, target};
}

/// Converts `c` into extended linear sRGB (`scRGB` for Direct2D `R16G16B16A16_FLOAT` targets).
[[nodiscard]] inline WideColor wide_color_to_linear_srgb(WideColor c) noexcept {
  return wide_color_to_space(c, ColorSpace::LinearSrgb);
}

/// Perceptually maps `c` into gamma-encoded sRGB `[0, 1]` floats via OKLab chroma bisection
/// (matching `nativeview_tables::wide_color::WideColor::to_srgb_gamut_mapped`).
[[nodiscard]] inline std::array<float, 4> wide_color_to_srgb_gamut_mapped(WideColor c) noexcept {
  const WideColor lin = wide_color_to_space(c, ColorSpace::LinearSrgb);
  const detail::Vec3 rgb{static_cast<double>(lin.r), static_cast<double>(lin.g), static_cast<double>(lin.b)};
  detail::Vec3 mapped = rgb;
  if (!detail::in_unit_gamut(rgb)) {
    const detail::Vec3 lab = detail::lin_srgb_to_oklab(rgb);
    if (lab[0] <= 0.0) {
      mapped = {0.0, 0.0, 0.0};
    } else if (lab[0] >= 1.0) {
      mapped = {1.0, 1.0, 1.0};
    } else {
      double lo = 0.0, hi = 1.0;
      detail::Vec3 best = detail::oklab_to_lin_srgb({lab[0], 0.0, 0.0});
      for (int i = 0; i < 18; ++i) {
        const double mid = 0.5 * (lo + hi);
        const detail::Vec3 cand = detail::oklab_to_lin_srgb({lab[0], lab[1] * mid, lab[2] * mid});
        if (detail::in_unit_gamut(cand)) {
          lo = mid;
          best = cand;
        } else {
          hi = mid;
        }
      }
      mapped = best;
    }
  }
  const auto to_srgb = [](double v) noexcept -> float {
    return static_cast<float>(std::clamp(detail::linear_to_srgb_f64(std::clamp(v, 0.0, 1.0)), 0.0, 1.0));
  };
  return {to_srgb(mapped[0]), to_srgb(mapped[1]), to_srgb(mapped[2]), std::clamp(lin.a, 0.0f, 1.0f)};
}

/// Packs OKLab gamut-mapped sRGB into RGBA8888 (`r | g<<8 | b<<16 | a<<24`).
[[nodiscard]] inline uint32_t wide_color_to_srgb_gamut_mapped_rgba(WideColor c) noexcept {
  const auto f = wide_color_to_srgb_gamut_mapped(c);
  const auto u8 = [](float v) noexcept -> uint32_t {
    return static_cast<uint32_t>(std::clamp<long>(std::lround(static_cast<double>(v) * 255.0), 0L, 255L));
  };
  return u8(f[0]) | (u8(f[1]) << 8u) | (u8(f[2]) << 16u) | (u8(f[3]) << 24u);
}

/// Formats `c` as a CSS Color 4 `color(<space> r g b / a)` literal (matching Rust `WideColor::write_css`).
[[nodiscard]] inline std::string wide_color_to_css_color4(WideColor c) {
  const float r = detail::clean_wide_f32(c.r);
  const float g = detail::clean_wide_f32(c.g);
  const float b = detail::clean_wide_f32(c.b);
  const float a = std::clamp(detail::clean_wide_f32(c.a), 0.0f, 1.0f);
  std::string out;
  out.reserve(52u);
  out += "color(";
  out += color_space_css_name(c.space);
  out.push_back(' ');
  detail::append_fixed_f32(out, r, 5);
  out.push_back(' ');
  detail::append_fixed_f32(out, g, 5);
  out.push_back(' ');
  detail::append_fixed_f32(out, b, 5);
  if (std::fabs(a - 1.0f) >= 1e-4f) {
    out += " / ";
    detail::append_fixed_f32(out, a, 4);
  }
  out.push_back(')');
  return out;
}

}  // namespace nv::host
