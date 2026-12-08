// Shared C++20 `nv.image` procedural PNG presets, fit/sampling/tint state, and pixel self-test
// shared by the standalone Qt 6 Widgets and GTK4 showcases.
#pragma once

#include <nv/host/testing/showcase_pixels.hpp>
#include <nv/image/source.hpp>
#include <nv/media_fit/placement.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <iostream>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::image::showcase {

/// Interactive stage canvas dimensions hosting the primary image card and 5-fit strip.
inline constexpr float kCanvasWidth = 820.0f;
inline constexpr float kCanvasHeight = 390.0f;

/// Dark slate panel & card backdrop matching the Skia/Web showcase.
inline constexpr std::array<uint8_t, 3u> kPanelBgRgb = {15u, 23u, 42u};
inline constexpr std::array<uint8_t, 3u> kCardBgRgb = {24u, 33u, 52u};
inline constexpr std::array<uint8_t, 3u> kStageBgRgb = {11u, 17u, 32u};

enum class ImagePreset : uint8_t {
  LandscapeBands = 0u,
  PortraitBars = 1u,
  PixelSprite = 2u,
  AlphaBadge = 3u,
};

inline constexpr std::array<ImagePreset, 4u> kAllPresets = {
    ImagePreset::LandscapeBands,
    ImagePreset::PortraitBars,
    ImagePreset::PixelSprite,
    ImagePreset::AlphaBadge,
};

[[nodiscard]] constexpr const char* preset_label(ImagePreset preset) noexcept {
  switch (preset) {
    case ImagePreset::LandscapeBands: return "Landscape 2:1";
    case ImagePreset::PortraitBars: return "Portrait 1:2";
    case ImagePreset::PixelSprite: return "8x8 Sprite";
    case ImagePreset::AlphaBadge: return "Alpha Badge";
  }
  return "Landscape 2:1";
}

[[nodiscard]] constexpr std::pair<uint32_t, uint32_t> preset_size(ImagePreset preset) noexcept {
  switch (preset) {
    case ImagePreset::LandscapeBands: return {64u, 32u};
    case ImagePreset::PortraitBars: return {32u, 64u};
    case ImagePreset::PixelSprite: return {8u, 8u};
    case ImagePreset::AlphaBadge: return {32u, 32u};
  }
  return {64u, 32u};
}

inline constexpr std::array<uint8_t, 5u> kAllFits = {
    NV_IMAGE_FIT_COVER,
    NV_IMAGE_FIT_CONTAIN,
    NV_IMAGE_FIT_FILL,
    NV_IMAGE_FIT_NONE,
    NV_IMAGE_FIT_SCALE_DOWN,
};

[[nodiscard]] constexpr const char* fit_label(uint8_t fit) noexcept {
  switch (fit) {
    case NV_IMAGE_FIT_COVER: return "Cover";
    case NV_IMAGE_FIT_CONTAIN: return "Contain";
    case NV_IMAGE_FIT_FILL: return "Fill";
    case NV_IMAGE_FIT_NONE: return "None";
    case NV_IMAGE_FIT_SCALE_DOWN: return "ScaleDown";
    default: return "Cover";
  }
}

inline constexpr std::array<uint8_t, 4u> kAllSamplings = {
    NV_IMAGE_SAMPLING_AUTO,
    NV_IMAGE_SAMPLING_NEAREST,
    NV_IMAGE_SAMPLING_LINEAR,
    NV_IMAGE_SAMPLING_HIGH,
};

[[nodiscard]] constexpr const char* sampling_label(uint8_t sampling) noexcept {
  switch (sampling) {
    case NV_IMAGE_SAMPLING_AUTO: return "Auto";
    case NV_IMAGE_SAMPLING_NEAREST: return "Nearest";
    case NV_IMAGE_SAMPLING_LINEAR: return "Linear";
    case NV_IMAGE_SAMPLING_HIGH: return "High";
    default: return "Auto";
  }
}

enum class TintPreset : uint8_t {
  Original = 0u,
  Cyan = 1u,
  Amber = 2u,
  Rose = 3u,
};

inline constexpr std::array<TintPreset, 4u> kAllTints = {
    TintPreset::Original,
    TintPreset::Cyan,
    TintPreset::Amber,
    TintPreset::Rose,
};

