// Apple `PaintComponent` parity tests (`nv_macos_paint_components_test`):
// Exercises `toggle`, `gauge`, `progress`, `date-text`, and `charts` plugins through live
// `RCTNvMacComponentView` -> `NvApplePaintHostView` mounting, AppKit `drawRect:` pixel output,
// ancestor typography & child visibility re-sync, 1 Hz live timers, unmount/reuse/prune,
// dirty-resource updates, and all 7 chart kinds + Log10.
#import <AppKit/AppKit.h>
#import <nv/charts/apple/plugin.h>
#import <nv/apple/component_host.h>
#import <nv/date_text/apple/plugin.h>
#import <nv/gauge/apple/plugin.h>
#import <nv/apple/paint_host_view.h>
#import <nv/progress/apple/plugin.h>
#import <nv/toggle/apple/plugin.h>
#import <nv/macos_shell/component_view.h>

#include <nv/charts/model.hpp>
#include <nv/charts/testing/parity.hpp>
#include <nv/date_text/nv_date_text_tables.generated.h>
#include <nv/gauge/nv_gauge_tables.generated.h>
#include <nv/host/nv02_builder.hpp>
#include <nv/host/xxh64.hpp>
#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/toggle/nv_toggle_tables.generated.h>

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

void set_visual_bg(Nv02FrameBuilder &b, uint32_t nid, uint32_t rgba) {
  std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
  std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
  b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), nid,
          set_field(vis, NV_TABLE_VISUAL_BACKGROUND, rgba), vis);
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

void test_toggle_lifecycle_children_and_disabled() {
  constexpr uint8_t kSlot = 30u;
  auto make_row = [](bool checked, bool disabled, uint32_t tint) {
    std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> r{};
    std::copy(std::begin(NV_TABLE_TOGGLE_DEFAULTS), std::end(NV_TABLE_TOGGLE_DEFAULTS), r.begin());
    const uint32_t m = set_field(r, NV_TABLE_TOGGLE_CHECKED, checked ? 1u : 0u) |
                       set_field(r, NV_TABLE_TOGGLE_DISABLED, disabled ? 1u : 0u) |
                       set_field(r, NV_TABLE_TOGGLE_TINT, tint);
    return std::pair{m, r};
  };

  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_DEFAULTS, NV_TABLE_TOGGLE_WORD_EFFECTS);
  f1.create_nodes({1u, 2u, 3u, 4u, 5u, 6u});
  set_layout(f1, 2u, 60.0f, 32.0f);
  set_layout(f1, 3u, 60.0f, 32.0f);
  set_layout(f1, 4u, 60.0f, 32.0f);  // visible child of toggle 3
  set_layout(f1, 5u, 60.0f, 32.0f);
  {
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f1.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 6u,
             set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), lay);
  }
  set_visual_bg(f1, 4u, pack_rgba(15u, 40u, 230u));
  auto [m2, r2] = make_row(true, false, pack_rgba(25u, 210u, 80u));
  auto [m3, r3] = make_row(true, false, pack_rgba(240u, 30u, 30u));
  auto [m5, r5] = make_row(true, true, pack_rgba(240u, 30u, 30u));
  f1.patch(kSlot, 2u, m2, r2);
  f1.patch(kSlot, 3u, m3, r3);
  f1.patch(kSlot, 5u, m5, r5);
  f1.set_children(1u, {2u, 3u, 5u});
  f1.set_children(3u, {4u});
  f1.set_children(5u, {6u});

  auto plugin = nv::toggle::apple::make_toggle_paint_component();
  RCTNvMacComponentView *host = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
  [host registerTablePlugin:plugin];
  CHECK(submit(host, f1.finish()));

  NvApplePaintHostView *v2 = (NvApplePaintHostView *)[host nativeViewForNodeId:2u];
  NvApplePaintHostView *v3 = (NvApplePaintHostView *)[host nativeViewForNodeId:3u];
  NvApplePaintHostView *v5 = (NvApplePaintHostView *)[host nativeViewForNodeId:5u];
  CHECK([v2 isKindOfClass:[NvApplePaintHostView class]] && v2.hasPaintPayload);
  CHECK([v3 isKindOfClass:[NvApplePaintHostView class]] && !v3.hasPaintPayload);  // deferred to visible child 4!
  CHECK([v5 isKindOfClass:[NvApplePaintHostView class]] && v5.hasPaintPayload);   // InputKind::Hidden ignored!
  if (!v2 || !v3 || !v5) return;

  NSBitmapImageRep *rep2 = render_view(v2);
  CHECK(rep_at(rep2, 15, 16).g > 170u && rep_at(rep2, 43, 16).r > 230u);
  // Disabled checked toggle 5 has attenuated track alpha (~127)
  NSBitmapImageRep *rep5 = render_view(v5);
  const Rgba8 disTrack = rep_at(rep5, 15, 16);
  CHECK(disTrack.a > 80u && disTrack.a < 170u);

  // Frame 2: toggle child 4 to `display: none` WITHOUT touching toggle 3's row -> must re-sync & paint red capsule!
  Nv02FrameBuilder f2(2u);
  set_layout(f2, 4u, 60.0f, 32.0f, NV_DISPLAY_NONE);
  CHECK(submit(host, f2.finish()));
  CHECK(v3.hasPaintPayload);
  NSBitmapImageRep *rep3 = render_view(v3);
  CHECK(rep_at(rep3, 15, 16).r > 180u && rep_at(rep3, 15, 16).b < 60u);

  // Frame 3: unmount node 2 -> removed; Frame 4: reuse new node 7 -> mounts cleanly; Frame 8 (non-incremental gap): prune!
  Nv02FrameBuilder f3(3u);
  f3.set_children(1u, {3u, 5u});
  f3.remove_nodes({2u});
  CHECK(submit(host, f3.finish()));
  CHECK([host nativeViewForNodeId:2u] == nil && !plugin->has_payload(2u));

  Nv02FrameBuilder f4(4u);
  f4.create_nodes({7u});
  set_layout(f4, 7u, 60.0f, 32.0f);
  f4.patch(kSlot, 7u, m2, r2);
  f4.set_children(1u, {3u, 5u, 7u});
  CHECK(submit(host, f4.finish()));
  CHECK([host nativeViewForNodeId:7u] != nil && plugin->has_payload(7u));

  // Non-incremental frame gap (frame 4 -> 8) removing node 5 -> `prune_inactive_primary_nodes` cleans plugin state!
  Nv02FrameBuilder f8(8u);
  f8.set_children(1u, {3u, 7u});
  f8.remove_nodes({5u});
  CHECK(submit(host, f8.finish()));
  CHECK([host nativeViewForNodeId:5u] == nil && !plugin->has_payload(5u));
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

