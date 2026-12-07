// Standalone Apple (`nv::progress_apple`) plugin verification:
// - Real `NSProgressIndicator` mounted for determinate (`NSProgressIndicatorStyleBar`,
//   `indeterminate == NO`, `minValue == 0.0`, `maxValue == 1.0`, `doubleValue == fraction`,
//   `displayedWhenStopped == YES`), degenerate `NaN`/`total <= 0`, `counts_down`, timer-interval
//   evaluation (`Progress::fraction_at` parity via `<nv/progress/paint_state.hpp>`), and non-doubled
//   `Visual::opacity`.
// - Indeterminate toggle + subtag swap (`0 <-> 1`): `indeterminate == YES`, clears stale
//   `accessibilityValue` (never sticky!), and pauses animation automatically when hidden
//   (`display: none` / `hidden = YES`) or detached from a window (`viewDidMoveToWindow`).
// - Visual children deferral (`subtag 2`): mounts `NvAppleContainerView` when visual children exist
//   and swaps dynamically on child `display: none` toggle.
// - Live 1 Hz timer updates `doubleValue` for active timer-interval progress indicators.

#import <nv/progress/apple/plugin.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/paint_state.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <ctime>
#include <limits>
#include <vector>

@interface NSProgressIndicator (NvProgressPluginTesting)
@property (nonatomic, assign, readonly) BOOL nvAnimating;
@end

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kProgressSlot = 24u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

void set_i64_field(std::span<uint32_t> row, const NvFieldSpec &spec, int64_t v) noexcept {
  const uint64_t u = static_cast<uint64_t>(v);
  row[spec.word] = static_cast<uint32_t>(u & 0xFFFFFFFFu);
  row[spec.word + 1u] = static_cast<uint32_t>(u >> 32u);
}

void declare_tables_with_progress(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_PROGRESS_KEY},
      Key64{NV_TABLE_PROGRESS_SCHEMA_HASH},
      kProgressSlot,
      NV_TABLE_PROGRESS_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_PROGRESS_FLAGS),
      NV_TABLE_PROGRESS_DEFAULTS,
      NV_TABLE_PROGRESS_WORD_EFFECTS,
      NV_TABLE_PROGRESS_STR_WORDS,
      NV_TABLE_PROGRESS_RESOURCE_WORDS,
      NV_TABLE_PROGRESS_NAME,
      static_cast<uint8_t>(NV_TABLE_PROGRESS_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_progress_view(std::optional<int64_t> fixed_now_s = std::nullopt) {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::progress::apple::make_progress_view_component(fixed_now_s)];
  return v;
}