[[nodiscard]] constexpr const char* tint_label(TintPreset tint) noexcept {
  switch (tint) {
    case TintPreset::Original: return "Original";
    case TintPreset::Cyan: return "Cyan";
    case TintPreset::Amber: return "Amber";
    case TintPreset::Rose: return "Rose";
  }
  return "Original";
}

/// Returns packed `R | G<<8 | B<<16 | A<<24` matching `nv.image.tint` (`ColorRgba::to_u32()`).
[[nodiscard]] constexpr std::optional<uint32_t> tint_rgba(TintPreset tint) noexcept {
  auto pack = [](uint8_t r, uint8_t g, uint8_t b, uint8_t a) constexpr -> uint32_t {
    return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
           (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
  };
  switch (tint) {
    case TintPreset::Original: return std::nullopt;
    case TintPreset::Cyan: return pack(56u, 189u, 248u, 255u);
    case TintPreset::Amber: return pack(251u, 191u, 36u, 255u);
    case TintPreset::Rose: return pack(244u, 63u, 94u, 255u);
  }
  return std::nullopt;
}

enum class StageShape : uint8_t {
  Landscape = 0u,
  Square = 1u,
  Portrait = 2u,
  Compact = 3u,
};

inline constexpr std::array<StageShape, 4u> kAllStages = {
    StageShape::Landscape,
    StageShape::Square,
    StageShape::Portrait,
    StageShape::Compact,
};

[[nodiscard]] constexpr const char* stage_label(StageShape stage) noexcept {
  switch (stage) {
    case StageShape::Landscape: return "240x150";
    case StageShape::Square: return "180x180";
    case StageShape::Portrait: return "130x190";
    case StageShape::Compact: return "48x48";
  }
  return "240x150";
}

[[nodiscard]] constexpr std::pair<int, int> stage_size(StageShape stage) noexcept {
  switch (stage) {
    case StageShape::Landscape: return {240, 150};
    case StageShape::Square: return {180, 180};
    case StageShape::Portrait: return {130, 190};
    case StageShape::Compact: return {48, 48};
  }
  return {240, 150};
}

struct ImageShowcaseParams {
  ImagePreset preset = ImagePreset::LandscapeBands;
  uint8_t fit = NV_IMAGE_FIT_COVER;
  uint8_t sampling = NV_IMAGE_SAMPLING_AUTO;
  TintPreset tint = TintPreset::Original;
  StageShape stage = StageShape::Landscape;
  bool rounded = false;
};

[[nodiscard]] inline std::string format_status(const ImageShowcaseParams& p) {
  const auto [nw, nh] = preset_size(p.preset);
  const auto [sw, sh] = stage_size(p.stage);
  return std::string(preset_label(p.preset)) + " (" + std::to_string(nw) + "x" + std::to_string(nh) +
         ")  |  Fit: " + fit_label(p.fit) + "  |  Sampling: " + sampling_label(p.sampling) +
         "  |  Tint: " + tint_label(p.tint) + "  |  Stage: " + std::to_string(sw) + "x" +
         std::to_string(sh) + (p.rounded ? "  |  Radius: 18px" : "  |  Radius: 0px");
}

namespace detail {

[[nodiscard]] inline uint32_t crc32_ieee(std::span<const uint8_t> data) noexcept {
  uint32_t crc = 0xFFFF'FFFFu;
  for (const uint8_t byte : data) {
    crc ^= byte;
    for (int bit = 0; bit < 8; ++bit) {
      crc = (crc & 1u) != 0u ? (crc >> 1u) ^ 0xEDB8'8320u : (crc >> 1u);
    }
  }
  return ~crc;
}

inline void push_be32(std::vector<uint8_t>& out, uint32_t v) {
  out.push_back(static_cast<uint8_t>((v >> 24u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 16u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 8u) & 0xFFu));
  out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

inline void push_png_chunk(std::vector<uint8_t>& out, const char type[4], std::span<const uint8_t> body) {
  push_be32(out, static_cast<uint32_t>(body.size()));
  const size_t crc_start = out.size();
  out.insert(out.end(), type, type + 4);
  out.insert(out.end(), body.begin(), body.end());
  const uint32_t crc = crc32_ieee(std::span<const uint8_t>(out).subspan(crc_start));
  push_be32(out, crc);
}

[[nodiscard]] inline std::string base64_encode(std::span<const uint8_t> in) {
  static constexpr char kAlpha[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  std::string out;
  out.reserve(((in.size() + 2u) / 3u) * 4u);
  for (size_t i = 0u; i < in.size(); i += 3u) {
    const uint32_t b0 = in[i];
    const bool has1 = (i + 1u) < in.size();
    const bool has2 = (i + 2u) < in.size();
    const uint32_t b1 = has1 ? in[i + 1u] : 0u;
    const uint32_t b2 = has2 ? in[i + 2u] : 0u;
    const uint32_t triple = (b0 << 16u) | (b1 << 8u) | b2;
    out.push_back(kAlpha[(triple >> 18u) & 0x3Fu]);
    out.push_back(kAlpha[(triple >> 12u) & 0x3Fu]);
    out.push_back(has1 ? kAlpha[(triple >> 6u) & 0x3Fu] : '=');
    out.push_back(has2 ? kAlpha[triple & 0x3Fu] : '=');
  }
  return out;
}

}  // namespace detail

/// Deterministic straight RGBA8 pixel buffers matching `packages/modules/image/example/src/state.rs`.
[[nodiscard]] inline std::vector<uint8_t> generate_preset_rgba(ImagePreset preset) {
  const auto [w, h] = preset_size(preset);
  std::vector<uint8_t> rgba(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u, 0u);
  auto put = [&](uint32_t x, uint32_t y, std::array<uint8_t, 4u> px) {
    const size_t idx = (static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)) * 4u;
    rgba[idx + 0u] = px[0];
    rgba[idx + 1u] = px[1];
    rgba[idx + 2u] = px[2];
    rgba[idx + 3u] = px[3];
  };

  switch (preset) {
    case ImagePreset::LandscapeBands:
      for (uint32_t y = 0u; y < h; ++y) {
        for (uint32_t x = 0u; x < w; ++x) {
          if (x < 8u) {
            put(x, y, {249u, 115u, 22u, 255u});
          } else if (x >= w - 8u) {
            put(x, y, {168u, 85u, 247u, 255u});
          } else if (y == h / 2u || x == w / 2u) {
            put(x, y, {248u, 250u, 252u, 255u});
          } else if (y < h / 2u && x < w / 2u) {
            put(x, y, {16u, 185u, 129u, 255u});
          } else if (y < h / 2u) {
            put(x, y, {56u, 189u, 248u, 255u});
          } else if (x < w / 2u) {
            put(x, y, {251u, 191u, 36u, 255u});
          } else {
            put(x, y, {244u, 63u, 94u, 255u});
          }
        }
      }
      break;
    case ImagePreset::PortraitBars:
      for (uint32_t y = 0u; y < h; ++y) {
        for (uint32_t x = 0u; x < w; ++x) {
          if (y < 8u) {
            put(x, y, {250u, 204u, 21u, 255u});
          } else if (y >= h - 8u) {
            put(x, y, {236u, 72u, 153u, 255u});
          } else {
            const uint32_t band = (x * 4u) / w;
            if (band == 0u) put(x, y, {34u, 211u, 238u, 255u});
            else if (band == 1u) put(x, y, {99u, 102u, 241u, 255u});
            else if (band == 2u) put(x, y, {52u, 211u, 153u, 255u});
            else put(x, y, {251u, 146u, 60u, 255u});
          }
        }
      }
      break;
    case ImagePreset::PixelSprite: {
      static constexpr std::array<std::array<uint8_t, 8u>, 8u> kGrid = {{
          {0u, 0u, 1u, 1u, 1u, 1u, 0u, 0u},
          {0u, 1u, 2u, 2u, 3u, 3u, 1u, 0u},
          {1u, 2u, 4u, 2u, 3u, 4u, 3u, 1u},
          {1u, 2u, 2u, 4u, 4u, 3u, 3u, 1u},
          {1u, 3u, 3u, 4u, 4u, 2u, 2u, 1u},
          {1u, 3u, 4u, 3u, 2u, 4u, 2u, 1u},
          {0u, 1u, 3u, 3u, 2u, 2u, 1u, 0u},
          {0u, 0u, 1u, 1u, 1u, 1u, 0u, 0u},
      }};
      for (uint32_t y = 0u; y < 8u; ++y) {
        for (uint32_t x = 0u; x < 8u; ++x) {
          switch (kGrid[y][x]) {
            case 1u: put(x, y, {30u, 41u, 59u, 255u}); break;
            case 2u: put(x, y, {56u, 189u, 248u, 255u}); break;
            case 3u: put(x, y, {244u, 63u, 94u, 255u}); break;
            case 4u: put(x, y, {250u, 204u, 21u, 255u}); break;
            default: put(x, y, {248u, 250u, 252u, 255u}); break;
          }
        }
      }
      break;
    }
    case ImagePreset::AlphaBadge: {
      const int half = static_cast<int>(w / 2u);
      for (uint32_t y = 0u; y < h; ++y) {
        for (uint32_t x = 0u; x < w; ++x) {
          const int dist = std::abs(static_cast<int>(x) - half) + std::abs(static_cast<int>(y) - half);
          if (dist <= 6) put(x, y, {248u, 250u, 252u, 255u});
          else if (dist <= 12) put(x, y, {226u, 232u, 240u, 255u});
          else if (dist <= 14) put(x, y, {148u, 163u, 184u, 220u});
          else put(x, y, {0u, 0u, 0u, 0u});
        }
      }
      break;
    }
  }
  return rgba;
}

/// Encodes straight RGBA8 into a valid RFC-2083 PNG using stored zlib blocks (zero external deps).
[[nodiscard]] inline std::vector<uint8_t> encode_rgba_png(uint32_t width, uint32_t height,
                                                          std::span<const uint8_t> rgba) {
  if (width == 0u || height == 0u || rgba.size() != static_cast<size_t>(width) * height * 4u) {
    return {};
  }
  const size_t row_bytes = static_cast<size_t>(width) * 4u;
  std::vector<uint8_t> raw;
  raw.reserve(static_cast<size_t>(height) * (row_bytes + 1u));
  for (uint32_t y = 0u; y < height; ++y) {
    raw.push_back(0u);  // filter type 0 (None)
    const size_t off = static_cast<size_t>(y) * row_bytes;
    raw.insert(raw.end(), rgba.begin() + static_cast<std::ptrdiff_t>(off),
               rgba.begin() + static_cast<std::ptrdiff_t>(off + row_bytes));
  }

  // RFC 1950 zlib header (CM=8, CINFO=7, FCHECK valid -> 0x78 0x01) + stored deflate blocks + Adler-32.
  std::vector<uint8_t> zlib;
  zlib.reserve(raw.size() + 32u);
  zlib.push_back(0x78u);
  zlib.push_back(0x01u);
  size_t pos = 0u;
  while (pos < raw.size()) {
    const size_t chunk = std::min<size_t>(65535u, raw.size() - pos);
    const bool final_block = (pos + chunk) >= raw.size();
    zlib.push_back(final_block ? 0x01u : 0x00u);
    const uint16_t len = static_cast<uint16_t>(chunk);
    const uint16_t nlen = static_cast<uint16_t>(~len);
    zlib.push_back(static_cast<uint8_t>(len & 0xFFu));
    zlib.push_back(static_cast<uint8_t>((len >> 8u) & 0xFFu));
    zlib.push_back(static_cast<uint8_t>(nlen & 0xFFu));
    zlib.push_back(static_cast<uint8_t>((nlen >> 8u) & 0xFFu));
    zlib.insert(zlib.end(), raw.begin() + static_cast<std::ptrdiff_t>(pos),
                raw.begin() + static_cast<std::ptrdiff_t>(pos + chunk));
    pos += chunk;
  }
  uint32_t s1 = 1u;
  uint32_t s2 = 0u;
  for (const uint8_t b : raw) {
    s1 = (s1 + b) % 65521u;
    s2 = (s2 + s1) % 65521u;
  }
  detail::push_be32(zlib, (s2 << 16u) | s1);

  std::vector<uint8_t> png = {0x89u, 'P', 'N', 'G', '\r', '\n', 0x1Au, '\n'};
  std::vector<uint8_t> ihdr;
  ihdr.reserve(13u);
  detail::push_be32(ihdr, width);
  detail::push_be32(ihdr, height);
  ihdr.push_back(8u);  // bit depth
  ihdr.push_back(6u);  // color type: RGBA
  ihdr.push_back(0u);  // compression
  ihdr.push_back(0u);  // filter
  ihdr.push_back(0u);  // interlace
  detail::push_png_chunk(png, "IHDR", ihdr);
  detail::push_png_chunk(png, "IDAT", zlib);
  detail::push_png_chunk(png, "IEND", {});
  return png;
}

struct PresetAsset {
  uint32_t width = 0u;
  uint32_t height = 0u;
  std::vector<uint8_t> png_bytes;
  std::string data_uri;
};

[[nodiscard]] inline const PresetAsset& preset_asset(ImagePreset preset) {
  static const std::array<PresetAsset, 4u> kAssets = []() {
    std::array<PresetAsset, 4u> out;
    for (size_t i = 0u; i < kAllPresets.size(); ++i) {
      const ImagePreset p = kAllPresets[i];
      const auto [w, h] = preset_size(p);
      const std::vector<uint8_t> rgba = generate_preset_rgba(p);
      out[i].width = w;
      out[i].height = h;
      out[i].png_bytes = encode_rgba_png(w, h, rgba);
      out[i].data_uri = "data:image/png;base64," + detail::base64_encode(out[i].png_bytes);
    }
    return out;
  }();
  return kAssets[static_cast<size_t>(preset)];
}

/// Shared pixel self-test invoked by both the Qt 6 and GTK4 showcases.
/// `rasterize(params, width, height)` renders `params` over `kStageBgRgb` into tight straight RGBA8.
template <class RasterizeFn>
[[nodiscard]] inline bool run_shared_pixel_self_test(RasterizeFn&& rasterize) {
  namespace test = nv::host::testing;

  // 1. All 4 presets encode valid PNGs and render non-blank, pairwise-distinct frames.
  std::array<std::vector<uint8_t>, 4u> preset_frames;
  constexpr int kW = 180;
  constexpr int kH = 180;
  constexpr size_t kExpected = static_cast<size_t>(kW) * static_cast<size_t>(kH) * 4u;
  for (size_t i = 0u; i < kAllPresets.size(); ++i) {
    const ImagePreset p = kAllPresets[i];
    const PresetAsset& asset = preset_asset(p);
    if (asset.png_bytes.size() < 32u || !nv::image::extract_base64_data_uri(asset.data_uri)) {
      std::cerr << "FAIL: invalid PNG / data URI for preset " << preset_label(p) << "\n";
      return false;
    }
    ImageShowcaseParams params{};
    params.preset = p;
    params.fit = NV_IMAGE_FIT_CONTAIN;
    params.stage = StageShape::Square;
    preset_frames[i] = rasterize(params, kW, kH);
    if (!test::verify_non_blank(preset_label(p), preset_frames[i], kExpected)) return false;
  }
  for (size_t i = 0u; i < preset_frames.size(); ++i) {
    for (size_t j = i + 1u; j < preset_frames.size(); ++j) {
      if (!test::verify_distinct("preset pair", preset_frames[i], preset_frames[j], 64u)) return false;
    }
  }

  // 2. All 5 ImageFit modes produce distinct layouts on LandscapeBands (64x32):
  //    Square 180x180 separates Cover, Contain, Fill, and None; Compact 48x48 separates None vs ScaleDown.
  ImageShowcaseParams base{};
  base.preset = ImagePreset::LandscapeBands;
  base.stage = StageShape::Square;
  base.fit = NV_IMAGE_FIT_COVER;
  const std::vector<uint8_t> cover_px = rasterize(base, kW, kH);
  base.fit = NV_IMAGE_FIT_CONTAIN;
  const std::vector<uint8_t> contain_px = rasterize(base, kW, kH);
  base.fit = NV_IMAGE_FIT_FILL;
  const std::vector<uint8_t> fill_px = rasterize(base, kW, kH);
  base.fit = NV_IMAGE_FIT_NONE;
  const std::vector<uint8_t> none_px = rasterize(base, kW, kH);
  if (!test::verify_distinct("Cover vs Contain", cover_px, contain_px, 500u) ||
      !test::verify_distinct("Contain vs Fill", contain_px, fill_px, 500u) ||
      !test::verify_distinct("Cover vs Fill", cover_px, fill_px, 500u) ||
      !test::verify_distinct("Contain vs None", contain_px, none_px, 500u)) {
    return false;
  }

  // Contain must leave dark stage letterbox at top center (90, 6); Cover & Fill must cover it.
  const auto contain_top = test::sample_rgb(contain_px, kW, kH, 90, 6);
  const auto cover_top = test::sample_rgb(cover_px, kW, kH, 90, 6);
  if (contain_top != kStageBgRgb || cover_top == kStageBgRgb) {
    std::cerr << "FAIL: expected Contain letterbox vs Cover fill at (90, 6)\n";
    return false;
  }

  // Compact 48x48: LandscapeBands (64x32) must diverge between None (32px tall) and ScaleDown (24px tall).
  ImageShowcaseParams compact{};
  compact.preset = ImagePreset::LandscapeBands;
  compact.stage = StageShape::Compact;
  compact.fit = NV_IMAGE_FIT_NONE;
  const std::vector<uint8_t> compact_none = rasterize(compact, 48, 48);
  compact.fit = NV_IMAGE_FIT_SCALE_DOWN;
  const std::vector<uint8_t> compact_sd = rasterize(compact, 48, 48);
  if (!test::verify_distinct("Compact None vs ScaleDown", compact_none, compact_sd, 128u)) return false;

  // 3. PixelSprite (8x8): Nearest vs Linear sampling diverge cleanly when upscaled to 180x180.
  ImageShowcaseParams sprite{};
  sprite.preset = ImagePreset::PixelSprite;
  sprite.fit = NV_IMAGE_FIT_FILL;
  sprite.sampling = NV_IMAGE_SAMPLING_NEAREST;
  const std::vector<uint8_t> nearest_px = rasterize(sprite, kW, kH);
  sprite.sampling = NV_IMAGE_SAMPLING_LINEAR;
  const std::vector<uint8_t> linear_px = rasterize(sprite, kW, kH);
  if (!test::verify_distinct("PixelSprite Nearest vs Linear", nearest_px, linear_px, 100u)) return false;

  // 4. AlphaBadge (32x32): transparent corner keeps dark backdrop; tints recolor center only.
  ImageShowcaseParams alpha{};
  alpha.preset = ImagePreset::AlphaBadge;
  alpha.fit = NV_IMAGE_FIT_CONTAIN;
  alpha.tint = TintPreset::Original;
  const std::vector<uint8_t> alpha_orig = rasterize(alpha, kW, kH);
  alpha.tint = TintPreset::Cyan;
  const std::vector<uint8_t> alpha_cyan = rasterize(alpha, kW, kH);
  alpha.tint = TintPreset::Rose;
  const std::vector<uint8_t> alpha_rose = rasterize(alpha, kW, kH);
  if (!test::verify_distinct("AlphaBadge Original vs Cyan", alpha_orig, alpha_cyan, 200u) ||
      !test::verify_distinct("AlphaBadge Cyan vs Rose", alpha_cyan, alpha_rose, 200u)) {
    return false;
  }
  if (test::sample_rgb(alpha_cyan, kW, kH, 4, 4) != kStageBgRgb ||
      test::sample_rgb(alpha_rose, kW, kH, 4, 4) != kStageBgRgb) {
    std::cerr << "FAIL: AlphaBadge tint bled into transparent corner\n";
    return false;
  }
  const auto center_cyan = test::sample_rgb(alpha_cyan, kW, kH, 90, 90);
  const auto center_rose = test::sample_rgb(alpha_rose, kW, kH, 90, 90);
  if (center_cyan[2] <= center_cyan[0] || center_rose[0] <= center_rose[2]) {
    std::cerr << "FAIL: AlphaBadge center tint hues incorrect\n";
    return false;
  }

  // 5. Rounded corner clip (0px vs 18px) clips corner pixels back to dark stage backdrop.
  ImageShowcaseParams round_p{};
  round_p.preset = ImagePreset::LandscapeBands;
  round_p.fit = NV_IMAGE_FIT_FILL;
  round_p.rounded = false;
  const std::vector<uint8_t> sharp_px = rasterize(round_p, kW, kH);
  round_p.rounded = true;
  const std::vector<uint8_t> rounded_px = rasterize(round_p, kW, kH);
  if (!test::verify_distinct("Sharp vs Rounded clip", sharp_px, rounded_px, 40u)) return false;
  if (test::sample_rgb(rounded_px, kW, kH, 1, 1) != kStageBgRgb ||
      test::sample_rgb(sharp_px, kW, kH, 1, 1) == kStageBgRgb) {
    std::cerr << "FAIL: Rounded 18px clip did not mask corner pixel (1,1)\n";
    return false;
  }

  return true;
}

}  // namespace nv::image::showcase