void test_progress_determinate_countdown_degenerate_and_live_timer() {
  using nv::progress::apple::compute_progress_fraction;
  CHECK(compute_progress_fraction(std::numeric_limits<float>::quiet_NaN(), 1.0f, false, false, 0, 0, 0).value_or(-1.0) == 0.0);
  CHECK(compute_progress_fraction(0.5f, 0.0f, false, false, 0, 0, 0).value_or(-1.0) == 0.0);
  CHECK(compute_progress_fraction(0.5f, -2.0f, false, false, 0, 0, 0).value_or(-1.0) == 0.0);
  CHECK(compute_progress_fraction(0.25f, 1.0f, false, true, 0, 0, 0).value_or(-1.0) == 0.75);

  constexpr uint8_t kSlot = 32u;
  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables();
  declare_mod_table(f1, kSlot, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_DEFAULTS, NV_TABLE_PROGRESS_WORD_EFFECTS);
  f1.create_nodes({1u, 2u, 3u, 4u});
  set_layout(f1, 2u, 100.0f, 12.0f);  // determinate 50%
  set_layout(f1, 3u, 100.0f, 12.0f);  // counts_down timer [1000..1100] at 1025 -> 75%
  set_layout(f1, 4u, 4.0f, 10.0f);    // narrow 4x10 untinted bar inheriting ancestor color
  set_typo(f1, 1u, pack_rgba(30u, 110u, 240u));

  std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> det{};
  std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), det.begin());
  f1.patch(kSlot, 2u,
           set_field(det, NV_TABLE_PROGRESS_VALUE, f32_bits(0.5f)) |
               set_field(det, NV_TABLE_PROGRESS_TOTAL, f32_bits(1.0f)) |
               set_field(det, NV_TABLE_PROGRESS_TINT, pack_rgba(25u, 210u, 80u)),
           det);

  std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> cd{};
  std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), cd.begin());
  set_i64_field(cd, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
  set_i64_field(cd, NV_TABLE_PROGRESS_TIMER_END_S, 1100);
  const uint32_t cdMask = (1u << NV_TABLE_PROGRESS_TIMER_START_S.word) |
                          (1u << (NV_TABLE_PROGRESS_TIMER_START_S.word + 1u)) |
                          (1u << NV_TABLE_PROGRESS_TIMER_END_S.word) |
                          (1u << (NV_TABLE_PROGRESS_TIMER_END_S.word + 1u)) |
                          set_field(cd, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u) |
                          set_field(cd, NV_TABLE_PROGRESS_TINT, pack_rgba(235u, 45u, 45u));
  f1.patch(kSlot, 3u, cdMask, cd);

  std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> nar{};
  std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), nar.begin());
  f1.patch(kSlot, 4u, set_field(nar, NV_TABLE_PROGRESS_VALUE, f32_bits(1.0f)) | set_field(nar, NV_TABLE_PROGRESS_TOTAL, f32_bits(1.0f)), nar);
  f1.set_children(1u, {2u, 3u, 4u});

  RCTNvMacComponentView *host = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 200, 100)];
  [host registerTablePlugin:nv::progress::apple::make_progress_paint_component(1025)];
  CHECK(submit(host, f1.finish()));

  NvApplePaintHostView *vDet = (NvApplePaintHostView *)[host nativeViewForNodeId:2u];
  NvApplePaintHostView *vCd = (NvApplePaintHostView *)[host nativeViewForNodeId:3u];
  NvApplePaintHostView *vNar = (NvApplePaintHostView *)[host nativeViewForNodeId:4u];
  CHECK(vDet && vCd && vNar);
  if (!vDet || !vCd || !vNar) return;

  NSBitmapImageRep *detRep = render_view(vDet);
  CHECK(rep_at(detRep, 25, 6).g > 170u && rep_at(detRep, 80, 6).a < 100u);
  NSBitmapImageRep *cdRep = render_view(vCd);
  CHECK(rep_at(cdRep, 65, 6).r > 180u && rep_at(cdRep, 90, 6).a < 100u);
  NSBitmapImageRep *narRep = render_view(vNar);
  CHECK(rep_at(narRep, 1, 5).b > 170u);

  // Live 1 Hz timer check with `fixed_now_s = std::nullopt`
  const int64_t now_s = static_cast<int64_t>(std::time(nullptr));
  Nv02FrameBuilder fl(1u);
  fl.declare_core_tables();
  declare_mod_table(fl, kSlot, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_DEFAULTS, NV_TABLE_PROGRESS_WORD_EFFECTS);
  fl.create_nodes({1u, 2u});
  set_layout(fl, 2u, 100.0f, 12.0f);
  set_i64_field(cd, NV_TABLE_PROGRESS_TIMER_START_S, now_s - 10);
  set_i64_field(cd, NV_TABLE_PROGRESS_TIMER_END_S, now_s + 60);
  fl.patch(kSlot, 2u, cdMask, cd);
  fl.set_children(1u, {2u});
  RCTNvMacComponentView *liveHost = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 120, 40)];
  [liveHost registerTablePlugin:nv::progress::apple::make_progress_paint_component()];
  CHECK(submit(liveHost, fl.finish()));
  NvApplePaintHostView *liveView = (NvApplePaintHostView *)[liveHost nativeViewForNodeId:2u];
  const uint64_t beforeTick = liveView.redrawCount;
  [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:1.2]];
  CHECK(liveView.redrawCount > beforeTick);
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

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_toggle_lifecycle_children_and_disabled();
    test_gauge_value_text_narrow_bar_and_ancestor_typography();
    test_progress_determinate_countdown_degenerate_and_live_timer();
    test_date_text_ancestor_typography_extremes_and_live_timer();
    test_charts_all_seven_kinds_log10_dirty_palette_and_malformed();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "macos_paint_components_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos_paint_components_test: all checks passed\n");
  return 0;
}