void test_determinate_timer_countdown_degenerate_and_opacity() {
  // Parity check for shared `<nv/progress/paint_state.hpp>` fraction math.
  EXPECT(nv::progress::compute_fraction(std::numeric_limits<float>::quiet_NaN(), 1.0f, false, false, 0, 0, 0).value_or(-1.0f) == 0.0f);
  EXPECT(nv::progress::compute_fraction(0.5f, 0.0f, false, false, 0, 0, 0).value_or(-1.0f) == 0.0f);
  EXPECT(nv::progress::compute_fraction(0.25f, 1.0f, false, true, 0, 0, 0).value_or(-1.0f) == 0.75f);

  Nv02FrameBuilder b(1u);
  declare_tables_with_progress(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u});

  // Node 2: Determinate 35/100, opacity=0.6.
  {
    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> row{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_PROGRESS_VALUE, f32_bits(35.0f)) |
                       set_field(row, NV_TABLE_PROGRESS_TOTAL, f32_bits(100.0f));
    b.patch(kProgressSlot, 2u, m, row);

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.6f)), vis);
  }

  // Node 3: Timer interval [1000..1100], counts_down=true at fixed_now=1025 -> 0.75.
  {
    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> row{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), row.begin());
    set_i64_field(row, NV_TABLE_PROGRESS_TIMER_START_S, 1000);
    set_i64_field(row, NV_TABLE_PROGRESS_TIMER_END_S, 1100);
    const uint32_t m = (1u << NV_TABLE_PROGRESS_TIMER_START_S.word) |
                       (1u << (NV_TABLE_PROGRESS_TIMER_START_S.word + 1u)) |
                       (1u << NV_TABLE_PROGRESS_TIMER_END_S.word) |
                       (1u << (NV_TABLE_PROGRESS_TIMER_END_S.word + 1u)) |
                       set_field(row, NV_TABLE_PROGRESS_COUNTS_DOWN, 1u);
    b.patch(kProgressSlot, 3u, m, row);
  }

  // Node 4: Degenerate NaN / negative total -> clamped to 0.0.
  {
    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> row{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_PROGRESS_VALUE, f32_bits(std::numeric_limits<float>::quiet_NaN())) |
                       set_field(row, NV_TABLE_PROGRESS_TOTAL, f32_bits(-5.0f));
    b.patch(kProgressSlot, 4u, m, row);
  }

  // Node 5: Indeterminate -> subtag 1, accessibilityValue == nil.
  {
    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> row{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), row.begin());
    b.patch(kProgressSlot, 5u, set_field(row, NV_TABLE_PROGRESS_INDETERMINATE, 1u), row);
  }

  b.set_children(1u, {2u, 3u, 4u, 5u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_progress_view(1025);
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSProgressIndicator *p2 = (NSProgressIndicator *)[v nativeViewForNodeId:2u];
  EXPECT([p2 isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(!p2.indeterminate);
  EXPECT(p2.style == NSProgressIndicatorStyleBar);
  EXPECT(p2.displayedWhenStopped == YES);
  EXPECT(p2.minValue == 0.0 && p2.maxValue == 1.0);
  EXPECT(std::abs(p2.doubleValue - 0.35) < 0.005);
  EXPECT(std::abs(p2.layer.opacity - 0.6f) < 0.02f);
  EXPECT(std::abs(p2.alphaValue - 1.0) < 0.01);  // never double-applied on alphaValue
  EXPECT([p2.accessibilityRole isEqualToString:NSAccessibilityProgressIndicatorRole]);
  EXPECT([p2.accessibilityValue isKindOfClass:[NSNumber class]]);
  EXPECT(std::abs([(NSNumber *)p2.accessibilityValue doubleValue] - 0.35) < 0.005);

  NSProgressIndicator *p3 = (NSProgressIndicator *)[v nativeViewForNodeId:3u];
  EXPECT([p3 isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(!p3.indeterminate);
  EXPECT(std::abs(p3.doubleValue - 0.75) < 0.005);

  NSProgressIndicator *p4 = (NSProgressIndicator *)[v nativeViewForNodeId:4u];
  EXPECT([p4 isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(!p4.indeterminate);
  EXPECT(p4.doubleValue == 0.0);

  NSProgressIndicator *p5 = (NSProgressIndicator *)[v nativeViewForNodeId:5u];
  EXPECT([p5 isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(p5.indeterminate == YES);
  EXPECT(p5.accessibilityValue == nil);
  EXPECT(!p5.nvAnimating);  // not attached to a window yet -> animation paused!
}

void test_indeterminate_subtag_swap_animation_pause_and_child_deferral() {
  RCTNvMacComponentView *v = make_progress_view(1050);
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 240.0, 160.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 240.0, 160.0);
  window.contentView = v;

  auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };

  // Frame 1: node 2 determinate (0.5), node 3 indeterminate, node 4 has display:none child 5.
  {
    Nv02FrameBuilder f1(1u);
    declare_tables_with_progress(f1);
    f1.create_nodes({1u, 2u, 3u, 4u, 5u});

    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r2{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r2.begin());
    f1.patch(kProgressSlot, 2u, set_field(r2, NV_TABLE_PROGRESS_VALUE, f32_bits(0.5f)), r2);

    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r3{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r3.begin());
    f1.patch(kProgressSlot, 3u, set_field(r3, NV_TABLE_PROGRESS_INDETERMINATE, 1u), r3);

    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r4{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r4.begin());
    f1.patch(kProgressSlot, 4u, set_field(r4, NV_TABLE_PROGRESS_VALUE, f32_bits(0.8f)), r4);

    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f1.patch(slot(NV_TABLE_LAYOUT_KEY), 5u, set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), lay);

    f1.set_children(4u, {5u});
    f1.set_children(1u, {2u, 3u, 4u});
    const std::vector<uint8_t> raw = f1.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }

  NSProgressIndicator *p2Before = (NSProgressIndicator *)[v nativeViewForNodeId:2u];
  EXPECT([p2Before isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(!p2Before.indeterminate);
  EXPECT(std::abs(p2Before.doubleValue - 0.5) < 0.005);
  EXPECT(p2Before.accessibilityValue != nil);

  // Node 3 is indeterminate and visible in a window -> animating!
  NSProgressIndicator *p3 = (NSProgressIndicator *)[v nativeViewForNodeId:3u];
  EXPECT([p3 isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(p3.indeterminate);
  EXPECT(p3.nvAnimating == YES);

  // Hide node 3 via display:none -> animation MUST pause!
  {
    Nv02FrameBuilder f2(2u);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f2.patch(slot(NV_TABLE_LAYOUT_KEY), 3u, set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), lay);
    const std::vector<uint8_t> raw = f2.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(p3.hidden == YES);
  EXPECT(p3.nvAnimating == NO);

  // Unhide node 3 -> animation resumes!
  {
    Nv02FrameBuilder f3(3u);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f3.patch(slot(NV_TABLE_LAYOUT_KEY), 3u, set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX), lay);
    const std::vector<uint8_t> raw = f3.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(p3.hidden == NO);
  EXPECT(p3.nvAnimating == YES);

  // Flip node 2 from determinate (subtag 0) -> indeterminate (subtag 1): view swaps & clears accessibilityValue!
  {
    Nv02FrameBuilder f4(4u);
    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r2{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r2.begin());
    f4.patch(kProgressSlot, 2u, set_field(r2, NV_TABLE_PROGRESS_INDETERMINATE, 1u), r2);
    const std::vector<uint8_t> raw = f4.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  NSProgressIndicator *p2AfterIndet = (NSProgressIndicator *)[v nativeViewForNodeId:2u];
  EXPECT([p2AfterIndet isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(p2AfterIndet != p2Before);  // subtag 0 -> 1 swapped native view
  EXPECT(p2AfterIndet.indeterminate == YES);
  EXPECT(p2AfterIndet.nvAnimating == YES);
  EXPECT(p2AfterIndet.accessibilityValue == nil);

  // Flip node 2 back to determinate (subtag 1 -> 0): stops animation and restores value!
  {
    Nv02FrameBuilder f5(5u);
    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r2{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r2.begin());
    const uint32_t m = set_field(r2, NV_TABLE_PROGRESS_INDETERMINATE, 0u) |
                       set_field(r2, NV_TABLE_PROGRESS_VALUE, f32_bits(0.9f));
    f5.patch(kProgressSlot, 2u, m, r2);
    const std::vector<uint8_t> raw = f5.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  NSProgressIndicator *p2Back = (NSProgressIndicator *)[v nativeViewForNodeId:2u];
  EXPECT([p2Back isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(p2Back != p2AfterIndet);
  EXPECT(!p2Back.indeterminate);
  EXPECT(!p2AfterIndet.nvAnimating);  // old view stopped cleanly on destroy_view
  EXPECT(std::abs(p2Back.doubleValue - 0.9) < 0.005);

  // Node 4: hidden child -> NSProgressIndicator; show child -> NvAppleContainerView; re-hide -> NSProgressIndicator.
  NSView *p4Init = [v nativeViewForNodeId:4u];
  EXPECT([p4Init isKindOfClass:[NSProgressIndicator class]]);

  {
    Nv02FrameBuilder f6(6u);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f6.patch(slot(NV_TABLE_LAYOUT_KEY), 5u, set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX), lay);
    const std::vector<uint8_t> raw = f6.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  NSView *p4Container = [v nativeViewForNodeId:4u];
  EXPECT([p4Container isKindOfClass:[NvAppleContainerView class]]);
  NSView *child5 = [v nativeViewForNodeId:5u];
  EXPECT(child5 != nil && child5.superview == p4Container);

  {
    Nv02FrameBuilder f7(7u);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f7.patch(slot(NV_TABLE_LAYOUT_KEY), 5u, set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), lay);
    const std::vector<uint8_t> raw = f7.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  NSView *p4Restored = [v nativeViewForNodeId:4u];
  EXPECT([p4Restored isKindOfClass:[NSProgressIndicator class]]);

  // Node 6 (parent container) wraps indeterminate node 7: toggling ancestor display:none must pause/resume animation!
  {
    Nv02FrameBuilder f8(8u);
    f8.create_nodes({6u, 7u});
    std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r7{};
    std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r7.begin());
    f8.patch(kProgressSlot, 7u, set_field(r7, NV_TABLE_PROGRESS_INDETERMINATE, 1u), r7);
    f8.set_children(6u, {7u});
    f8.set_children(1u, {2u, 3u, 4u, 6u});
    const std::vector<uint8_t> raw = f8.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  NSProgressIndicator *p7 = (NSProgressIndicator *)[v nativeViewForNodeId:7u];
  EXPECT([p7 isKindOfClass:[NSProgressIndicator class]]);
  EXPECT(p7.nvAnimating == YES);

  {
    Nv02FrameBuilder f9(9u);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f9.patch(slot(NV_TABLE_LAYOUT_KEY), 6u, set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), lay);
    const std::vector<uint8_t> raw = f9.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(p7.isHiddenOrHasHiddenAncestor == YES);
  EXPECT(p7.nvAnimating == NO);

  {
    Nv02FrameBuilder f10(10u);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    f10.patch(slot(NV_TABLE_LAYOUT_KEY), 6u, set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX), lay);
    const std::vector<uint8_t> raw = f10.finish();
    EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);
  }
  EXPECT(p7.isHiddenOrHasHiddenAncestor == NO);
  EXPECT(p7.nvAnimating == YES);

  // Detaching from window pauses animation on node 3 and node 7 immediately!
  window.contentView = nil;
  EXPECT(p3.nvAnimating == NO);
  EXPECT(p7.nvAnimating == NO);
  [v.nvHost clearNativeNodeViews];
}

void test_live_timer_interval_advances_and_prunes_completed_safely() {
  const int64_t now_s = static_cast<int64_t>(std::time(nullptr));
  Nv02FrameBuilder b(1u);
  declare_tables_with_progress(b);
  b.create_nodes({1u, 2u, 3u});

  // Node 2: completes at now_s + 1 -> pruned via stop_timer_for inside LiveNodeTicker::on_tick()!
  std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r2{};
  std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r2.begin());
  set_i64_field(r2, NV_TABLE_PROGRESS_TIMER_START_S, now_s - 4);
  set_i64_field(r2, NV_TABLE_PROGRESS_TIMER_END_S, now_s + 1);
  const uint32_t m = (1u << NV_TABLE_PROGRESS_TIMER_START_S.word) |
                     (1u << (NV_TABLE_PROGRESS_TIMER_START_S.word + 1u)) |
                     (1u << NV_TABLE_PROGRESS_TIMER_END_S.word) |
                     (1u << (NV_TABLE_PROGRESS_TIMER_END_S.word + 1u));
  b.patch(kProgressSlot, 2u, m, r2);

  // Node 3: still active across the tick -> must advance cleanly alongside node 2's pruning!
  std::array<uint32_t, NV_TABLE_PROGRESS_WORDS> r3{};
  std::copy(std::begin(NV_TABLE_PROGRESS_DEFAULTS), std::end(NV_TABLE_PROGRESS_DEFAULTS), r3.begin());
  set_i64_field(r3, NV_TABLE_PROGRESS_TIMER_START_S, now_s - 2);
  set_i64_field(r3, NV_TABLE_PROGRESS_TIMER_END_S, now_s + 8);
  b.patch(kProgressSlot, 3u, m, r3);
  b.set_children(1u, {2u, 3u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_progress_view(std::nullopt);
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 200.0, 60.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 200.0, 60.0);
  window.contentView = v;
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSProgressIndicator *p2 = (NSProgressIndicator *)[v nativeViewForNodeId:2u];
  NSProgressIndicator *p3 = (NSProgressIndicator *)[v nativeViewForNodeId:3u];
  EXPECT([p2 isKindOfClass:[NSProgressIndicator class]]);
  EXPECT([p3 isKindOfClass:[NSProgressIndicator class]]);
  const double initial3 = p3.doubleValue;
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:1.35]];
  EXPECT(std::abs(p2.doubleValue - 1.0) < 0.005);
  EXPECT(p3.doubleValue > initial3);

  [v.nvHost clearNativeNodeViews];
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_determinate_timer_countdown_degenerate_and_opacity();
    test_indeterminate_subtag_swap_animation_pause_and_child_deferral();
    test_live_timer_interval_advances_and_prunes_completed_safely();
    std::printf("apple_progress_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
