// Apple `PaintComponent` parity tests (`nve_macos_paint_components_test`):
// Exercises `toggle`, `gauge`, `progress`, `date-text`, and `charts` plugins through live
// `RCTNveMacComponentView` -> `NveApplePaintHostView` mounting, AppKit `drawRect:` pixel output,
// dirty-resource updates, and hostile/degenerate inputs.
#import <AppKit/AppKit.h>
#import "NveAppleChartsPlugin.h"
#import "NveAppleComponentHost.h"
#import "NveAppleDateTextPlugin.h"
#import "NveAppleGaugePlugin.h"
#import "NveApplePaintHostView.h"
#import "NveAppleProgressPlugin.h"
#import "NveAppleTogglePlugin.h"
#import "RCTNveMacComponentView.h"

#include <nve/charts/chart_model.hpp>
#include <nve/date_text/nve_date_text_tables.generated.h>
#include <nve/gauge/nve_gauge_tables.generated.h>
#include <nve/host/nve2_builder.hpp>
#include <nve/host/xxh64.hpp>
#include <nve/progress/nve_progress_tables.generated.h>
#include <nve/toggle/nve_toggle_tables.generated.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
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

using nve::host::Key64;
using nve::host::Nve2FrameBuilder;
using nve::host::set_field;

namespace {

struct Rgba8 { uint8_t r, g, b, a; };

uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 255u) noexcept {
  return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
         (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
}

uint32_t f32_bits(float v) noexcept {
  uint32_t bits = 0u;
  std::memcpy(&bits, &v, sizeof(bits));
  return bits;
}

void set_i64_field(std::span<uint32_t> row, const NveFieldSpec &spec, int64_t v) noexcept {
  const uint64_t u = static_cast<uint64_t>(v);
  row[spec.word] = static_cast<uint32_t>(u & 0xFFFFFFFFu);
  row[spec.word + 1u] = static_cast<uint32_t>(u >> 32u);
}

template <size_t N>
void declare_mod_table(Nve2FrameBuilder &b, uint8_t slot, const NveTableDesc &desc,
                       const uint32_t (&defaults)[N], const uint8_t (&effects)[N]) {
  b.declare({Key64{desc.key}, Key64{desc.schema_hash}, slot, true, desc.flags,
             std::span<const uint32_t>(defaults, N), std::span<const uint8_t>(effects, N),
             desc.str_words, desc.resource_words, std::string_view(desc.name, desc.name_len),
             desc.realization_priority});
}

void set_layout_size(Nve2FrameBuilder &b, uint32_t nid, float w, float h) {
  std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> lay{};
  std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), lay.begin());
  const uint32_t mask = set_field(lay, NVE_TABLE_LAYOUT_WIDTH, f32_bits(w)) |
                        set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, f32_bits(h));
  b.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_LAYOUT_KEY}), nid, mask, lay);
}

NSBitmapImageRep *render_view(NSView *view) {
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:static_cast<NSInteger>(view.bounds.size.width)
                                                                  pixelsHigh:static_cast<NSInteger>(view.bounds.size.height)
                                                               bitsPerSample:8
                                                             samplesPerPixel:4
                                                                    hasAlpha:YES
                                                                    isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace
                                                                 bytesPerRow:0
                                                                bitsPerPixel:0];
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

std::vector<uint8_t> build_chart_spec(nve::charts::ChartKind kind, uint32_t flags, uint32_t op_count,
                                      const std::vector<uint32_t> &ops) {
  std::vector<uint32_t> body{
      static_cast<uint32_t>(kind), flags, 0u, 1u, 1u, f32_bits(0.0f), f32_bits(100.0f),
  };
  body.insert(body.end(), ops.begin(), ops.end());
  const std::vector<uint8_t> body_bytes = pack_words(body);
  const uint64_t digest = nve::host::xxh64(body_bytes, 0u);
  std::vector<uint32_t> all{op_count, static_cast<uint32_t>(digest & 0xFFFFFFFFu),
                            static_cast<uint32_t>(digest >> 32u)};
  all.insert(all.end(), body.begin(), body.end());
  return pack_words(all);
}

