// Shared C++20 scenes, tint/zoom/fit controls, and status formatter for Qt 6 and GTK4 `nv.svg` showcases.
#pragma once

#include "encoder.hpp"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <string>

namespace nv::svg::showcase {

inline constexpr float kStageWidth = 640.0f;
inline constexpr float kStageHeight = 280.0f;
inline constexpr float kBaseViewBoxW = 320.0f;
inline constexpr float kBaseViewBoxH = 140.0f;

/// Distinct inherited text color simulating ancestor `Typography::color` for `ShowcaseTint::Inherited`.
inline constexpr uint32_t kInheritedTextColorRgba = SvgColor::rgb(250, 204, 21).to_u32();

enum class SvgScene : uint8_t {
  IconsTint = 0,
  BezierFillRules = 1,
  TransformsClip = 2,
  RtlMirroring = 3,
};

inline constexpr std::array<SvgScene, 4> kAllScenes = {
    SvgScene::IconsTint,
    SvgScene::BezierFillRules,
    SvgScene::TransformsClip,
    SvgScene::RtlMirroring,
};

inline constexpr const char* scene_label(SvgScene scene) noexcept {
  switch (scene) {
    case SvgScene::IconsTint: return "Icons & Tint";
    case SvgScene::BezierFillRules: return "Bezier & FillRules";
    case SvgScene::TransformsClip: return "Transforms & Clip";
    case SvgScene::RtlMirroring: return "RTL Mirroring";
  }
  return "Icons & Tint";
}

enum class ShowcaseTint : uint8_t {
  Ocean = 0,
  Sunset = 1,
  Forest = 2,
  Inherited = 3,
};

inline constexpr std::array<ShowcaseTint, 4> kAllTints = {
    ShowcaseTint::Ocean,
    ShowcaseTint::Sunset,
    ShowcaseTint::Forest,
    ShowcaseTint::Inherited,
};

inline constexpr const char* tint_label(ShowcaseTint tint) noexcept {
  switch (tint) {
    case ShowcaseTint::Ocean: return "Ocean";
    case ShowcaseTint::Sunset: return "Sunset";
    case ShowcaseTint::Forest: return "Forest";
    case ShowcaseTint::Inherited: return "Inherited";
  }
  return "Ocean";
}

/// Resolves the effective RGBA tint passed to `paint_svg` / `render_svg_to_cairo`.
inline constexpr std::optional<uint32_t> effective_tint(ShowcaseTint tint) noexcept {
  switch (tint) {
    case ShowcaseTint::Ocean: return SvgColor::rgb(56, 189, 248).to_u32();
    case ShowcaseTint::Sunset: return SvgColor::rgb(249, 115, 22).to_u32();
    case ShowcaseTint::Forest: return SvgColor::rgb(16, 185, 129).to_u32();
    case ShowcaseTint::Inherited: return kInheritedTextColorRgba;
  }
  return std::nullopt;
}

enum class FitMode : uint8_t {
  Wide = 0,
  Square = 1,
  Letterbox = 2,
};

inline constexpr const char* fit_label(FitMode fit) noexcept {
  switch (fit) {
    case FitMode::Wide: return "Wide";
    case FitMode::Square: return "Square";
    case FitMode::Letterbox: return "Letterbox";
  }
  return "Wide";
}

inline constexpr FitMode next_fit(FitMode fit) noexcept {
  switch (fit) {
    case FitMode::Wide: return FitMode::Square;
    case FitMode::Square: return FitMode::Letterbox;
    case FitMode::Letterbox: return FitMode::Wide;
  }
  return FitMode::Wide;
}

struct RectF {
  float x = 0.0f;
  float y = 0.0f;
  float w = 0.0f;
  float h = 0.0f;
};

inline RectF compute_fit_rect(float stage_w, float stage_h, FitMode fit) noexcept {
  const float w = (std::isfinite(stage_w) && stage_w > 1.0f) ? stage_w : kStageWidth;
  const float h = (std::isfinite(stage_h) && stage_h > 1.0f) ? stage_h : kStageHeight;
  const float pad = std::min(12.0f, std::min(w, h) * 0.25f);
  const float avail_w = std::max(1.0f, w - pad * 2.0f);
  const float avail_h = std::max(1.0f, h - pad * 2.0f);
  switch (fit) {
    case FitMode::Wide:
      return RectF{pad, pad, avail_w, avail_h};
    case FitMode::Square: {
      const float side = std::min(avail_w, avail_h);
      return RectF{(w - side) * 0.5f, (h - side) * 0.5f, side, side};
    }
    case FitMode::Letterbox: {
      const float target_h = std::min(avail_h, avail_w / 3.0f);
      return RectF{pad, (h - target_h) * 0.5f, avail_w, target_h};
    }
  }
  return RectF{pad, pad, avail_w, avail_h};
}

struct SceneParams {
  SvgScene scene = SvgScene::IconsTint;
  ShowcaseTint tint = ShowcaseTint::Ocean;
  bool rtl_mirror = false;
  uint16_t zoom_percent = 100u;
  FitMode fit = FitMode::Wide;

