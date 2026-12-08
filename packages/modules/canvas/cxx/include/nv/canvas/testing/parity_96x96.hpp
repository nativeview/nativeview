// Single-source canonical 96x96 cross-host canvas parity fixture (12 ops, 68 words / 272 bytes)
// and pixel probe verifier shared by Apple CoreGraphics, GTK4 Cairo, Qt 6 QPainter, and Windows D2D.
#pragma once

#include <nv/canvas/draw_list_encoder.hpp>

#include <array>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <string>
#include <vector>

namespace nv::canvas::testing {

inline constexpr int kParityWidth = 96;
inline constexpr int kParityHeight = 96;
inline constexpr uint32_t kParityOpCount = 12u;
inline constexpr size_t kParityWordLen = 68u;
inline constexpr size_t kParityByteLen = kParityWordLen * 4u;

inline void append_canonical_parity_96x96(DrawListEncoder& enc) {
  const DrawPoint poly[] = {{6.0f, 62.0f}, {48.0f, 52.0f}, {90.0f, 62.0f}};
  const DrawPoint dot[] = {{84.0f, 80.0f}};
  enc.clear(DrawColorRgba::rgb(10, 20, 30))
      .fill_rect(4.0f, 4.0f, 24.0f, 24.0f, DrawColorRgba::rgb(220, 38, 38))
      .fill_rounded_rect(34.0f, 4.0f, 24.0f, 24.0f, 6.0f, DrawColorRgba::rgb(16, 185, 129))
      .fill_circle(76.0f, 16.0f, 10.0f, DrawColorRgba::rgb(37, 99, 235))
      .fill_rect(4.0f, 30.0f, 24.0f, 8.0f, DrawColorRgba::rgba(255, 255, 255, 128))
      .stroke_line(4.0f, 42.0f, 92.0f, 42.0f, 4.0f, DrawColorRgba::rgb(245, 158, 11))
      .stroke_polyline(poly, 4.0f, DrawColorRgba::rgb(236, 72, 153))
      .stroke_polyline(dot, 6.0f, DrawColorRgba::rgb(251, 146, 60))
      .clip_rect(10.0f, 70.0f, 30.0f, 20.0f)
      .fill_rect(0.0f, 70.0f, 70.0f, 20.0f, DrawColorRgba::rgb(255, 255, 255))
      .restore_clip()
      .fill_rect(52.0f, 74.0f, 16.0f, 12.0f, DrawColorRgba::rgb(56, 189, 248));
}

inline std::vector<uint8_t> build_canonical_parity_96x96() {
  DrawListEncoder enc;
  append_canonical_parity_96x96(enc);
  return enc.finish();
}

inline std::array<uint8_t, 4> unpremul_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a) noexcept {
  if (a == 0u) return {0u, 0u, 0u, 0u};
  if (a == 255u) return {r, g, b, 255u};
  auto unp = [a](uint8_t c) noexcept -> uint8_t {
    const uint32_t v =
        (static_cast<uint32_t>(c) * 255u + static_cast<uint32_t>(a) / 2u) / static_cast<uint32_t>(a);
    return static_cast<uint8_t>(v > 255u ? 255u : v);
  };
  return {unp(r), unp(g), unp(b), a};
}

inline bool close_rgba(const std::array<uint8_t, 4>& px, int r, int g, int b, int a, int tol = 2) noexcept {
  return std::abs(static_cast<int>(px[0]) - r) <= tol &&
         std::abs(static_cast<int>(px[1]) - g) <= tol &&
         std::abs(static_cast<int>(px[2]) - b) <= tol &&
         std::abs(static_cast<int>(px[3]) - a) <= tol;
}

template <class Fetch>
inline bool verify_canonical_parity_96x96(Fetch&& fetch, std::string* failure = nullptr) {
  struct Probe {
    const char* name;
    int x;
    int y;
    int r;
    int g;
    int b;
    bool min_rb;
  };
  constexpr Probe kProbes[] = {
      {"clear", 2, 2, 10, 20, 30, false},
      {"fill_rect", 16, 16, 220, 38, 38, false},
      {"rounded_rect_center", 46, 16, 16, 185, 129, false},
      {"rounded_rect_corner_bg", 34, 4, 10, 20, 30, false},
      {"fill_circle", 76, 16, 37, 99, 235, false},
      {"translucent_blend", 16, 34, 133, 138, 143, false},
      {"stroke_line", 48, 42, 245, 158, 11, false},
      {"polyline_apex", 48, 52, 201, 0, 121, true},
      {"single_point_polyline_dot", 84, 80, 251, 146, 60, false},
      {"clipped_rect_inside", 25, 80, 255, 255, 255, false},
      {"clipped_rect_outside", 50, 80, 10, 20, 30, false},
      {"post_restore_clip_rect", 60, 80, 56, 189, 248, false},
  };
  for (const Probe& p : kProbes) {
    const std::array<uint8_t, 4> px = fetch(p.x, p.y);
    const bool ok = p.min_rb
                        ? (px[0] >= static_cast<uint8_t>(p.r) && px[2] >= static_cast<uint8_t>(p.b) && px[3] == 255u)
                        : close_rgba(px, p.r, p.g, p.b, 255, 2);
    if (!ok) {
      if (failure != nullptr) {
        *failure = std::string(p.name) + " at (" + std::to_string(p.x) + "," + std::to_string(p.y) + ") got (" +
                   std::to_string(px[0]) + "," + std::to_string(px[1]) + "," + std::to_string(px[2]) + "," +
                   std::to_string(px[3]) + ")";
      }
      return false;
    }
  }
  return true;
}

}  // namespace nv::canvas::testing
