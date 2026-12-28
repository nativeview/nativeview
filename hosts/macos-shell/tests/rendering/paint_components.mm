// Apple `PaintComponent` parity tests (`nv_macos_paint_components_test`):
// Exercises `gauge`, `date-text`, and `charts` plugins through live
// `RCTNvMacComponentView` -> `NvApplePaintHostView` mounting, AppKit `drawRect:` pixel output,
// ancestor typography re-sync, 1 Hz live timers, dirty-resource updates, and all 7 chart kinds + Log10.
#import <AppKit/AppKit.h>
#import <nv/charts/apple/plugin.h>
#import <nv/apple/component_host.h>
#import <nv/date_text/apple/plugin.h>
#import <nv/gauge/apple/plugin.h>
#import <nv/shader/apple/plugin.h>
#import <nv/apple/paint_host_view.h>
#import <nv/apple/scene_reconciler.h>
#import <nv/macos_shell/component_view.h>

#include <nv/charts/model.hpp>
#include <nv/charts/testing/parity.hpp>
#include <nv/date_text/nv_date_text_tables.generated.h>
#include <nv/gauge/nv_gauge_tables.generated.h>
#include <nv/shader/source.hpp>
#include <nv/shader/uniforms.hpp>
#include <nv/host/nv02_builder.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/xxh64.hpp>

#include <algorithm>
#include <array>
#include <climits>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <ctime>
#include <limits>
#include <string>
#include <vector>

static int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

using nv::host::Key64;
using nv::host::Nv02FrameBuilder;
using nv::host::set_field;
namespace sc = nv::charts::spec_codec;

namespace {

struct Rgba8 { uint8_t r, g, b, a; };

constexpr uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 255u) noexcept {
  return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
         (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
}
uint32_t f32_bits(float v) noexcept { uint32_t b = 0u; std::memcpy(&b, &v, sizeof(b)); return b; }
uint32_t op_u32(sc::Opcode op) noexcept { return static_cast<uint32_t>(op); }

void set_i64_field(std::span<uint32_t> row, const NvFieldSpec &spec, int64_t v) noexcept {
  const uint64_t u = static_cast<uint64_t>(v);
  row[spec.word] = static_cast<uint32_t>(u & 0xFFFFFFFFu);
  row[spec.word + 1u] = static_cast<uint32_t>(u >> 32u);
}

template <size_t N>
void declare_mod_table(Nv02FrameBuilder &b, uint8_t slot, const NvTableDesc &desc,
                       const uint32_t (&defaults)[N], const uint8_t (&effects)[N]) {
  b.declare({Key64{desc.key}, Key64{desc.schema_hash}, slot, true, desc.flags,
             std::span<const uint32_t>(defaults, N), std::span<const uint8_t>(effects, N),
             desc.str_words, desc.resource_words, std::string_view(desc.name, desc.name_len),
             desc.realization_priority});
}

void set_layout(Nv02FrameBuilder &b, uint32_t nid, float w, float h, uint32_t display = NV_DISPLAY_FLEX) {
  std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
  std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
  const uint32_t mask = set_field(lay, NV_TABLE_LAYOUT_WIDTH, f32_bits(w)) |
                        set_field(lay, NV_TABLE_LAYOUT_HEIGHT, f32_bits(h)) |
                        set_field(lay, NV_TABLE_LAYOUT_DISPLAY, display);
  b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), nid, mask, lay);
}

void set_typo(Nv02FrameBuilder &b, uint32_t nid, uint32_t rgba, float size = 0.0f, uint16_t weight = 0u, bool italic = false) {
  std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> t{};
  std::copy(std::begin(NV_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NV_TABLE_TYPOGRAPHY_DEFAULTS), t.begin());
  uint32_t mask = set_field(t, NV_TABLE_TYPOGRAPHY_COLOR, rgba) | 1u;
  t[0] |= (1u << NV_TABLE_TYPOGRAPHY_COLOR.explicit_bit);
  if (size > 0.0f) {
    mask |= set_field(t, NV_TABLE_TYPOGRAPHY_FONT_SIZE, f32_bits(size));
    t[0] |= (1u << NV_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit);
  }
  if (weight > 0u) {
    mask |= set_field(t, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, weight);
    t[0] |= (1u << NV_TABLE_TYPOGRAPHY_FONT_WEIGHT.explicit_bit);
  }
  if (italic) {
    mask |= set_field(t, NV_TABLE_TYPOGRAPHY_FONT_STYLE, NV_FONT_STYLE_ITALIC);
    t[0] |= (1u << NV_TABLE_TYPOGRAPHY_FONT_STYLE.explicit_bit);
  }
  b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_TYPOGRAPHY_KEY}), nid, mask, t);
}

NSBitmapImageRep *render_view(NSView *view) {
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:static_cast<NSInteger>(view.bounds.size.width)
                                                                  pixelsHigh:static_cast<NSInteger>(view.bounds.size.height)
                                                               bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
  rep.size = view.bounds.size;
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  return rep;
}

Rgba8 rep_at(NSBitmapImageRep *rep, int x, int y) {
  NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (c == nil) return {0u, 0u, 0u, 0u};
  const auto u8 = [](CGFloat v) { return static_cast<uint8_t>(std::lround(std::clamp(v, 0.0, 1.0) * 255.0)); };
  return {u8(c.redComponent), u8(c.greenComponent), u8(c.blueComponent), u8(c.alphaComponent)};
}

template <class Pred>
int count_rep(NSBitmapImageRep *rep, int w, int h, Pred &&pred) {
  int n = 0;
  for (int y = 0; y < h; ++y)
    for (int x = 0; x < w; ++x)
      if (pred(rep_at(rep, x, y))) ++n;
  return n;
}

std::vector<uint8_t> pack_words(const std::vector<uint32_t> &words) {
  std::vector<uint8_t> out(words.size() * 4u, 0u);
  for (size_t i = 0u; i < words.size(); ++i) {
    const uint32_t w = words[i];
    out[i * 4u + 0u] = static_cast<uint8_t>(w & 0xFFu);
    out[i * 4u + 1u] = static_cast<uint8_t>((w >> 8u) & 0xFFu);
    out[i * 4u + 2u] = static_cast<uint8_t>((w >> 16u) & 0xFFu);
    out[i * 4u + 3u] = static_cast<uint8_t>((w >> 24u) & 0xFFu);
  }
  return out;
}

