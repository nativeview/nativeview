// Shared C++20 scene encoder and pixel verification helpers for the Qt 6 and GTK4 `nv.canvas` showcases.
#pragma once

#include <nv/canvas/draw_list.hpp>
#include <nv/canvas/draw_list_encoder.hpp>
#include <nv/canvas/testing/parity_96x96.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <span>
#include <string>
#include <vector>

namespace nv::canvas::showcase {

inline constexpr float kCanvasWidth = 640.0f;
inline constexpr float kCanvasHeight = 280.0f;

enum class CanvasScene : uint8_t {
  Primitives = 0,
  Telemetry = 1,
  ClipStack = 2,
  Parity96 = 3,
};

inline constexpr std::array<CanvasScene, 4> kAllScenes = {
    CanvasScene::Primitives,
    CanvasScene::Telemetry,
    CanvasScene::ClipStack,
    CanvasScene::Parity96,
};

inline constexpr const char* scene_label(CanvasScene scene) noexcept {
  switch (scene) {
    case CanvasScene::Primitives: return "Primitives";
    case CanvasScene::Telemetry: return "Telemetry";
    case CanvasScene::ClipStack: return "Clip Stack";
    case CanvasScene::Parity96: return "Parity 96x96";
  }
  return "Primitives";
}

enum class ShowcasePalette : uint8_t {
  Ocean = 0,
  Sunset = 1,
  Forest = 2,
};

inline constexpr std::array<ShowcasePalette, 3> kAllPalettes = {
    ShowcasePalette::Ocean,
    ShowcasePalette::Sunset,
    ShowcasePalette::Forest,
};

inline constexpr const char* palette_label(ShowcasePalette palette) noexcept {
  switch (palette) {
    case ShowcasePalette::Ocean: return "Ocean";
    case ShowcasePalette::Sunset: return "Sunset";
    case ShowcasePalette::Forest: return "Forest";
  }
  return "Ocean";
}

struct PaletteColors {
  DrawColorRgba backdrop;
  DrawColorRgba surface;
  DrawColorRgba grid;
  DrawColorRgba primary;
  DrawColorRgba secondary;
  DrawColorRgba accent;
  DrawColorRgba wash;
};

inline constexpr PaletteColors palette_colors(ShowcasePalette palette) noexcept {
  switch (palette) {
    case ShowcasePalette::Ocean:
      return PaletteColors{
          DrawColorRgba::rgb(13, 21, 36),
          DrawColorRgba::rgb(22, 34, 56),
          DrawColorRgba::rgba(148, 163, 184, 56),
          DrawColorRgba::rgb(56, 189, 248),
          DrawColorRgba::rgb(99, 102, 241),
          DrawColorRgba::rgb(250, 204, 21),
          DrawColorRgba::rgba(56, 189, 248, 76),
      };
    case ShowcasePalette::Sunset:
      return PaletteColors{
          DrawColorRgba::rgb(28, 15, 29),
          DrawColorRgba::rgb(49, 23, 46),
          DrawColorRgba::rgba(251, 146, 60, 56),
          DrawColorRgba::rgb(249, 115, 22),
          DrawColorRgba::rgb(236, 72, 153),
          DrawColorRgba::rgb(253, 224, 71),
          DrawColorRgba::rgba(236, 72, 153, 84),
      };
    case ShowcasePalette::Forest:
      return PaletteColors{
          DrawColorRgba::rgb(11, 27, 23),
          DrawColorRgba::rgb(19, 46, 38),
          DrawColorRgba::rgba(110, 231, 183, 52),
          DrawColorRgba::rgb(16, 185, 129),
          DrawColorRgba::rgb(45, 212, 191),
          DrawColorRgba::rgb(163, 230, 53),
          DrawColorRgba::rgba(16, 185, 129, 78),
      };
  }
  return palette_colors(ShowcasePalette::Ocean);
}

struct SceneParams {
  CanvasScene scene = CanvasScene::Primitives;
  ShowcasePalette palette = ShowcasePalette::Ocean;
  bool clip_enabled = false;
  uint16_t zoom_percent = 100u;
  uint32_t phase_step = 0u;

  static constexpr uint16_t next_zoom(uint16_t current) noexcept {
    if (current == 75u) return 100u;
    if (current == 100u) return 125u;
    return 75u;
  }

