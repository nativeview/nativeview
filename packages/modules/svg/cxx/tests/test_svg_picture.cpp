// `nve.svg` C++ driver: replays the shared fixture onto a recording path backend and checks the
// exact native call stream (curves, fill rules, strokes, tint, unpainted/empty shapes), the
// `view_box_transform` parity with `nve_svg::view_box_transform`, and that every
// hostile payload is rejected before a single backend call.
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <vector>

#include <nve/svg/svg.hpp>
#include <nve_svg_native_fixture.hpp>

namespace {

int g_failures = 0;
#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                               \
    }                                                                             \
  } while (0)

using namespace nve::svg;

struct Recorder {
  std::string log;
  std::vector<Paint> paints;
  Transform t;
  int resets = 0;

  void transform(const Transform& tr) { t = tr; }
  void move_to(float, float) { log += 'M'; }
  void line_to(float, float) { log += 'L'; }
  void quad_to(float, float, float, float) { log += 'Q'; }
  void cubic_to(float, float, float, float, float, float) { log += 'C'; }
  void close() { log += 'Z'; }
  void paint(const Paint& p) {
    log += '|';
    paints.push_back(p);
  }
  void reset() {
    log += '_';
    ++resets;
  }
};

bool same(float a, float b) { return std::fabs(a - b) < 1e-5f; }

void test_fixture_call_stream() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  Recorder r;
  CHECK(draw_picture(bytes, 100.0f, 100.0f, std::nullopt, r));
  // Two rings, open stroke, quad cap, cubic cap, unpainted triangle; the empty path emits nothing.
  CHECK(r.log == "MLLLZMLLLZ|MLLLZMLLLZ|ML|MQZ|MCZ|MLLZ_");
  CHECK(r.paints.size() == 5u && r.resets == 1);
  if (r.paints.size() != 5u) return;
  CHECK(r.paints[0].even_odd && !r.paints[1].even_odd);
  CHECK(r.paints[0].fill && r.paints[0].fill->r == 255u && !r.paints[0].stroke);
  CHECK(!r.paints[2].fill && r.paints[2].stroke && r.paints[2].stroke->b == 255u);
  CHECK(r.paints[2].stroke_width == 4.0f);
  CHECK(same(r.t.scale, 1.0f) && same(r.t.tx, 0.0f) && same(r.t.ty, 0.0f));

  // Tint recolors existing paints only.
  Recorder tinted;
  const uint32_t tint = fixture::pack_tint({10u, 20u, 30u, 255u});
  CHECK(draw_picture(bytes, 100.0f, 100.0f, tint, tinted));
  for (const Paint& p : tinted.paints) {
    if (p.fill) CHECK(p.fill->to_u32() == tint);
    if (p.stroke) CHECK(p.stroke->to_u32() == tint);
  }
  CHECK(tinted.paints.size() == 5u && !tinted.paints[2].fill && !tinted.paints[0].stroke);
}

/// Hand-built (validator-legal, never parser-produced) streams: segments without a figure get an
/// implicit `move_to` at the current point; a bare `Close` paints nothing.
void test_implicit_figures() {
  const auto u32 = [](std::vector<uint8_t>& b, uint32_t v) {
    for (unsigned i = 0u; i < 4u; ++i) b.push_back(static_cast<uint8_t>(v >> (8u * i)));
  };
  const auto f32 = [&](std::vector<uint8_t>& b, float v) {
    uint32_t bits = 0u;
    std::memcpy(&bits, &v, 4u);
    u32(b, bits);
  };
  std::vector<uint8_t> b;
  u32(b, 6u);  // ops
  u32(b, 0u);
  u32(b, 0u);
  for (const float v : {0.0f, 0.0f, 10.0f, 10.0f}) f32(b, v);
  u32(b, 2u), f32(b, 5.0f), f32(b, 5.0f);              // LineTo without MoveTo
  u32(b, 5u);                                          // Close
  u32(b, 2u), f32(b, 9.0f), f32(b, 1.0f);              // LineTo after Close: restarts at (0, 0)
  u32(b, 6u), u32(b, 1u), u32(b, 0xFF0000FFu), u32(b, 0u), f32(b, 0.0f);
  u32(b, 5u);                                          // bare Close
  u32(b, 6u), u32(b, 1u), u32(b, 0xFF0000FFu), u32(b, 0u), f32(b, 0.0f);
  struct Points : Recorder {
    std::vector<std::pair<float, float>> moves;
    void move_to(float x, float y) {
      log += 'M';
      moves.emplace_back(x, y);
    }
  } r;
  CHECK(draw_picture(b, 10.0f, 10.0f, std::nullopt, r));
  CHECK(r.log == "MLZML|");
  CHECK(r.moves.size() == 2u && r.moves[0] == std::pair(0.0f, 0.0f) && r.moves[1] == std::pair(0.0f, 0.0f));
}