void push_str_words(std::vector<uint32_t> &words, std::string_view s) {
  words.push_back(static_cast<uint32_t>(s.size()));
  for (size_t i = 0u; i < s.size(); i += 4u) {
    uint32_t w = 0u;
    for (size_t k = 0u; k < 4u && i + k < s.size(); ++k) {
      w |= static_cast<uint32_t>(static_cast<uint8_t>(s[i + k])) << (k * 8u);
    }
    words.push_back(w);
  }
}

std::vector<uint8_t> build_chart_spec(nv::charts::ChartKind kind, uint32_t flags, uint32_t op_count,
                                      const std::vector<uint32_t> &ops,
                                      nv::charts::AxisScale scale = nv::charts::AxisScale::Linear) {
  std::vector<uint32_t> body{
      static_cast<uint32_t>(kind), flags, static_cast<uint32_t>(scale), 1u, 1u, f32_bits(0.0f), f32_bits(100.0f),
  };
  body.insert(body.end(), ops.begin(), ops.end());
  const std::vector<uint8_t> body_bytes = pack_words(body);
  const uint64_t digest = nv::host::xxh64(body_bytes, 0u);
  std::vector<uint32_t> all{op_count, static_cast<uint32_t>(digest & 0xFFFFFFFFu), static_cast<uint32_t>(digest >> 32u)};
  all.insert(all.end(), body.begin(), body.end());
  return pack_words(all);
}

bool submit(RCTNvMacComponentView *host, const std::vector<uint8_t> &raw) {
  return [host.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]];
}

void test_gauge_value_text_narrow_bar_and_ancestor_typography() {
  CHECK(nv::gauge::apple::normalize_gauge(0.5f, 0.0f, 1.0f) == 0.5);
  CHECK(nv::gauge::apple::normalize_gauge(std::numeric_limits<float>::quiet_NaN(), 0.0f, 1.0f) == 0.0);
  CHECK(nv::gauge::apple::normalize_gauge(5.0f, 10.0f, 5.0f) == 0.0);

  constexpr uint8_t kSlot = 31u;
  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NV_TABLE_GAUGE_DESC, NV_TABLE_GAUGE_DEFAULTS, NV_TABLE_GAUGE_WORD_EFFECTS);
  f1.create_nodes({1u, 2u, 3u, 4u});
  set_layout(f1, 2u, 64.0f, 64.0f);
  set_layout(f1, 3u, 4.0f, 10.0f);   // narrow 4x10 linear bar (must clamp radius, zero CGPath assert!)
  set_layout(f1, 4u, 80.0f, 12.0f);  // untinted linear bar inheriting ancestor typography color
  set_typo(f1, 1u, pack_rgba(220u, 35u, 200u));

  std::array<uint32_t, NV_TABLE_GAUGE_WORDS> circ{};
  std::copy(std::begin(NV_TABLE_GAUGE_DEFAULTS), std::end(NV_TABLE_GAUGE_DEFAULTS), circ.begin());
  f1.patch(kSlot, 2u,
           set_field(circ, NV_TABLE_GAUGE_VALUE, f32_bits(0.5f)) |
               set_field(circ, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_CIRCULAR) |
               set_field(circ, NV_TABLE_GAUGE_TINT, pack_rgba(235u, 45u, 45u)),
           circ);
  f1.set_string(kSlot, 2u, static_cast<uint8_t>(NV_TABLE_GAUGE_VALUE_TEXT.word), "50%");

  std::array<uint32_t, NV_TABLE_GAUGE_WORDS> lin{};
  std::copy(std::begin(NV_TABLE_GAUGE_DEFAULTS), std::end(NV_TABLE_GAUGE_DEFAULTS), lin.begin());
  const uint32_t linMask = set_field(lin, NV_TABLE_GAUGE_VALUE, f32_bits(0.8f)) |
                           set_field(lin, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_LINEAR);
  f1.patch(kSlot, 3u, linMask, lin);
  f1.patch(kSlot, 4u, linMask, lin);
  f1.set_children(1u, {2u, 3u, 4u});

  RCTNvMacComponentView *host = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
  [host registerTablePlugin:nv::gauge::apple::make_gauge_paint_component()];
  CHECK(submit(host, f1.finish()));

  NvApplePaintHostView *vCirc = (NvApplePaintHostView *)[host nativeViewForNodeId:2u];
  NvApplePaintHostView *vNarrow = (NvApplePaintHostView *)[host nativeViewForNodeId:3u];
  NvApplePaintHostView *vLin = (NvApplePaintHostView *)[host nativeViewForNodeId:4u];
  CHECK(vCirc && vNarrow && vLin);
  if (!vCirc || !vNarrow || !vLin) return;

  // Circular arc + centered magenta value_text glyphs
  NSBitmapImageRep *circRep = render_view(vCirc);
  CHECK(rep_at(circRep, 59, 32).r > 180u && rep_at(circRep, 59, 32).a > 200u);
  CHECK(count_rep(circRep, 64, 64, [](Rgba8 p) { return p.a > 90u && p.r > 120u && p.b > 100u && p.g < 90u; }) > 12);

  // Narrow 4x10 renders safely with magenta inherited color
  NSBitmapImageRep *narrowRep = render_view(vNarrow);
  CHECK(rep_at(narrowRep, 1, 5).r > 150u && rep_at(narrowRep, 1, 5).b > 130u);

  // Ancestor typography color mutates magenta -> green WITHOUT touching gauge 4's row -> immediate redraw!
  NSBitmapImageRep *linBefore = render_view(vLin);
  CHECK(rep_at(linBefore, 20, 6).r > 180u && rep_at(linBefore, 20, 6).b > 150u);
  const uint64_t redrawsBefore = vLin.redrawCount;
  Nv02FrameBuilder f2(2u);
  set_typo(f2, 1u, pack_rgba(20u, 220u, 70u));
  CHECK(submit(host, f2.finish()));
  CHECK(vLin.redrawCount > redrawsBefore);
  NSBitmapImageRep *linAfter = render_view(vLin);
  CHECK(rep_at(linAfter, 20, 6).g > 180u && rep_at(linAfter, 20, 6).r < 60u);
}