void test_toggle_live_mount_and_pixels() {
  constexpr uint8_t kSlot = 30u;
  Nve2FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NVE_TABLE_TOGGLE_DESC, NVE_TABLE_TOGGLE_DEFAULTS, NVE_TABLE_TOGGLE_WORD_EFFECTS);
  f1.create_nodes({1u, 2u});
  set_layout_size(f1, 2u, 60.0f, 32.0f);
  std::array<uint32_t, NVE_TABLE_TOGGLE_WORDS> row{};
  std::copy(std::begin(NVE_TABLE_TOGGLE_DEFAULTS), std::end(NVE_TABLE_TOGGLE_DEFAULTS), row.begin());
  const uint32_t mask = set_field(row, NVE_TABLE_TOGGLE_CHECKED, 1u) |
                        set_field(row, NVE_TABLE_TOGGLE_TINT, pack_rgba(25u, 210u, 80u));
  f1.patch(kSlot, 2u, mask, row);
  f1.set_children(1u, {2u});
  const std::vector<uint8_t> raw1 = f1.finish();

  RCTNveMacComponentView *host = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 100)];
  [host registerTablePlugin:nve::toggle::apple::make_toggle_paint_component()];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);

  NSView *mounted = [host nativeViewForNodeId:2u];
  CHECK([mounted isKindOfClass:[NveApplePaintHostView class]]);
  if (![mounted isKindOfClass:[NveApplePaintHostView class]]) return;
  NveApplePaintHostView *view = (NveApplePaintHostView *)mounted;
  CHECK(view.hasPaintPayload && view.redrawCount == 1u);

  NSBitmapImageRep *rep = render_view(view);
  const Rgba8 leftTrack = rep_at(rep, 15, 16);
  CHECK(leftTrack.g > 170u && leftTrack.r < 70u && leftTrack.a > 220u);
  const Rgba8 rightThumb = rep_at(rep, 43, 16);
  CHECK(rightThumb.r > 230u && rightThumb.g > 230u && rightThumb.b > 230u);

  // Flip to unchecked: 1 redraw, thumb moves to left.
  Nve2FrameBuilder f2(2u);
  f2.patch(kSlot, 2u, set_field(row, NVE_TABLE_TOGGLE_CHECKED, 0u), row);
  const std::vector<uint8_t> raw2 = f2.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw2.data() length:raw2.size()]]);
  CHECK(view.redrawCount == 2u);
  NSBitmapImageRep *repOff = render_view(view);
  const Rgba8 leftThumb = rep_at(repOff, 17, 16);
  CHECK(leftThumb.r > 230u && leftThumb.g > 230u && leftThumb.b > 230u);
}

