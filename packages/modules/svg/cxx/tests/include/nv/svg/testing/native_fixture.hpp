// Shared `nv.svg` cross-host fixture for C++ host suites (Apple/GTK/Qt/D2D): loads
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

namespace nv::svg::fixture {

/// Straight (unpremultiplied) RGBA8 pixel.
struct Rgba8 {
  uint8_t r = 0u, g = 0u, b = 0u, a = 0u;
};

struct Expectation {
  int x = 0;
  int y = 0;
  Rgba8 untinted;
  Rgba8 tinted;  // under `tint()`
};

struct RoundingVector {
  uint8_t tint_a = 0u;
  uint8_t alpha = 0u;
  uint8_t want = 0u;
};

/// The shared `.expect` file: the fixture tint, every expected pixel, and rounding vectors.
struct Expectations {
  uint32_t tint = 0u;  // packed like `nv.svg`'s `tint` word (`r | g << 8 | b << 16 | a << 24`)
  std::vector<Expectation> pixels;
  std::vector<RoundingVector> rounding;
};

inline std::vector<uint8_t> read_file(const char* name) {
  const std::string path = std::string(NV_SVG_FIXTURE_DIR) + "/" + name;
  std::ifstream in(path, std::ios::binary);
  if (!in) {
    std::fprintf(stderr, "missing svg fixture %s\n", path.c_str());
    std::abort();
  }
  return {std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>()};
}

/// `native_paint.svgpic`: flat `nv.res.svg_picture` bytes, `viewBox 0 0 100 100`.
inline std::vector<uint8_t> picture_bytes() { return read_file("native_paint.svgpic"); }

inline Rgba8 parse_rgba8(const std::string& hex) {
  const auto v = static_cast<uint32_t>(std::stoul(hex, nullptr, 16));
  return Rgba8{static_cast<uint8_t>(v >> 24u), static_cast<uint8_t>(v >> 16u), static_cast<uint8_t>(v >> 8u),
               static_cast<uint8_t>(v)};
}

/// `native_paint.expect`: the fixture tint (first line) and the pixels of a 100x100 render.
inline Expectations expectations() {
  const std::vector<uint8_t> raw = read_file("native_paint.expect");
  std::istringstream lines(std::string(raw.begin(), raw.end()));
  Expectations out;
  for (std::string line; std::getline(lines, line);) {
    if (line.empty() || line[0] == '#') continue;
    std::istringstream fields(line);
    if (line.rfind("tint ", 0) == 0) {
      std::string key, hex;
      fields >> key >> hex;
      const Rgba8 c = parse_rgba8(hex);
      out.tint = uint32_t{c.r} | (uint32_t{c.g} << 8u) | (uint32_t{c.b} << 16u) | (uint32_t{c.a} << 24u);
      continue;
    }
    if (line.rfind("round ", 0) == 0) {
      std::string key;
      unsigned ta = 0u, pa = 0u, wa = 0u;
      fields >> key >> ta >> pa >> wa;
      out.rounding.push_back(RoundingVector{static_cast<uint8_t>(ta), static_cast<uint8_t>(pa),
                                            static_cast<uint8_t>(wa)});
      continue;
    }
    Expectation e;
    std::string untinted, tinted;
    fields >> e.x >> e.y >> untinted >> tinted;
    e.untinted = parse_rgba8(untinted);
    e.tinted = parse_rgba8(tinted);
    out.pixels.push_back(e);
  }
  return out;
}

/// The fixture tint, packed like `nv.svg`'s `tint` word.
inline uint32_t tint() { return expectations().tint; }

/// Every channel within ±3 (not `near`: <windows.h> defines `near` / `far` as empty macros).
constexpr bool near_rgba8(Rgba8 got, Rgba8 want) noexcept {
  const auto within = [](uint8_t a, uint8_t b) { return (a > b ? a - b : b - a) <= 3; };
  return within(got.r, want.r) && within(got.g, want.g) && within(got.b, want.b) && within(got.a, want.a);
}

/// `c` composited source-over an opaque `backdrop`.
constexpr Rgba8 over(Rgba8 c, Rgba8 backdrop) noexcept {
  const auto mix = [&](uint8_t s, uint8_t d) {
    return static_cast<uint8_t>((uint32_t{s} * c.a + uint32_t{d} * (255u - c.a) + 127u) / 255u);
  };
  return Rgba8{mix(c.r, backdrop.r), mix(c.g, backdrop.g), mix(c.b, backdrop.b), 255u};
}

/// Checks `sample(x, y) -> Rgba8` against every expectation shifted by `offset_x` (a 200x100
/// target centers the 100x100 picture at +50), untinted or under `tint()`. With an opaque
/// `backdrop` (hosts that only read back composited pixels), expectations are composited over it.
/// Returns the number of mismatches (tolerance ±3 per channel; untouched means alpha <= 3).
template <class Sample>
int check_pixels(Sample&& sample, int offset_x, bool tinted, const char* label,
                 std::optional<Rgba8> backdrop = std::nullopt) {
  int failures = 0;
  for (const Expectation& e : expectations().pixels) {
    const Rgba8 got = sample(e.x + offset_x, e.y);
    Rgba8 want = tinted ? e.tinted : e.untinted;
    if (backdrop) want = over(want, *backdrop);
    const bool ok = want.a == 0u ? got.a <= 3u : near_rgba8(got, want);
    if (!ok) {
      std::fprintf(stderr, "%s: pixel (%d,%d) = %02x%02x%02x%02x, want %02x%02x%02x%02x\n", label,
                   e.x + offset_x, e.y, got.r, got.g, got.b, got.a, want.r, want.g, want.b, want.a);
      ++failures;
    }
  }
  return failures;
}

}  // namespace nv::svg::fixture