void test_date_text_ancestor_typography_extremes_and_live_timer() {
  using nv::date_text::apple::format_date_text;
  CHECK(format_date_text(1000, 1095, NV_DATE_TEXT_MODE_BOUNDED_COUNTDOWN, "--", 1030) == "1:05");
  CHECK(format_date_text(1000, 1095, NV_DATE_TEXT_MODE_BOUNDED_COUNTDOWN, "--", 2000) == "0:00");
  CHECK(format_date_text(1000, 0, NV_DATE_TEXT_MODE_TIMER, "--", 4665) == "1:01:05");
  CHECK(format_date_text(0, 1300, NV_DATE_TEXT_MODE_RELATIVE, "", 1000) == "5m");
  CHECK(format_date_text(0, 1300, NV_DATE_TEXT_MODE_OFFSET, "", 1000) == "+5m");
  CHECK(format_date_text(0, 700, NV_DATE_TEXT_MODE_OFFSET, "", 1000) == "-5m");
  CHECK(format_date_text(0, 1000, NV_DATE_TEXT_MODE_OFFSET, "", 1000) == "now");
  CHECK(format_date_text(0, 1709215509, NV_DATE_TEXT_MODE_TIME, "", 0) == "14:05");
  CHECK(format_date_text(0, 1709215509, NV_DATE_TEXT_MODE_DATE, "", 0) == "2024-02-29");
  CHECK(format_date_text(0, -86400, NV_DATE_TEXT_MODE_DATE, "", 0) == "1969-12-31");
  CHECK(format_date_text(0, -60, NV_DATE_TEXT_MODE_TIME, "", 0) == "23:59");
  CHECK(!format_date_text(0, INT64_MIN, NV_DATE_TEXT_MODE_DATE, "", 0).empty());
  CHECK(!format_date_text(0, INT64_MAX, NV_DATE_TEXT_MODE_DATE, "", 0).empty());
  CHECK(!format_date_text(0, INT64_MAX, NV_DATE_TEXT_MODE_TIMER, "", INT64_MIN).empty());

  constexpr uint8_t kSlot = 33u;
  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_DEFAULTS, NV_TABLE_DATE_TEXT_WORD_EFFECTS);
  f1.create_nodes({1u, 2u, 3u});
  set_layout(f1, 2u, 120.0f, 40.0f);  // ancestor container
  set_layout(f1, 3u, 100.0f, 36.0f);  // leaf date-text (NO own typography row -> inherits from ancestor 2!)
  set_typo(f1, 2u, pack_rgba(220u, 40u, 200u), 20.0f, 700u, true);

  std::array<uint32_t, NV_TABLE_DATE_TEXT_WORDS> dt{};
  std::copy(std::begin(NV_TABLE_DATE_TEXT_DEFAULTS), std::end(NV_TABLE_DATE_TEXT_DEFAULTS), dt.begin());
  set_i64_field(dt, NV_TABLE_DATE_TEXT_START_EPOCH_S, 1000);
  set_i64_field(dt, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1095);
  const uint32_t dtMask = 0x1Fu | set_field(dt, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_BOUNDED_COUNTDOWN);
  f1.patch(kSlot, 3u, dtMask, dt);
  f1.set_string(kSlot, 3u, static_cast<uint8_t>(NV_TABLE_DATE_TEXT_FALLBACK.word), "0:00");
  f1.set_children(1u, {2u});
  f1.set_children(2u, {3u});

  RCTNvMacComponentView *host = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 80)];
  [host registerTablePlugin:nv::date_text::apple::make_date_text_paint_component(1030)];
  CHECK(submit(host, f1.finish()));

  NvApplePaintHostView *view = (NvApplePaintHostView *)[host nativeViewForNodeId:3u];
  CHECK([view isKindOfClass:[NvApplePaintHostView class]]);
  if (!view) return;
  NSBitmapImageRep *rep1 = render_view(view);
  CHECK(count_rep(rep1, 100, 36, [](Rgba8 p) { return p.a > 100u && p.r > 120u && p.b > 100u && p.g < 90u; }) > 20);

  // Mutate ancestor 2's typography color -> green WITHOUT touching node 3 -> must redraw in green!
  const uint64_t redrawsBefore = view.redrawCount;
  Nv02FrameBuilder f2(2u);
  set_typo(f2, 2u, pack_rgba(25u, 215u, 70u), 20.0f, 700u, true);
  CHECK(submit(host, f2.finish()));
  CHECK(view.redrawCount > redrawsBefore);
  NSBitmapImageRep *rep2 = render_view(view);
  CHECK(count_rep(rep2, 100, 36, [](Rgba8 p) { return p.a > 100u && p.g > 120u && p.r < 90u; }) > 20);

  // Live 1 Hz timer check with `fixed_now_s = std::nullopt`
  const int64_t now_s = static_cast<int64_t>(std::time(nullptr));
  Nv02FrameBuilder fl(1u);
  fl.declare_core_tables();
  declare_mod_table(fl, kSlot, NV_TABLE_DATE_TEXT_DESC, NV_TABLE_DATE_TEXT_DEFAULTS, NV_TABLE_DATE_TEXT_WORD_EFFECTS);
  fl.create_nodes({1u, 2u});
  set_layout(fl, 2u, 100.0f, 32.0f);
  set_i64_field(dt, NV_TABLE_DATE_TEXT_START_EPOCH_S, now_s - 5);
  set_i64_field(dt, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, now_s + 90);
  fl.patch(kSlot, 2u, dtMask, dt);
  fl.set_children(1u, {2u});
  RCTNvMacComponentView *liveHost = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 120, 40)];
  [liveHost registerTablePlugin:nv::date_text::apple::make_date_text_paint_component()];
  CHECK(submit(liveHost, fl.finish()));
  NvApplePaintHostView *liveView = (NvApplePaintHostView *)[liveHost nativeViewForNodeId:2u];
  const uint64_t beforeTick = liveView.redrawCount;
  [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:1.2]];
  CHECK(liveView.redrawCount > beforeTick);
}