void test_gauge_live_mount_and_pixels() {
  CHECK(nve::gauge::apple::normalize_gauge(0.5f, 0.0f, 1.0f) == 0.5);
  CHECK(nve::gauge::apple::normalize_gauge(std::numeric_limits<float>::quiet_NaN(), 0.0f, 1.0f) == 0.0);
  CHECK(nve::gauge::apple::normalize_gauge(5.0f, 10.0f, 5.0f) == 0.0);

  constexpr uint8_t kSlot = 31u;
  Nve2FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NVE_TABLE_GAUGE_DESC, NVE_TABLE_GAUGE_DEFAULTS, NVE_TABLE_GAUGE_WORD_EFFECTS);
  f1.create_nodes({1u, 2u, 3u});
  set_layout_size(f1, 2u, 60.0f, 60.0f);
  set_layout_size(f1, 3u, 80.0f, 12.0f);

  std::array<uint32_t, NVE_TABLE_GAUGE_WORDS> circ{};
  std::copy(std::begin(NVE_TABLE_GAUGE_DEFAULTS), std::end(NVE_TABLE_GAUGE_DEFAULTS), circ.begin());
  f1.patch(kSlot, 2u,
           set_field(circ, NVE_TABLE_GAUGE_VALUE, f32_bits(0.5f)) |
               set_field(circ, NVE_TABLE_GAUGE_STYLE, NVE_GAUGE_STYLE_CIRCULAR) |
               set_field(circ, NVE_TABLE_GAUGE_TINT, pack_rgba(235u, 45u, 45u)),
           circ);

  std::array<uint32_t, NVE_TABLE_GAUGE_WORDS> lin{};
  std::copy(std::begin(NVE_TABLE_GAUGE_DEFAULTS), std::end(NVE_TABLE_GAUGE_DEFAULTS), lin.begin());
  f1.patch(kSlot, 3u,
           set_field(lin, NVE_TABLE_GAUGE_VALUE, f32_bits(0.5f)) |
               set_field(lin, NVE_TABLE_GAUGE_STYLE, NVE_GAUGE_STYLE_LINEAR) |
               set_field(lin, NVE_TABLE_GAUGE_TINT, pack_rgba(25u, 130u, 240u)),
           lin);
  f1.set_children(1u, {2u, 3u});
  const std::vector<uint8_t> raw1 = f1.finish();

  RCTNveMacComponentView *host = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
  [host registerTablePlugin:nve::gauge::apple::make_gauge_paint_component()];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);

  NSView *circView = [host nativeViewForNodeId:2u];
  NSView *linView = [host nativeViewForNodeId:3u];
  CHECK([circView isKindOfClass:[NveApplePaintHostView class]]);
  CHECK([linView isKindOfClass:[NveApplePaintHostView class]]);
  if (![circView isKindOfClass:[NveApplePaintHostView class]] || ![linView isKindOfClass:[NveApplePaintHostView class]]) return;

  NSBitmapImageRep *circRep = render_view(circView);
  const Rgba8 rightArc = rep_at(circRep, 56, 30);
  CHECK(rightArc.r > 180u && rightArc.a > 200u);
  const Rgba8 leftTrack = rep_at(circRep, 4, 30);
  CHECK(leftTrack.a > 15u && leftTrack.a < 120u);

  NSBitmapImageRep *linRep = render_view(linView);
  const Rgba8 filled = rep_at(linRep, 15, 6);
  CHECK(filled.b > 190u && filled.a > 220u);
  const Rgba8 unfilled = rep_at(linRep, 65, 6);
  CHECK(unfilled.a > 15u && unfilled.a < 100u);
}