void test_view_box_transform_parity() {
  picture::Header h{};
  h.view_box_x = 10.0f;
  h.view_box_y = -4.0f;
  h.view_box_width = 20.0f;
  h.view_box_height = 10.0f;
  // Values from `nve_svg::view_box_transform((10, -4, 20, 10), 0, 0, w, h)`.
  const std::optional<Transform> wide = view_box_transform(h, 100.0f, 30.0f);
  CHECK(wide && same(wide->scale, 3.0f) && same(wide->tx, -10.0f) && same(wide->ty, 12.0f));
  const std::optional<Transform> tall = view_box_transform(h, 40.0f, 400.0f);
  CHECK(tall && same(tall->scale, 2.0f) && same(tall->tx, -20.0f) && same(tall->ty, 198.0f));
  for (const auto& [w, hh] : {std::pair{0.0f, 10.0f}, {10.0f, -1.0f}, {std::numeric_limits<float>::infinity(), 1.0f},
                              {std::numeric_limits<float>::quiet_NaN(), 1.0f}}) {
    CHECK(!view_box_transform(h, w, hh));
  }
}

void test_hostile_payloads_draw_nothing() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const auto rejects = [](const std::vector<uint8_t>& b) {
    Recorder r;
    return !draw_picture(b, 100.0f, 100.0f, std::nullopt, r) && r.log.empty() && r.paints.empty();
  };
  CHECK(rejects({}));
  for (size_t cut = 0u; cut < bytes.size(); cut += 3u) {
    CHECK(rejects(std::vector<uint8_t>(bytes.begin(), bytes.begin() + static_cast<std::ptrdiff_t>(cut))));
  }
  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 99u;  // first opcode
  CHECK(rejects(unknown));
  std::vector<uint8_t> nan_coord = bytes;
  const float nan = std::numeric_limits<float>::quiet_NaN();
  std::memcpy(&nan_coord[32], &nan, 4u);
  CHECK(rejects(nan_coord));
  std::vector<uint8_t> huge_count = bytes;
  huge_count[3] = 0xFFu;
  CHECK(rejects(huge_count));
  std::vector<uint8_t> trailing = bytes;
  trailing.insert(trailing.end(), {0u, 0u, 0u, 0u});
  CHECK(rejects(trailing));
  // Valid bytes into an empty target draw nothing either.
  Recorder r;
  CHECK(!draw_picture(bytes, 0.0f, 100.0f, std::nullopt, r) && r.log.empty());
}

bool same_color(std::optional<SvgColor> a, std::optional<SvgColor> b) {
  if (!a || !b) return !a && !b;
  return a->r == b->r && a->g == b->g && a->b == b->b && a->a == b->a;
}

/// `record_picture` replays the same shapes as `draw_picture` without a transform, and `tinted`
/// over an untinted recording equals the tinted paints (hosts keep shapes across tint changes).
void test_record_then_tint_matches_draw() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  const uint32_t tint = 0xFFC8780Au;  // r 10, g 120, b 200, a 255
  Recorder drawn;
  CHECK(draw_picture(bytes, 100.0f, 100.0f, tint, drawn));
  Recorder recorded;
  recorded.t = Transform{-1.0f, -1.0f, -1.0f};
  const std::optional<picture::Header> header = record_picture(bytes, std::nullopt, recorded);
  CHECK(header && header->view_box_width > 0.0f);
  CHECK(recorded.t.scale == -1.0f);  // no transform call
  CHECK(recorded.log == drawn.log && recorded.paints.size() == drawn.paints.size() && !drawn.paints.empty());
  for (size_t i = 0; i < recorded.paints.size() && i < drawn.paints.size(); ++i) {
    const Paint t = tinted(recorded.paints[i], tint);
    CHECK(same_color(t.fill, drawn.paints[i].fill) && same_color(t.stroke, drawn.paints[i].stroke));
    CHECK(t.stroke_width == drawn.paints[i].stroke_width && t.even_odd == drawn.paints[i].even_odd);
    const Paint plain = tinted(recorded.paints[i], std::nullopt);
    CHECK(same_color(plain.fill, recorded.paints[i].fill) && same_color(plain.stroke, recorded.paints[i].stroke));
  }
  Recorder rejected;
  CHECK(!record_picture(std::span<const uint8_t>(bytes.data(), bytes.size() - 4u), std::nullopt, rejected) &&
        rejected.log.empty());
}

void test_fixture_expectations_parse() {
  const std::vector<fixture::Expectation> e = fixture::expectations();
  CHECK(e.size() >= 10u);
  CHECK(e[0].x == 15 && e[0].y == 15 && e[0].color.r == 255u && e[0].color.a == 255u);
}

}  // namespace

int main() {
  test_fixture_call_stream();
  test_implicit_figures();
  test_view_box_transform_parity();
  test_hostile_payloads_draw_nothing();
  test_fixture_expectations_parse();
  test_record_then_tint_matches_draw();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_svg_picture: ok");
  return 0;
}