void test_charts_all_seven_kinds_log10_dirty_palette_and_malformed() {
  using nv::charts::AxisScale;
  using nv::charts::ChartKind;
  constexpr uint8_t kSlot = 34u;
  constexpr uint32_t kSpecRes = 70u, kPalRes = 71u;

  std::vector<uint32_t> barOps;
  barOps.insert(barOps.end(), {op_u32(sc::Opcode::SeriesMeta), 0u, 0u, 0u}); push_str_words(barOps, "CPU");
  barOps.insert(barOps.end(), {op_u32(sc::Opcode::DataPoint), 0u, f32_bits(0.0f), f32_bits(90.0f)}); push_str_words(barOps, "A");
  barOps.insert(barOps.end(), {op_u32(sc::Opcode::DataPoint), 0u, f32_bits(1.0f), f32_bits(60.0f)}); push_str_words(barOps, "B");
  const auto barSpec = build_chart_spec(ChartKind::Bar, nv::charts::kChartFlagShowAxes | nv::charts::kChartFlagShowLegend, 3u, barOps);

  const auto palMagenta = pack_words({
      pack_rgba(10u, 12u, 16u), pack_rgba(24u, 24u, 28u), pack_rgba(80u, 80u, 90u, 80u), pack_rgba(120u, 120u, 130u),
      pack_rgba(240u, 240u, 245u), pack_rgba(160u, 160u, 170u), pack_rgba(56u, 189u, 248u), pack_rgba(245u, 158u, 11u),
      pack_rgba(230u, 30u, 210u), pack_rgba(52u, 211u, 153u), pack_rgba(251u, 191u, 36u), pack_rgba(167u, 139u, 250u),
      pack_rgba(251u, 113u, 133u), pack_rgba(148u, 163u, 184u),
  });
  const auto palGreen = pack_words({
      pack_rgba(10u, 12u, 16u), pack_rgba(24u, 24u, 28u), pack_rgba(80u, 80u, 90u, 80u), pack_rgba(120u, 120u, 130u),
      pack_rgba(240u, 240u, 245u), pack_rgba(160u, 160u, 170u), pack_rgba(56u, 189u, 248u), pack_rgba(245u, 158u, 11u),
      pack_rgba(20u, 225u, 80u), pack_rgba(52u, 211u, 153u), pack_rgba(251u, 191u, 36u), pack_rgba(167u, 139u, 250u),
      pack_rgba(251u, 113u, 133u), pack_rgba(148u, 163u, 184u),
  });

  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NV_TABLE_CHART_DESC, NV_TABLE_CHART_DEFAULTS, NV_TABLE_CHART_WORD_EFFECTS);
  f1.create_nodes({1u, 2u});
  set_layout(f1, 2u, 160.0f, 100.0f);
  f1.define_resource(kSpecRes, nv::charts::kChartSpecKind, barSpec);
  f1.define_resource(kPalRes, nv::charts::kChartPaletteKind, palMagenta);
  std::array<uint32_t, NV_TABLE_CHART_WORDS> row{};
  std::copy(std::begin(NV_TABLE_CHART_DEFAULTS), std::end(NV_TABLE_CHART_DEFAULTS), row.begin());
  f1.patch(kSlot, 2u, set_field(row, NV_TABLE_CHART_SPEC, kSpecRes) | set_field(row, NV_TABLE_CHART_PALETTE, kPalRes), row);
  f1.set_children(1u, {2u});

  RCTNvMacComponentView *host = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
  [host registerTablePlugin:nv::charts::apple::make_charts_paint_component()];
  CHECK(submit(host, f1.finish()));
  NvApplePaintHostView *view = (NvApplePaintHostView *)[host nativeViewForNodeId:2u];
  CHECK(view && view.hasPaintPayload && view.redrawCount == 1u);
  if (!view) return;

  CHECK(count_rep(render_view(view), 160, 100, [](Rgba8 p) { return p.a > 200u && p.r > 180u && p.b > 160u && p.g < 70u; }) > 300);

  // Dirty palette in-place -> green bars
  Nv02FrameBuilder f2(2u);
  f2.define_resource(kPalRes, nv::charts::kChartPaletteKind, palGreen);
  CHECK(submit(host, f2.finish()));
  CHECK(view.redrawCount == 2u);
  CHECK(count_rep(render_view(view), 160, 100, [](Rgba8 p) { return p.a > 200u && p.g > 180u && p.r < 70u; }) > 300);

  // Exercise remaining 6 chart kinds + Log10 zero-phantom-bar check via live resource swap (non-bg pixel checks!)
  uint64_t frame = 3u;
  auto swap_and_render = [&](const std::vector<uint8_t> &spec) -> NSBitmapImageRep * {
    Nv02FrameBuilder fb(frame++);
    fb.define_resource(kSpecRes, nv::charts::kChartSpecKind, spec);
    CHECK(submit(host, fb.finish()));
    return render_view(view);
  };

  // StackedBar (series0 green + series1 emerald)
  std::vector<uint32_t> stackOps;
  stackOps.insert(stackOps.end(), {op_u32(sc::Opcode::SeriesMeta), 0u, 0u, 0u}); push_str_words(stackOps, "S0");
  stackOps.insert(stackOps.end(), {op_u32(sc::Opcode::SeriesMeta), 1u, 2u, 0u}); push_str_words(stackOps, "S1");
  stackOps.insert(stackOps.end(), {op_u32(sc::Opcode::DataPoint), 0u, f32_bits(0.0f), f32_bits(45.0f)}); push_str_words(stackOps, "Q1");
  stackOps.insert(stackOps.end(), {op_u32(sc::Opcode::DataPoint), 1u, f32_bits(0.0f), f32_bits(45.0f)}); push_str_words(stackOps, "Q1");
  NSBitmapImageRep *stackRep = swap_and_render(build_chart_spec(ChartKind::StackedBar, nv::charts::kChartFlagShowAxes, 4u, stackOps));
  CHECK(count_rep(stackRep, 160, 100, [](Rgba8 p) { return p.a > 200u && p.g > 180u && p.r < 70u; }) > 150);
  CHECK(count_rep(stackRep, 160, 100, [](Rgba8 p) { return p.a > 200u && p.r > 200u && p.g > 150u && p.b < 70u; }) > 150);

  // Line + Area + Sparkline
  std::vector<uint32_t> lineOps;
  lineOps.insert(lineOps.end(), {op_u32(sc::Opcode::SeriesMeta), 0u, 2u, 0u}); push_str_words(lineOps, "L");
  lineOps.insert(lineOps.end(), {op_u32(sc::Opcode::DataPoint), 0u, f32_bits(0.0f), f32_bits(20.0f)}); push_str_words(lineOps, "0");
  lineOps.insert(lineOps.end(), {op_u32(sc::Opcode::DataPoint), 0u, f32_bits(1.0f), f32_bits(85.0f)}); push_str_words(lineOps, "1");
  CHECK(count_rep(swap_and_render(build_chart_spec(ChartKind::Line, nv::charts::kChartFlagShowAxes, 3u, lineOps)), 160, 100,
                  [](Rgba8 p) { return p.a > 200u && p.r > 180u && p.g > 130u && p.b < 70u; }) > 50);
  CHECK(count_rep(swap_and_render(build_chart_spec(ChartKind::Area, nv::charts::kChartFlagShowAxes, 3u, lineOps)), 160, 100,
                  [](Rgba8 p) { return p.a > 200u && p.r > 35u && p.g > 30u && p.r > p.b + 10u; }) > 250);
  CHECK(count_rep(swap_and_render(build_chart_spec(ChartKind::Sparkline, 0u, 3u, lineOps)), 160, 100,
                  [](Rgba8 p) { return p.a > 200u && p.r > 180u && p.g > 130u && p.b < 70u; }) > 50);

  // Treemap (squarified + hatched)
  std::vector<uint32_t> tmOps;
  tmOps.insert(tmOps.end(), {op_u32(sc::Opcode::TreemapGroup), 0u, 1u, 0u}); push_str_words(tmOps, "Core");
  tmOps.insert(tmOps.end(), {op_u32(sc::Opcode::TreemapTile), 0u, f32_bits(100.0f), 1u, nv::charts::kTileFlagHatched});
  push_str_words(tmOps, "Engine"); push_str_words(tmOps, "100KB");
  CHECK(count_rep(swap_and_render(build_chart_spec(ChartKind::Treemap, 0u, 2u, tmOps)), 160, 100,
                  [](Rgba8 p) { return p.a > 200u && p.g > 70u && p.g > p.r; }) > 200);

  // Heatmap (with labels): slot 2 (amber #fbbf24) cell filled at 0.28 alpha over the #09090b
  // background, i.e. ~rgb(77,60,18).
  std::vector<uint32_t> hmOps;
  hmOps.insert(hmOps.end(), {op_u32(sc::Opcode::AxisLabel), nv::charts::kAxisX, 0u}); push_str_words(hmOps, "C0");
  hmOps.insert(hmOps.end(), {op_u32(sc::Opcode::AxisLabel), nv::charts::kAxisY, 0u}); push_str_words(hmOps, "R0");
  hmOps.insert(hmOps.end(), {op_u32(sc::Opcode::HeatmapCell), 0u, 0u, f32_bits(99.0f), 2u, 0u}); push_str_words(hmOps, "99");
  CHECK(count_rep(swap_and_render(build_chart_spec(ChartKind::Heatmap, 0u, 3u, hmOps)), 160, 100,
                  [](Rgba8 p) { return p.a > 200u && p.r > 60u && p.g > 45u && p.b < 40u && p.r > p.b + 40u; }) > 200);

  // Log10 with y <= 0 draws ZERO phantom bar pixels!
  std::vector<uint32_t> logZeroOps;
  logZeroOps.insert(logZeroOps.end(), {op_u32(sc::Opcode::SeriesMeta), 0u, 4u, 0u}); push_str_words(logZeroOps, "Z");
  logZeroOps.insert(logZeroOps.end(), {op_u32(sc::Opcode::DataPoint), 0u, f32_bits(0.0f), f32_bits(0.0f)}); push_str_words(logZeroOps, "A");
  logZeroOps.insert(logZeroOps.end(), {op_u32(sc::Opcode::DataPoint), 0u, f32_bits(1.0f), f32_bits(-5.0f)}); push_str_words(logZeroOps, "B");
  CHECK(count_rep(swap_and_render(build_chart_spec(ChartKind::Bar, 0u, 3u, logZeroOps, AxisScale::Log10)), 160, 100,
                  [](Rgba8 p) { return p.a > 200u && p.r > 150u && p.g < 140u; }) == 0);

  // Forged spec hash -> hasPaintPayload becomes NO and draws 0 pixels
  std::vector<uint8_t> badSpec = barSpec;
  badSpec[4] ^= 0xFFu;
  NSBitmapImageRep *badRep = swap_and_render(badSpec);
  CHECK(!view.hasPaintPayload && rep_at(badRep, 80, 50).a == 0u);

  // Canonical 160x96 cross-host pixel parity matrix (StackedBar, Area, Heatmap).
  namespace ct = nv::charts::testing;
  auto parity_px = [](NSBitmapImageRep *rep) {
    return [rep](int x, int y) -> ct::Rgba8 {
      const Rgba8 c = rep_at(rep, x, y);
      return {c.r, c.g, c.b, c.a};
    };
  };
  {
    Nv02FrameBuilder fb(frame++);
    set_layout(fb, 2u, float(ct::kParityWidth), float(ct::kParityHeight));
    fb.define_resource(kPalRes, nv::charts::kChartPaletteKind, ct::canonical_parity_palette_bytes());
    fb.define_resource(kSpecRes, nv::charts::kChartSpecKind, ct::canonical_stacked_bar_spec_bytes());
    CHECK(submit(host, fb.finish()));
    std::string err;
    CHECK(ct::verify_canonical_stacked_bar(parity_px(render_view(view)), 4, &err));
    if (!err.empty()) std::fprintf(stderr, "Apple CG chart parity: %s\n", err.c_str());
    CHECK(ct::verify_canonical_area(parity_px(swap_and_render(ct::canonical_area_spec_bytes())), 4, &err));
    if (!err.empty()) std::fprintf(stderr, "Apple CG chart parity: %s\n", err.c_str());
    CHECK(ct::verify_canonical_heatmap(parity_px(swap_and_render(ct::canonical_heatmap_spec_bytes())), 4, &err));
    if (!err.empty()) std::fprintf(stderr, "Apple CG chart parity: %s\n", err.c_str());
  }
}