void test_progress_live_mount_and_pixels() {
  constexpr uint8_t kSlot = 32u;
  Nve2FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NVE_TABLE_PROGRESS_DESC, NVE_TABLE_PROGRESS_DEFAULTS, NVE_TABLE_PROGRESS_WORD_EFFECTS);
  f1.create_nodes({1u, 2u, 3u});
  set_layout_size(f1, 2u, 100.0f, 12.0f);
  set_layout_size(f1, 3u, 100.0f, 12.0f);

  std::array<uint32_t, NVE_TABLE_PROGRESS_WORDS> timerRow{};
  std::copy(std::begin(NVE_TABLE_PROGRESS_DEFAULTS), std::end(NVE_TABLE_PROGRESS_DEFAULTS), timerRow.begin());
  set_i64_field(timerRow, NVE_TABLE_PROGRESS_TIMER_START_S, 1000);
  set_i64_field(timerRow, NVE_TABLE_PROGRESS_TIMER_END_S, 1100);
  const uint32_t tmMask = (1u << NVE_TABLE_PROGRESS_TIMER_START_S.word) |
                          (1u << (NVE_TABLE_PROGRESS_TIMER_START_S.word + 1u)) |
                          (1u << NVE_TABLE_PROGRESS_TIMER_END_S.word) |
                          (1u << (NVE_TABLE_PROGRESS_TIMER_END_S.word + 1u)) |
                          set_field(timerRow, NVE_TABLE_PROGRESS_TINT, pack_rgba(235u, 45u, 45u));
  f1.patch(kSlot, 2u, tmMask, timerRow);

  std::array<uint32_t, NVE_TABLE_PROGRESS_WORDS> indetRow{};
  std::copy(std::begin(NVE_TABLE_PROGRESS_DEFAULTS), std::end(NVE_TABLE_PROGRESS_DEFAULTS), indetRow.begin());
  f1.patch(kSlot, 3u,
           set_field(indetRow, NVE_TABLE_PROGRESS_INDETERMINATE, 1u) |
               set_field(indetRow, NVE_TABLE_PROGRESS_TINT, pack_rgba(30u, 200u, 110u)),
           indetRow);
  f1.set_children(1u, {2u, 3u});
  const std::vector<uint8_t> raw1 = f1.finish();

  RCTNveMacComponentView *host = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 100)];
  [host registerTablePlugin:nve::progress::apple::make_progress_paint_component(1025)];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);

  NSView *tmView = [host nativeViewForNodeId:2u];
  NSView *inView = [host nativeViewForNodeId:3u];
  CHECK([tmView isKindOfClass:[NveApplePaintHostView class]]);
  CHECK([inView isKindOfClass:[NveApplePaintHostView class]]);
  if (![tmView isKindOfClass:[NveApplePaintHostView class]] || ![inView isKindOfClass:[NveApplePaintHostView class]]) return;

  // Timer 25% filled on left
  NSBitmapImageRep *tmRep = render_view(tmView);
  CHECK(rep_at(tmRep, 10, 6).r > 180u && rep_at(tmRep, 10, 6).a > 220u);
  CHECK(rep_at(tmRep, 50, 6).a < 100u);

  // Indeterminate centered capsule (32.5..67.5)
  NSBitmapImageRep *inRep = render_view(inView);
  CHECK(rep_at(inRep, 10, 6).a < 100u);
  CHECK(rep_at(inRep, 50, 6).g > 160u && rep_at(inRep, 50, 6).a > 220u);
  CHECK(rep_at(inRep, 90, 6).a < 100u);
}

void test_date_text_formatting_and_live_mount() {
  using nve::date_text::apple::format_date_text;
  CHECK(format_date_text(1000, 1095, NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN, "--", 1030) == "1:05");
  CHECK(format_date_text(1000, 1095, NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN, "--", 2000) == "0:00");
  CHECK(format_date_text(1000, 0, NVE_DATE_TEXT_MODE_TIMER, "--", 4665) == "1:01:05");
  CHECK(format_date_text(0, 1300, NVE_DATE_TEXT_MODE_RELATIVE, "", 1000) == "5m");
  CHECK(format_date_text(0, 1300, NVE_DATE_TEXT_MODE_OFFSET, "", 1000) == "+5m");
  CHECK(format_date_text(0, 700, NVE_DATE_TEXT_MODE_OFFSET, "", 1000) == "-5m");
  CHECK(format_date_text(0, 1000, NVE_DATE_TEXT_MODE_OFFSET, "", 1000) == "now");
  CHECK(format_date_text(0, 1709215509, NVE_DATE_TEXT_MODE_TIME, "", 0) == "14:05");
  CHECK(format_date_text(0, 1709215509, NVE_DATE_TEXT_MODE_DATE, "", 0) == "2024-02-29");
  CHECK(format_date_text(0, 0, NVE_DATE_TEXT_MODE_TIMER, "Idle", 1000) == "Idle");

  constexpr uint8_t kSlot = 33u;
  Nve2FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NVE_TABLE_DATE_TEXT_DESC, NVE_TABLE_DATE_TEXT_DEFAULTS, NVE_TABLE_DATE_TEXT_WORD_EFFECTS);
  f1.create_nodes({1u, 2u});
  set_layout_size(f1, 2u, 100.0f, 36.0f);

  std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> typo{};
  std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), typo.begin());
  const uint32_t tMask = set_field(typo, NVE_TABLE_TYPOGRAPHY_COLOR, pack_rgba(220u, 40u, 200u)) |
                         set_field(typo, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, f32_bits(20.0f));
  typo[0] |= (1u << NVE_TABLE_TYPOGRAPHY_COLOR.explicit_bit) | (1u << NVE_TABLE_TYPOGRAPHY_FONT_SIZE.explicit_bit);
  f1.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_TYPOGRAPHY_KEY}), 2u, tMask | 1u, typo);

  std::array<uint32_t, NVE_TABLE_DATE_TEXT_WORDS> dt{};
  std::copy(std::begin(NVE_TABLE_DATE_TEXT_DEFAULTS), std::end(NVE_TABLE_DATE_TEXT_DEFAULTS), dt.begin());
  set_i64_field(dt, NVE_TABLE_DATE_TEXT_START_EPOCH_S, 1000);
  set_i64_field(dt, NVE_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1095);
  const uint32_t dtMask = 0x1Fu | set_field(dt, NVE_TABLE_DATE_TEXT_MODE, NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN);
  f1.patch(kSlot, 2u, dtMask, dt);
  f1.set_string(kSlot, 2u, static_cast<uint8_t>(NVE_TABLE_DATE_TEXT_FALLBACK.word), "0:00");
  f1.set_children(1u, {2u});
  const std::vector<uint8_t> raw1 = f1.finish();

  RCTNveMacComponentView *host = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 80)];
  [host registerTablePlugin:nve::date_text::apple::make_date_text_paint_component(1030)];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);

  NSView *view = [host nativeViewForNodeId:2u];
  CHECK([view isKindOfClass:[NveApplePaintHostView class]]);
  if (![view isKindOfClass:[NveApplePaintHostView class]]) return;
  NSBitmapImageRep *rep = render_view(view);
  int magentaGlyphs = 0;
  for (int y = 0; y < 36; ++y) {
    for (int x = 0; x < 100; ++x) {
      const Rgba8 p = rep_at(rep, x, y);
      if (p.a > 100u && p.r > 120u && p.b > 100u && p.g < 90u) ++magentaGlyphs;
    }
  }
  CHECK(magentaGlyphs > 20);
}