  static constexpr uint16_t next_zoom(uint16_t current) noexcept {
    if (current == 75u) return 100u;
    if (current == 100u) return 125u;
    return 75u;
  }

  constexpr float zoom_scale() const noexcept { return static_cast<float>(zoom_percent) / 100.0f; }
};

namespace detail {

inline void encode_icons_tint(SvgPictureEncoder& enc) {
  constexpr SvgColor kGold = SvgColor::rgb(250, 204, 21);
  constexpr SvgColor kCoral = SvgColor::rgb(244, 63, 94);
  constexpr SvgColor kSlate = SvgColor::rgb(148, 163, 184);
  constexpr SvgColor kOutline = SvgColor::rgb(15, 23, 42);
  constexpr float kKappa = 0.5522847498f;

  // 1. Tinted shield emblem with translucent currentColor wash + check + fixed gold star.
  enc.move_to(56.0f, 20.0f)
      .line_to(92.0f, 32.0f)
      .line_to(92.0f, 66.0f)
      .cubic_to(92.0f, 94.0f, 74.0f, 110.0f, 56.0f, 118.0f)
      .cubic_to(38.0f, 110.0f, 20.0f, 94.0f, 20.0f, 66.0f)
      .line_to(20.0f, 32.0f)
      .close()
      .paint({.fill_current_color = true,
              .fill_current_alpha = 110u,
              .stroke_current_color = true,
              .stroke_current_alpha = 255u,
              .stroke_width = 3.0f,
              .join = StrokeJoin::Round});

  enc.move_to(38.0f, 66.0f)
      .line_to(51.0f, 80.0f)
      .line_to(76.0f, 50.0f)
      .paint({.stroke_current_color = true,
              .stroke_current_alpha = 255u,
              .stroke_width = 5.5f,
              .cap = StrokeCap::Round,
              .join = StrokeJoin::Round});

  enc.add_regular_star(86.0f, 26.0f, 11.0f, 4.8f, 5u);
  enc.paint({.fill = kGold});

  // 2. Center vector bell icon using cubic quarter-arcs + clapper + fixed coral badge dot.
  const float kr = 26.0f * kKappa;
  enc.move_to(160.0f, 24.0f)
      .cubic_to(160.0f + kr, 24.0f, 186.0f, 50.0f - kr, 186.0f, 50.0f)
      .line_to(186.0f, 78.0f)
      .line_to(196.0f, 92.0f)
      .line_to(124.0f, 92.0f)
      .line_to(134.0f, 78.0f)
      .line_to(134.0f, 50.0f)
      .cubic_to(134.0f, 50.0f - kr, 160.0f - kr, 24.0f, 160.0f, 24.0f)
      .close()
      .paint({.fill_current_color = true,
              .fill_current_alpha = 255u,
              .stroke_current_color = true,
              .stroke_current_alpha = 180u,
              .stroke_width = 2.0f});

  const float kc = 12.0f * kKappa;
  enc.move_to(148.0f, 98.0f)
      .cubic_to(148.0f, 98.0f + kc, 160.0f - kc, 110.0f, 160.0f, 110.0f)
      .cubic_to(160.0f + kc, 110.0f, 172.0f, 98.0f + kc, 172.0f, 98.0f)
      .close()
      .paint({.fill_current_color = true, .fill_current_alpha = 185u});

  enc.add_circle(186.0f, 34.0f, 9.0f);
  enc.paint({.fill = kCoral});

  // 3. Right equalizer sliders mixing fixed slate tracks and currentColor / gold knobs.
  constexpr std::array<std::array<float, 2>, 3> kSliders = {{{38.0f, 244.0f}, {70.0f, 276.0f}, {102.0f, 256.0f}}};
  for (size_t idx = 0u; idx < kSliders.size(); ++idx) {
    const float y = kSliders[idx][0];
    const float knob_x = kSliders[idx][1];
    enc.move_to(224.0f, y).line_to(298.0f, y).paint({.stroke = kSlate, .stroke_width = 4.0f, .cap = StrokeCap::Round});
    enc.add_circle(knob_x, y, 8.5f);
    if (idx == 1u) {
      enc.paint({.fill = kGold, .stroke = kOutline, .stroke_width = 2.0f});
    } else {
      enc.paint({.fill_current_color = true, .fill_current_alpha = 255u, .stroke = kOutline, .stroke_width = 2.0f});
    }
  }
}

inline void encode_bezier_fill_rules(SvgPictureEncoder& enc) {
  constexpr SvgColor kAmber = SvgColor::rgb(251, 191, 36);
  constexpr SvgColor kRose = SvgColor::rgb(244, 63, 94);
  constexpr SvgColor kIndigo = SvgColor::rgb(129, 140, 248);

  enc.add_circle(58.0f, 70.0f, 38.0f);
  enc.add_circle(58.0f, 70.0f, 19.0f);
  enc.paint({.fill_current_color = true,
             .fill_current_alpha = 255u,
             .stroke = kAmber,
             .stroke_width = 2.5f,
             .even_odd = true});

  enc.add_circle(152.0f, 70.0f, 36.0f);
  enc.add_circle(152.0f, 70.0f, 18.0f);
  enc.paint({.fill_current_color = true,
             .fill_current_alpha = 175u,
             .stroke = kIndigo,
             .stroke_width = 2.5f,
             .even_odd = false});

  enc.add_regular_star(152.0f, 70.0f, 24.0f, 10.0f, 6u);
  enc.paint({.fill = kAmber, .even_odd = true});

  enc.move_to(212.0f, 42.0f)
      .cubic_to(234.0f, 8.0f, 268.0f, 76.0f, 298.0f, 34.0f)
      .paint({.stroke_current_color = true,
              .stroke_current_alpha = 255u,
              .stroke_width = 6.0f,
              .cap = StrokeCap::Round,
              .join = StrokeJoin::Round});

  enc.move_to(212.0f, 72.0f)
      .quad_to(255.0f, 34.0f, 298.0f, 72.0f)
      .paint({.stroke = kRose, .stroke_width = 5.5f, .cap = StrokeCap::Butt, .join = StrokeJoin::Miter});

  enc.move_to(214.0f, 114.0f)
      .line_to(238.0f, 92.0f)
      .line_to(260.0f, 116.0f)
      .line_to(286.0f, 92.0f)
      .line_to(302.0f, 110.0f)
      .paint({.stroke = kAmber, .stroke_width = 5.0f, .cap = StrokeCap::Square, .join = StrokeJoin::Bevel});
}

inline void encode_transforms_clip(SvgPictureEncoder& enc) {
  constexpr SvgColor kCyan = SvgColor::rgb(34, 211, 238);
  constexpr SvgColor kViolet = SvgColor::rgb(167, 139, 250);
  constexpr SvgColor kMaskBg = SvgColor::rgba(15, 23, 42, 225);
  constexpr SvgColor kOutline = SvgColor::rgb(15, 23, 42);
  constexpr SvgColor kGold = SvgColor::rgb(250, 204, 21);
  constexpr float kFracPi4 = 0.78539816339744830962f;

  for (int idx = 0; idx < 7; ++idx) {
    const float offset = static_cast<float>(idx) * 44.0f - 20.0f;
    enc.move_to(offset, 130.0f)
        .line_to(offset + 110.0f, 10.0f)
        .paint({.stroke_current_color = true, .stroke_current_alpha = 95u, .stroke_width = 3.0f, .cap = StrokeCap::Butt});
  }

  constexpr float kCx = 160.0f;
  constexpr float kCy = 70.0f;
  struct DiamondSpec {
    float angle;
    float rx;
    float ry;
    bool current_color;
    uint8_t current_alpha;
    SvgColor fixed;
  };
  constexpr std::array<DiamondSpec, 4> kDiamonds = {{
      {0.0f, 58.0f, 22.0f, true, 255u, {}},
      {kFracPi4, 54.0f, 18.0f, false, 255u, kViolet},
      {kFracPi4 * 2.0f, 58.0f, 22.0f, false, 255u, kCyan},
      {kFracPi4 * 3.0f, 54.0f, 18.0f, true, 165u, {}},
  }};
  for (const DiamondSpec& d : kDiamonds) {
    const float s = std::sin(d.angle);
    const float c = std::cos(d.angle);
    const std::array<std::array<float, 2>, 4> raw = {{{d.rx, 0.0f}, {0.0f, d.ry}, {-d.rx, 0.0f}, {0.0f, -d.ry}}};
    std::array<std::array<float, 2>, 4> rot{};
    for (size_t i = 0u; i < 4u; ++i) {
      rot[i] = {kCx + raw[i][0] * c - raw[i][1] * s, kCy + raw[i][0] * s + raw[i][1] * c};
    }
    enc.add_polygon(rot);
    if (d.current_color) {
      enc.paint({.fill_current_color = true,
                 .fill_current_alpha = d.current_alpha,
                 .stroke = kOutline,
                 .stroke_width = 1.5f,
                 .join = StrokeJoin::Miter});
    } else {
      enc.paint({.fill = d.fixed, .stroke = kOutline, .stroke_width = 1.5f, .join = StrokeJoin::Miter});
    }
  }

  enc.add_rect(12.0f, 10.0f, 296.0f, 120.0f);
  enc.add_circle(kCx, kCy, 52.0f);
  enc.paint({.fill = kMaskBg,
             .stroke_current_color = true,
             .stroke_current_alpha = 255u,
             .stroke_width = 2.5f,
             .even_odd = true});

  enc.add_circle(kCx, kCy, 10.0f);
  enc.paint({.fill = kGold});
}

inline void encode_rtl_mirroring(SvgPictureEncoder& enc) {
  constexpr SvgColor kAmber = SvgColor::rgb(250, 204, 21);
  constexpr SvgColor kSlate = SvgColor::rgba(148, 163, 184, 110);

  enc.move_to(22.0f, 44.0f)
      .line_to(84.0f, 44.0f)
      .line_to(84.0f, 22.0f)
      .line_to(134.0f, 70.0f)
      .line_to(84.0f, 118.0f)
      .line_to(84.0f, 96.0f)
      .line_to(22.0f, 96.0f)
      .close()
      .paint({.fill_current_color = true,
              .fill_current_alpha = 255u,
              .stroke = kAmber,
              .stroke_width = 3.0f,
              .join = StrokeJoin::Round});

  enc.add_rect(24.0f, 16.0f, 56.0f, 12.0f);
  enc.paint({.fill = kAmber});

  enc.add_rect(24.0f, 112.0f, 44.0f, 12.0f);
  enc.paint({.fill_current_color = true, .fill_current_alpha = 185u});

  enc.add_circle(284.0f, 70.0f, 7.0f);
  enc.paint({.stroke = kSlate, .stroke_width = 2.0f});
}

}  // namespace detail

inline EncodedPicture build_showcase_picture(const SceneParams& params) {
  const float scale = std::clamp(params.zoom_scale(), 0.5f, 2.0f);
  const float vw = kBaseViewBoxW / scale;
  const float vh = kBaseViewBoxH / scale;
  const float vx = (kBaseViewBoxW - vw) * 0.5f;
  const float vy = (kBaseViewBoxH - vh) * 0.5f;

  SvgPictureEncoder enc(vx, vy, vw, vh);
  switch (params.scene) {
    case SvgScene::IconsTint:
      detail::encode_icons_tint(enc);
      break;
    case SvgScene::BezierFillRules:
      detail::encode_bezier_fill_rules(enc);
      break;
    case SvgScene::TransformsClip:
      detail::encode_transforms_clip(enc);
      break;
    case SvgScene::RtlMirroring:
      detail::encode_rtl_mirroring(enc);
      break;
  }
  return enc.finish();
}

inline std::string format_status(const SceneParams& params, const EncodedPicture& pic) {
  return std::string("Scene: ") + scene_label(params.scene) +
         " | Tint: " + tint_label(params.tint) +
         " | RTL Mirror: " + (params.rtl_mirror ? "ON" : "OFF") +
         " | Zoom: " + std::to_string(params.zoom_percent) + "%" +
         " | Fit: " + fit_label(params.fit) +
         " | " + std::to_string(pic.shape_count) + " shapes, " +
         std::to_string(pic.op_count) + " ops, " +
         std::to_string(pic.bytes.size()) + " bytes";
}

}  // namespace nv::svg::showcase