std::vector<uint8_t> build_msl_source_bytes(std::string_view msl) {
  std::vector<uint8_t> out;
  auto push_u32 = [&](uint32_t v) {
    const size_t off = out.size();
    out.resize(off + 4u);
    nv_store_u32_le(out.data() + off, v);
  };
  push_u32(0u);
  push_u32(0u);
  push_u32(nv::shader_cxx::kLangBitMsl);
  push_u32(0u);  // spirv_word_count
  push_u32(0u);  // sksl
  push_u32(0u);  // glsl
  push_u32(0u);  // wgsl
  push_u32(static_cast<uint32_t>(msl.size()));  // msl
  push_u32(0u);  // hlsl
  out.insert(out.end(), msl.begin(), msl.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  const uint64_t digest =
      nv::host::xxh64(std::span<const uint8_t>(out).subspan(8u), nv::shader_cxx::kSourceKind.value);
  nv_store_u32_le(out.data() + 0u, static_cast<uint32_t>(digest & 0xFFFFFFFFu));
  nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(digest >> 32u));
  return out;
}

std::vector<uint8_t> build_color_uniform_bytes(std::string_view name, nv::shader_cxx::ColorRgba c) {
  std::vector<uint8_t> out;
  auto push_u32 = [&](uint32_t v) {
    const size_t off = out.size();
    out.resize(off + 4u);
    nv_store_u32_le(out.data() + off, v);
  };
  push_u32(0u);
  push_u32(0u);
  push_u32(1u);
  const auto h = nv::shader_cxx::uniform_name_hash(name);
  push_u32(h.lo());
  push_u32(h.hi());
  push_u32(static_cast<uint32_t>(nv::shader_cxx::UniformType::Color));
  push_u32(c.pack_le());
  push_u32(static_cast<uint32_t>(name.size()));
  out.insert(out.end(), name.begin(), name.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  const uint64_t digest =
      nv::host::xxh64(std::span<const uint8_t>(out).subspan(8u), nv::shader_cxx::kUniformsKind.value);
  nv_store_u32_le(out.data() + 0u, static_cast<uint32_t>(digest & 0xFFFFFFFFu));
  nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(digest >> 32u));
  return out;
}