void test_charts_live_mount_dirty_palette_and_malformed_spec() {
  constexpr uint8_t kSlot = 34u;
  constexpr uint32_t kSpecRes = 70u;
  constexpr uint32_t kPalRes = 71u;

  std::vector<uint32_t> ops;
  ops.insert(ops.end(), {2u, 0u, 0u, 0u});  // SeriesMeta
  push_str_words(ops, "CPU");
  ops.insert(ops.end(), {3u, 0u, f32_bits(0.0f), f32_bits(90.0f)});  // DataPoint
  push_str_words(ops, "A");
  ops.insert(ops.end(), {3u, 0u, f32_bits(1.0f), f32_bits(60.0f)});
  push_str_words(ops, "B");
  const std::vector<uint8_t> specBytes = build_chart_spec(nve::charts::ChartKind::Bar, 0u, 3u, ops);

  const std::vector<uint8_t> palMagenta = pack_words({
      pack_rgba(10u, 12u, 16u), pack_rgba(24u, 24u, 28u), pack_rgba(80u, 80u, 90u, 80u), pack_rgba(120u, 120u, 130u),
      pack_rgba(240u, 240u, 245u), pack_rgba(160u, 160u, 170u), pack_rgba(56u, 189u, 248u), pack_rgba(245u, 158u, 11u),
      pack_rgba(230u, 30u, 210u), pack_rgba(52u, 211u, 153u), pack_rgba(251u, 191u, 36u), pack_rgba(167u, 139u, 250u),
      pack_rgba(251u, 113u, 133u), pack_rgba(148u, 163u, 184u),
  });
  const std::vector<uint8_t> palGreen = pack_words({
      pack_rgba(10u, 12u, 16u), pack_rgba(24u, 24u, 28u), pack_rgba(80u, 80u, 90u, 80u), pack_rgba(120u, 120u, 130u),
      pack_rgba(240u, 240u, 245u), pack_rgba(160u, 160u, 170u), pack_rgba(56u, 189u, 248u), pack_rgba(245u, 158u, 11u),
      pack_rgba(20u, 225u, 80u), pack_rgba(52u, 211u, 153u), pack_rgba(251u, 191u, 36u), pack_rgba(167u, 139u, 250u),
      pack_rgba(251u, 113u, 133u), pack_rgba(148u, 163u, 184u),
  });

  Nve2FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NVE_TABLE_CHART_DESC, NVE_TABLE_CHART_DEFAULTS, NVE_TABLE_CHART_WORD_EFFECTS);
  f1.create_nodes({1u, 2u});
  set_layout_size(f1, 2u, 140.0f, 90.0f);
  f1.define_resource(kSpecRes, nve::charts::kChartSpecKind, specBytes);
  f1.define_resource(kPalRes, nve::charts::kChartPaletteKind, palMagenta);

  std::array<uint32_t, NVE_TABLE_CHART_WORDS> row{};
  std::copy(std::begin(NVE_TABLE_CHART_DEFAULTS), std::end(NVE_TABLE_CHART_DEFAULTS), row.begin());
  f1.patch(kSlot, 2u,
           set_field(row, NVE_TABLE_CHART_SPEC, kSpecRes) | set_field(row, NVE_TABLE_CHART_PALETTE, kPalRes), row);
  f1.set_children(1u, {2u});
  const std::vector<uint8_t> raw1 = f1.finish();

  RCTNveMacComponentView *host = [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
  [host registerTablePlugin:nve::charts::apple::make_charts_paint_component()];
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw1.data() length:raw1.size()]]);

  NSView *mounted = [host nativeViewForNodeId:2u];
  CHECK([mounted isKindOfClass:[NveApplePaintHostView class]]);
  if (![mounted isKindOfClass:[NveApplePaintHostView class]]) return;
  NveApplePaintHostView *view = (NveApplePaintHostView *)mounted;
  CHECK(view.hasPaintPayload && view.redrawCount == 1u && view.paintPayloadLength == specBytes.size());

  NSBitmapImageRep *rep1 = render_view(view);
  int magenta = 0;
  for (int y = 0; y < 90; ++y) {
    for (int x = 0; x < 140; ++x) {
      const Rgba8 p = rep_at(rep1, x, y);
      if (p.a > 200u && p.r > 180u && p.b > 160u && p.g < 70u) ++magenta;
    }
  }
  CHECK(magenta > 400);

  // Redefine palette resource in-place while row is clean -> triggers 1 redraw with green bars!
  Nve2FrameBuilder f2(2u);
  f2.define_resource(kPalRes, nve::charts::kChartPaletteKind, palGreen);
  const std::vector<uint8_t> raw2 = f2.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw2.data() length:raw2.size()]]);
  CHECK(view.redrawCount == 2u);
  NSBitmapImageRep *rep2 = render_view(view);
  int green = 0;
  for (int y = 0; y < 90; ++y) {
    for (int x = 0; x < 140; ++x) {
      const Rgba8 p = rep_at(rep2, x, y);
      if (p.a > 200u && p.g > 180u && p.r < 70u) ++green;
    }
  }
  CHECK(green > 400);

  // Corrupt spec hash in-place -> hasPaintPayload becomes NO and draws 0 pixels.
  std::vector<uint8_t> badSpec = specBytes;
  badSpec[4] ^= 0xFFu;
  Nve2FrameBuilder f3(3u);
  f3.define_resource(kSpecRes, nve::charts::kChartSpecKind, badSpec);
  const std::vector<uint8_t> raw3 = f3.finish();
  CHECK([host.nveHost submitNve2Frame:[NSData dataWithBytes:raw3.data() length:raw3.size()]]);
  CHECK(!view.hasPaintPayload && view.redrawCount == 3u);
  NSBitmapImageRep *rep3 = render_view(view);
  CHECK(rep_at(rep3, 70, 45).a == 0u);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_toggle_live_mount_and_pixels();
    test_gauge_live_mount_and_pixels();
    test_progress_live_mount_and_pixels();
    test_date_text_formatting_and_live_mount();
    test_charts_live_mount_dirty_palette_and_malformed_spec();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "macos_paint_components_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos_paint_components_test: all checks passed\n");
  return 0;
}