  constexpr float zoom_scale() const noexcept { return static_cast<float>(zoom_percent) / 100.0f; }
};

struct EncodedScene {
  std::vector<uint8_t> bytes;
  uint32_t op_count = 0u;
};

namespace detail {

inline DrawPoint scaled_xy(float x, float y, float width, float height, float zoom) noexcept {
  const float cx = width * 0.5f;
  const float cy = height * 0.5f;
  return DrawPoint{cx + (x - cx) * zoom, cy + (y - cy) * zoom};
}

inline void paint_grid(DrawListEncoder& enc, float width, float height, DrawColorRgba color) {
  constexpr float kStep = 40.0f;
  for (float x = kStep; x < width; x += kStep) {
    enc.stroke_line(x, 8.0f, x, height - 8.0f, 1.0f, color);
  }
  for (float y = kStep; y < height; y += kStep) {
    enc.stroke_line(8.0f, y, width - 8.0f, y, 1.0f, color);
  }
}

inline void paint_primitives_scene(DrawListEncoder& enc, float width, float height, const PaletteColors& c,
                                   const SceneParams& params) {
  const float zoom = params.zoom_scale();
  const float shift = static_cast<float>(params.phase_step % 8u) * 10.0f;

  enc.clear(c.backdrop);
  paint_grid(enc, width, height, c.grid);

  if (params.clip_enabled) {
    const float inset_x = width * 0.14f;
    const float inset_y = height * 0.14f;
    enc.clip_rect(inset_x, inset_y, width - inset_x * 2.0f, height - inset_y * 2.0f);
  }

  const DrawPoint r = scaled_xy(36.0f, 34.0f, width, height, zoom);
  enc.fill_rect(r.x, r.y, 130.0f * zoom, 78.0f * zoom, c.surface);
  enc.fill_rect(r.x + 20.0f * zoom, r.y + 18.0f * zoom, 130.0f * zoom, 56.0f * zoom, c.wash);

  const DrawPoint card = scaled_xy(210.0f, 30.0f, width, height, zoom);
  enc.fill_rounded_rect(card.x, card.y, 190.0f * zoom, 104.0f * zoom, 14.0f * zoom, c.secondary);
  enc.fill_rounded_rect(card.x + 14.0f * zoom, card.y + 16.0f * zoom, (96.0f + shift * 0.6f) * zoom, 24.0f * zoom,
                        8.0f * zoom, c.accent);

  const DrawPoint center = scaled_xy(510.0f, 96.0f, width, height, zoom);
  enc.fill_circle(center.x, center.y, (46.0f + std::fmod(shift, 20.0f) * 0.4f) * zoom, c.wash);
  enc.fill_circle(center.x, center.y, 30.0f * zoom, c.primary);
  enc.fill_circle(center.x + 12.0f * zoom, center.y - 10.0f * zoom, 10.0f * zoom, c.accent);

  std::array<DrawPoint, 8> wave{};
  for (size_t idx = 0u; idx < wave.size(); ++idx) {
    const float t = static_cast<float>(idx);
    const float phase = (t * 0.85f) + static_cast<float>(params.phase_step) * 0.65f;
    wave[idx] = scaled_xy(42.0f + t * 78.0f, 205.0f + std::sin(phase) * 34.0f, width, height, zoom);
  }
  enc.stroke_polyline(wave, 3.0f * zoom, c.primary);
  for (const DrawPoint& pt : wave) {
    const DrawPoint single[] = {pt};
    enc.stroke_polyline(single, 7.0f * zoom, c.accent);
  }

  const DrawPoint l0 = scaled_xy(36.0f, 250.0f, width, height, zoom);
  const DrawPoint l1 = scaled_xy(604.0f, 250.0f, width, height, zoom);
  enc.stroke_line(l0.x, l0.y, l1.x, l1.y, 2.0f * zoom, c.secondary);

  if (params.clip_enabled) {
    enc.restore_clip();
    enc.fill_rect(12.0f, 12.0f, 16.0f, 16.0f, c.accent);
  }
}

inline void paint_telemetry_scene(DrawListEncoder& enc, float width, float height, const PaletteColors& c,
                                  const SceneParams& params) {
  std::array<float, 24> samples{};
  const float zoom = params.zoom_scale();
  for (size_t i = 0u; i < samples.size(); ++i) {
    const float t = (static_cast<float>(i) + static_cast<float>(params.phase_step)) * 0.45f;
    samples[i] = 50.0f + std::sin(t) * 28.0f * zoom + std::cos(t * 0.37f) * 14.0f;
  }

  enc.sparkline(samples, width, height, c.primary, c.backdrop);

  if (params.clip_enabled) {
    enc.clip_rect(width * 0.2f, 24.0f, width * 0.6f, std::max(height - 48.0f, 16.0f));
  }
  for (int band = 0; band < 4; ++band) {
    const float bx = 64.0f + static_cast<float>(band) * 140.0f + static_cast<float>(params.phase_step % 5u) * 8.0f;
    const float by = 52.0f + static_cast<float>(band) * 44.0f;
    enc.fill_circle(bx, by, 7.0f * zoom, c.accent);
  }
  if (params.clip_enabled) {
    enc.restore_clip();
  }
}

inline void paint_clip_stack_scene(DrawListEncoder& enc, float width, float height, const PaletteColors& c,
                                   const SceneParams& params) {
  const float zoom = params.zoom_scale();
  const float offset = static_cast<float>(params.phase_step % 6u) * 12.0f;

  enc.clear(c.backdrop);

  const float pad1 = std::clamp(24.0f / zoom, 10.0f, 60.0f);
  enc.clip_rect(pad1, pad1, std::max(width - pad1 * 2.0f, 16.0f), std::max(height - pad1 * 2.0f, 16.0f));
  enc.fill_rect(0.0f, 0.0f, width, height, c.surface);

  for (int i = 0; i < 14; ++i) {
    const float x = -40.0f + static_cast<float>(i) * 52.0f + offset;
    enc.stroke_line(x, 0.0f, x + 120.0f, height, 2.0f, c.grid);
  }

  const float extra = params.clip_enabled ? 46.0f : 22.0f;
  const float pad2 = pad1 + extra;
  enc.clip_rect(pad2, pad2, std::max(width - pad2 * 2.0f, 24.0f), std::max(height - pad2 * 2.0f, 24.0f));
  enc.fill_rounded_rect(0.0f, 0.0f, width, height, 20.0f, c.wash);
  enc.fill_circle(width * 0.5f, height * 0.5f, 96.0f * zoom, c.primary);
  enc.fill_circle(width * 0.5f + (offset - 24.0f), height * 0.5f, 46.0f * zoom, c.secondary);
  enc.restore_clip();

  enc.fill_rounded_rect(pad1 + 10.0f, pad1 + 10.0f, 56.0f, 22.0f, 6.0f, c.accent);
  enc.restore_clip();

  enc.fill_rect(4.0f, 4.0f, 12.0f, 12.0f, c.primary);
  enc.fill_rect(width - 16.0f, height - 16.0f, 12.0f, 12.0f, c.accent);
}

inline void paint_parity_scene(DrawListEncoder& enc, float width, float height, const PaletteColors& c,
                               const SceneParams& params) {
  testing::append_canonical_parity_96x96(enc);

  constexpr float kX0 = 112.0f;
  const float panel_w = std::max(width - kX0 - 16.0f, 60.0f);
  const float panel_h = std::max(height - 32.0f, 40.0f);
  if (params.clip_enabled) {
    enc.clip_rect(kX0, 16.0f, panel_w, panel_h);
  }
  enc.fill_rounded_rect(kX0, 16.0f, panel_w, panel_h, 12.0f, c.surface);
  constexpr int kBarCount = 6;
  const float zoom = params.zoom_scale();
  const float max_bar_h = std::max(height - 64.0f, 20.0f);
  for (int i = 0; i < kBarCount; ++i) {
    const float bx = kX0 + 20.0f + static_cast<float>(i) * ((panel_w - 40.0f) / static_cast<float>(kBarCount));
    const float phase_h = 36.0f + static_cast<float>((static_cast<uint32_t>(i) + params.phase_step) % 6u) * 26.0f;
    const float bh = std::clamp(phase_h * zoom, 18.0f, max_bar_h);
    const float by = height - 28.0f - bh;
    const DrawColorRgba col = (i % 2 == 0) ? c.primary : c.secondary;
    enc.fill_rounded_rect(bx, by, 34.0f, bh, 6.0f, col);
  }
  if (params.clip_enabled) {
    enc.restore_clip();
  }
}

}  // namespace detail

inline EncodedScene build_showcase_draw_list(float width, float height, const SceneParams& params) {
  const float w = (std::isfinite(width) && width > 1.0f) ? width : kCanvasWidth;
  const float h = (std::isfinite(height) && height > 1.0f) ? height : kCanvasHeight;
  const PaletteColors colors = palette_colors(params.palette);

  DrawListEncoder enc(512u);
  switch (params.scene) {
    case CanvasScene::Primitives:
      detail::paint_primitives_scene(enc, w, h, colors, params);
      break;
    case CanvasScene::Telemetry:
      detail::paint_telemetry_scene(enc, w, h, colors, params);
      break;
    case CanvasScene::ClipStack:
      detail::paint_clip_stack_scene(enc, w, h, colors, params);
      break;
    case CanvasScene::Parity96:
      detail::paint_parity_scene(enc, w, h, colors, params);
      break;
  }
  const uint32_t ops = enc.op_count();
  return EncodedScene{enc.finish(), ops};
}

inline std::string format_status(const SceneParams& params, const EncodedScene& encoded) {
  return std::string("Scene: ") + scene_label(params.scene) +
         " | Palette: " + palette_label(params.palette) +
         " | Zoom: " + std::to_string(params.zoom_percent) + "%" +
         " | Clip: " + (params.clip_enabled ? "ON" : "OFF") +
         " | Phase: " + std::to_string(params.phase_step) +
         " | " + std::to_string(encoded.op_count) + " ops, " +
         std::to_string(encoded.bytes.size()) + " bytes";
}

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

}  // namespace nv::canvas::showcase