void test_shader_custom_metal_transparent_and_stitchable() {
  constexpr uint8_t kSlot = 35u;
  constexpr uint32_t kSrcRes = 80u;
  constexpr uint32_t kUniRes = 81u;
  constexpr uint32_t kStitchRes = 82u;

  // Transparent premultiplied custom MSL fragment shader:
  // - Left third: fully transparent (0, 0, 0, 0)
  // - Middle third: 50% premultiplied uColor
  // - Right third: top half opaque uColor, bottom half (0, clamp(iTime, 0, 1), 0.9, 1.0)
  constexpr std::string_view kCustomMsl = R"(
#include <metal_stdlib>
using namespace metal;
struct Uniforms {
  float2 iResolution;
  float iTime;
  float iScale;
  float4 uColor;
};
fragment float4 fs_main(float4 pos [[position]], constant Uniforms& u [[buffer(0)]]) {
  float2 uv = pos.xy / max(u.iResolution, float2(1.0));
  if (uv.x < 0.33) return float4(0.0, 0.0, 0.0, 0.0);
  if (uv.x < 0.66) return float4(u.uColor.rgb * 0.5, 0.5);
  if (uv.y < 0.5) return float4(u.uColor.rgb, 1.0);
  return float4(0.0, clamp(u.iTime, 0.0, 1.0), 0.9, 1.0);
}
)";
  constexpr std::string_view kStitchableMsl = R"(
