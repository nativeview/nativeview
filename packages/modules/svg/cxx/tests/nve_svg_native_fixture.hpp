// Shared `nve.svg` cross-host fixture for C++ host suites (Apple/GTK/Qt/D2D): loads
// `native_paint.svgpic` (canonical `SvgPicture` words, kept in sync by
// `packages/modules/svg/tests/native_fixture.rs`) and checks a natively rendered bitmap against
// `native_paint.expect`.
#pragma once

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <iterator>
#include <optional>
#include <sstream>
#include <string>
#include <vector>

namespace nve::svg::fixture {

/// Straight (unpremultiplied) RGBA8 pixel.
struct Rgba8 {
  uint8_t r = 0u, g = 0u, b = 0u, a = 0u;
};

struct Expectation {
  int x = 0;
  int y = 0;
  Rgba8 color;
};

inline std::vector<uint8_t> read_file(const char* name) {
  const std::string path = std::string(NVE_SVG_FIXTURE_DIR) + "/" + name;
  std::ifstream in(path, std::ios::binary);
  if (!in) {
    std::fprintf(stderr, "missing svg fixture %s\n", path.c_str());
    std::abort();
  }
  return {std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>()};
}

/// `native_paint.svgpic`: flat `nve.res.svg_picture` bytes, `viewBox 0 0 100 100`.
inline std::vector<uint8_t> picture_bytes() { return read_file("native_paint.svgpic"); }

/// `native_paint.expect`: pixels of a 100x100 untinted render.
inline std::vector<Expectation> expectations() {
  const std::vector<uint8_t> raw = read_file("native_paint.expect");
  std::istringstream lines(std::string(raw.begin(), raw.end()));
  std::vector<Expectation> out;
  for (std::string line; std::getline(lines, line);) {
    if (line.empty() || line[0] == '#') continue;
    std::istringstream fields(line);
    Expectation e;
    std::string hex;
    fields >> e.x >> e.y >> hex;
    const auto v = static_cast<uint32_t>(std::stoul(hex, nullptr, 16));
    e.color = Rgba8{static_cast<uint8_t>(v >> 24u), static_cast<uint8_t>(v >> 16u), static_cast<uint8_t>(v >> 8u),
                    static_cast<uint8_t>(v)};
    out.push_back(e);
  }
  return out;
}

/// Packs a straight color the way `nve.svg`'s `tint` word does (`r | g << 8 | b << 16 | a << 24`).
constexpr uint32_t pack_tint(Rgba8 c) noexcept {
  return uint32_t{c.r} | (uint32_t{c.g} << 8u) | (uint32_t{c.b} << 16u) | (uint32_t{c.a} << 24u);
}

/// Checks `sample(x, y) -> Rgba8` against every expectation shifted by `offset_x` (a 200x100
/// target centers the 100x100 picture at +50), with painted pixels expected in `tint` when set.
/// Returns the number of mismatches (tolerance ±3 per channel; untouched means alpha <= 3).
template <class Sample>
int check_pixels(Sample&& sample, int offset_x, std::optional<Rgba8> tint, const char* label) {
  // Not `near`: <windows.h> defines `near` / `far` as empty macros.
  const auto within = [](uint8_t a, uint8_t b) { return (a > b ? a - b : b - a) <= 3; };
  int failures = 0;
  for (const Expectation& e : expectations()) {
    const Rgba8 got = sample(e.x + offset_x, e.y);
    Rgba8 want = e.color;
    if (want.a != 0u && tint) want = *tint;
    const bool ok = want.a == 0u ? got.a <= 3u
                                 : within(got.r, want.r) && within(got.g, want.g) &&
                                       within(got.b, want.b) && within(got.a, want.a);
    if (!ok) {
      std::fprintf(stderr, "%s: pixel (%d,%d) = %02x%02x%02x%02x, want %02x%02x%02x%02x\n", label,
                   e.x + offset_x, e.y, got.r, got.g, got.b, got.a, want.r, want.g, want.b, want.a);
      ++failures;
    }
  }
  return failures;
}

}  // namespace nve::svg::fixture