#include <metal_stdlib>
using namespace metal;
[[stitchable]] half4 custom_pill(float2 position, float2 iResolution, half4 uColor) {
  float2 uv = position / max(iResolution, float2(1.0));
  return (uv.x < 0.5) ? half4(0.0h) : half4(uColor.rgb, 1.0h);
}
)";

  const auto src_bytes = build_msl_source_bytes(kCustomMsl);
  const auto stitch_bytes = build_msl_source_bytes(kStitchableMsl);
  const auto uni_red = build_color_uniform_bytes("uColor", nv::shader_cxx::ColorRgba::rgb(240u, 80u, 40u));
  const auto uni_cyan = build_color_uniform_bytes("uColor", nv::shader_cxx::ColorRgba::rgb(20u, 220u, 240u));

  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NV_TABLE_SHADER_DESC, NV_TABLE_SHADER_DEFAULTS, NV_TABLE_SHADER_WORD_EFFECTS);
  f1.create_nodes({1u, 2u, 3u});
  set_layout(f1, 2u, 64.0f, 64.0f);
  set_layout(f1, 3u, 64.0f, 64.0f);
  f1.define_resource(kSrcRes, nv::shader_cxx::kSourceKind, src_bytes);
  f1.define_resource(kUniRes, nv::shader_cxx::kUniformsKind, uni_red);
  f1.define_resource(kStitchRes, nv::shader_cxx::kSourceKind, stitch_bytes);

  std::array<uint32_t, NV_TABLE_SHADER_WORDS> row{};
  std::copy(std::begin(NV_TABLE_SHADER_DEFAULTS), std::end(NV_TABLE_SHADER_DEFAULTS), row.begin());
  f1.patch(kSlot, 2u,
           set_field(row, NV_TABLE_SHADER_PRESET, NV_SHADER_PRESET_CUSTOM) |
               set_field(row, NV_TABLE_SHADER_SOURCE, kSrcRes) |
               set_field(row, NV_TABLE_SHADER_UNIFORMS, kUniRes) |
               set_field(row, NV_TABLE_SHADER_TIME_S, f32_bits(0.5f)),
           row);
  f1.patch(kSlot, 3u,
           set_field(row, NV_TABLE_SHADER_PRESET, NV_SHADER_PRESET_CUSTOM) |
               set_field(row, NV_TABLE_SHADER_SOURCE, kStitchRes) |
               set_field(row, NV_TABLE_SHADER_UNIFORMS, kUniRes),
           row);
  f1.set_children(1u, {2u, 3u});

  RCTNvMacComponentView *host = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 160, 80)];
  [host registerTablePlugin:nv::shader::apple::make_shader_paint_component()];
  CHECK(submit(host, f1.finish()));

  NvApplePaintHostView *vFrag = (NvApplePaintHostView *)[host nativeViewForNodeId:2u];
  NvApplePaintHostView *vStitch = (NvApplePaintHostView *)[host nativeViewForNodeId:3u];
  CHECK(vFrag != nil && vStitch != nil);
  if (vFrag == nil || vStitch == nil) return;

  NSBitmapImageRep *rep = render_view(vFrag);
  const Rgba8 left = rep_at(rep, 8, 32);
  const Rgba8 mid = rep_at(rep, 32, 32);
  const Rgba8 top_right = rep_at(rep, 54, 12);
  const Rgba8 bot_right = rep_at(rep, 54, 52);
  // Left third must be truly transparent (alpha == 0), never opaque slate (15, 23, 42, 255).
  CHECK(left.a == 0u);
  // Middle third must preserve 50% premultiplied alpha without double-premultiplication or slate fallback.
  CHECK(std::abs(int(mid.a) - 128) <= 3);
  CHECK(std::abs(int(mid.r) - 240) <= 6 && std::abs(int(mid.g) - 80) <= 6 && std::abs(int(mid.b) - 40) <= 6);
  // Top-right must render uColor (240, 80, 40, 255); bottom-right must render iTime=0.5 (0, 128, 230, 255).
  CHECK(std::abs(int(top_right.r) - 240) <= 4 && std::abs(int(top_right.g) - 80) <= 4 &&
        std::abs(int(top_right.b) - 40) <= 4 && top_right.a == 255u);
  CHECK(bot_right.r <= 4u && std::abs(int(bot_right.g) - 128) <= 4 &&
        std::abs(int(bot_right.b) - 230) <= 4 && bot_right.a == 255u);

  // `[[stitchable]]` custom MSL with half4 uniforms also renders with transparent left half.
  NSBitmapImageRep *srep = render_view(vStitch);
  const Rgba8 sleft = rep_at(srep, 10, 32);
  const Rgba8 sright = rep_at(srep, 52, 32);
  CHECK(sleft.a == 0u);
  CHECK(std::abs(int(sright.r) - 240) <= 4 && std::abs(int(sright.g) - 80) <= 4 &&
        std::abs(int(sright.b) - 40) <= 4 && sright.a == 255u);

  // Dirty uniform update swaps red -> cyan on both Metal custom shaders.
  Nv02FrameBuilder f2(2u);
  f2.define_resource(kUniRes, nv::shader_cxx::kUniformsKind, uni_cyan);
  CHECK(submit(host, f2.finish()));
  const Rgba8 updated = rep_at(render_view(vFrag), 54, 12);
  CHECK(std::abs(int(updated.r) - 20) <= 4 && std::abs(int(updated.g) - 220) <= 4 &&
        std::abs(int(updated.b) - 240) <= 4 && updated.a == 255u);

  // Broken MSL must negative-cache and paint transparent (never opaque slate).
  constexpr uint32_t kBrokenRes = 83u;
  const auto broken_bytes = build_msl_source_bytes("fragment float4 broken( { invalid syntax");
  Nv02FrameBuilder f3(3u);
  f3.define_resource(kBrokenRes, nv::shader_cxx::kSourceKind, broken_bytes);
  std::array<uint32_t, NV_TABLE_SHADER_WORDS> broken_row{};
  std::copy(std::begin(NV_TABLE_SHADER_DEFAULTS), std::end(NV_TABLE_SHADER_DEFAULTS), broken_row.begin());
  f3.patch(kSlot, 2u,
           set_field(broken_row, NV_TABLE_SHADER_PRESET, NV_SHADER_PRESET_CUSTOM) |
               set_field(broken_row, NV_TABLE_SHADER_SOURCE, kBrokenRes),
           broken_row);
  CHECK(submit(host, f3.finish()));
  CHECK(rep_at(render_view(vFrag), 32, 32).a == 0u);
  CHECK(rep_at(render_view(vFrag), 32, 32).a == 0u);
}

void test_shader_metal_param_overrides_live() {
  constexpr uint8_t kSlot = 36u;
  constexpr uint32_t kSrcRes = 90u;
  constexpr uint32_t kUniRes = 91u;
  constexpr std::string_view kMsl = R"(
#include <metal_stdlib>
using namespace metal;
struct Uniforms { float4 uColor; float uGain; int uMode; };
fragment float4 fs_ov(float4 pos [[position]], constant Uniforms& u [[buffer(0)]]) {
  float3 c = (u.uMode < 0) ? float3(u.uColor.r * u.uGain, u.uColor.g, u.uColor.b)
                           : float3(u.uColor.r, u.uColor.g * u.uGain, u.uColor.b);
  return float4(clamp(c, 0.0, 1.0), 1.0);
}
)";
  const auto src_bytes = build_msl_source_bytes(kMsl);
  const auto uni_red = build_color_uniform_bytes("uColor", nv::shader_cxx::ColorRgba::rgb(240u, 80u, 40u));

  auto sess = nv::host::RuntimeSession::create(nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION));
  CHECK(sess.has_value());
  if (!sess) return;

  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NV_TABLE_SHADER_DESC, NV_TABLE_SHADER_DEFAULTS, NV_TABLE_SHADER_WORD_EFFECTS);
  f1.create_nodes({1u, 2u});
  set_layout(f1, 2u, 48.0f, 48.0f);
  f1.define_resource(kSrcRes, nv::shader_cxx::kSourceKind, src_bytes);
  f1.define_resource(kUniRes, nv::shader_cxx::kUniformsKind, uni_red);
  std::array<uint32_t, NV_TABLE_SHADER_WORDS> row{};
  std::copy(std::begin(NV_TABLE_SHADER_DEFAULTS), std::end(NV_TABLE_SHADER_DEFAULTS), row.begin());
  f1.patch(kSlot, 2u,
           set_field(row, NV_TABLE_SHADER_PRESET, NV_SHADER_PRESET_CUSTOM) |
               set_field(row, NV_TABLE_SHADER_SOURCE, kSrcRes) |
               set_field(row, NV_TABLE_SHADER_UNIFORMS, kUniRes),
           row);
  f1.set_children(1u, {2u});
  const auto raw_f1 = f1.finish();
  CHECK(sess->submit_nv02(raw_f1) == NV_RUNTIME_OK);
  auto guard = sess->acquire_scene();
  CHECK(guard.has_value());
  if (!guard) return;

  RCTNvMacComponentView *adapter = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 80, 80)];
  NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc]
      initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter
            resources:^NSData *(uint32_t rid, uint64_t expectedKind) {
              if (rid == kSrcRes && expectedKind == nv::shader_cxx::kSourceKind.value)
                return [NSData dataWithBytes:src_bytes.data() length:src_bytes.size()];
              if (rid == kUniRes && expectedKind == nv::shader_cxx::kUniformsKind.value)
                return [NSData dataWithBytes:uni_red.data() length:uni_red.size()];
              return nil;
            }];
  [rec registerTablePlugin:nv::shader::apple::make_shader_paint_component()];

  // Frame 1: authored ShaderUniforms (red: uColor=(240,80,40), uGain=0, uMode=0 -> (240, 0, 40)).
  [rec syncFromScene:guard->reader()];
  NvApplePaintHostView *view = (NvApplePaintHostView *)[rec nativeViewForNodeId:2u];
  CHECK(view != nil);
  if (view == nil) return;
  const Rgba8 p1 = rep_at(render_view(view), 24, 24);
  CHECK(std::abs(int(p1.r) - 240) <= 4 && p1.g <= 4u && std::abs(int(p1.b) - 40) <= 4 && p1.a == 255u);

  const auto i32_f32 = [](int32_t v) noexcept { float f = 0.0f; std::memcpy(&f, &v, sizeof(f)); return f; };
  const uint32_t nid = guard->reader().node_id(2u);
  const auto kColor = nv::shader_cxx::uniform_name_hash("uColor").value;
  const auto kGain = nv::shader_cxx::uniform_name_hash("uGain").value;
  const auto kMode = nv::shader_cxx::uniform_name_hash("uMode").value;
  uint64_t fid = 2u;
  auto sync_overrides = [&](std::vector<NvParamOverride> ovs) {
    std::sort(ovs.begin(), ovs.end(), [](const NvParamOverride &a, const NvParamOverride &b) { return a.key < b.key; });
    NvSceneView v = guard->raw();
    v.frame_id = fid++;
    v.dirty_count = 0u;
    v.dirty_indices = nullptr;
    v.param_overrides = ovs.empty() ? nullptr : ovs.data();
    v.param_override_count = static_cast<uint32_t>(ovs.size());
    auto reader = nv::host::SceneReader::open(&v);
    CHECK(reader.has_value());
    if (reader) [rec syncFromScene:*reader];
  };

  // Frame 2: override uColor, uGain, uMode with ZERO table/resource dirtiness -> live Metal updates!
  const uint64_t rBefore = view.redrawCount;
  sync_overrides({
      NvParamOverride{nid, NV_PARAM_OVERRIDE_COLOR_RGBA, kColor, {0.8f, 0.9f, 0.6f, 1.0f}},
      NvParamOverride{nid, NV_PARAM_OVERRIDE_F32, kGain, {0.5f, 0.0f, 0.0f, 0.0f}},
      NvParamOverride{nid, NV_PARAM_OVERRIDE_I32, kMode, {i32_f32(-5), 0.0f, 0.0f, 0.0f}},
  });
  CHECK(view.redrawCount > rBefore);
  const Rgba8 p2 = rep_at(render_view(view), 24, 24);
  CHECK(std::abs(int(p2.r) - 102) <= 4 && std::abs(int(p2.g) - 230) <= 4 &&
        std::abs(int(p2.b) - 153) <= 4 && p2.a == 255u);

  // Frame 3: identical overrides -> zero spurious redraw!
  const uint64_t rSteady = view.redrawCount;
  sync_overrides({
      NvParamOverride{nid, NV_PARAM_OVERRIDE_COLOR_RGBA, kColor, {0.8f, 0.9f, 0.6f, 1.0f}},
      NvParamOverride{nid, NV_PARAM_OVERRIDE_F32, kGain, {0.5f, 0.0f, 0.0f, 0.0f}},
      NvParamOverride{nid, NV_PARAM_OVERRIDE_I32, kMode, {i32_f32(-5), 0.0f, 0.0f, 0.0f}},
  });
  CHECK(view.redrawCount == rSteady);

  // Frame 4: kind-mismatch I32 override on float4 uColor falls back cleanly to authored red uColor!
  sync_overrides({NvParamOverride{nid, NV_PARAM_OVERRIDE_I32, kColor, {i32_f32(42), 0.0f, 0.0f, 0.0f}}});
  const Rgba8 pMismatch = rep_at(render_view(view), 24, 24);
  CHECK(std::abs(int(pMismatch.r) - 240) <= 4 && pMismatch.g <= 4u && std::abs(int(pMismatch.b) - 40) <= 4);

  // Frame 5: clear overrides -> invalidates and restores authored uColor!
  const uint64_t rBeforeClear = view.redrawCount;
  sync_overrides({});
  CHECK(view.redrawCount > rBeforeClear);
  const Rgba8 pClear = rep_at(render_view(view), 24, 24);
  CHECK(std::abs(int(pClear.r) - 240) <= 4 && pClear.g <= 4u && std::abs(int(pClear.b) - 40) <= 4 && pClear.a == 255u);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_gauge_value_text_narrow_bar_and_ancestor_typography();
    test_date_text_ancestor_typography_extremes_and_live_timer();
    test_charts_all_seven_kinds_log10_dirty_palette_and_malformed();
    test_shader_custom_metal_transparent_and_stitchable();
    test_shader_metal_param_overrides_live();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "macos_paint_components_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos_paint_components_test: all checks passed\n");
  return 0;
}
