// CoreText cache lifecycle, preallocation, secure input and VoiceOver.
#include "text_fixture.hpp"
#include <nv/generated/nv_view_prealloc_policy.generated.h>
#include <nv/host/clock.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#import <nv/text_input/apple/plugin.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <nv/apple/support.h>

#include <chrono>

@interface NvTestNilFactoryAdapter : NSObject <NvAppleComponentViewAdapter>
@property (nonatomic, strong) NSView *root;
@property (nonatomic, assign) BOOL returnNil;
@property (nonatomic, assign) NSUInteger destroyCount;
@end

@implementation NvTestNilFactoryAdapter
- (instancetype)init {
  if ((self = [super init])) _root = [[NSView alloc] initWithFrame:NSZeroRect];
  return self;
}
- (NvPlatformView *)nvHostRootView { return _root; }
- (void)nvEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload { (void)eventName; (void)payload; }
- (NvPlatformView *)nvCreateNativeViewForNode:(const nv::apple::NodeView &)node {
  (void)node;
  return _returnNil ? nil : [[NSView alloc] initWithFrame:NSZeroRect];
}
- (void)nvUpdateNativeView:(NvPlatformView *)view forNode:(const nv::apple::NodeView &)node { (void)view; (void)node; }
- (void)nvWillDestroyNativeView:(NvPlatformView *)view forNodeId:(uint32_t)nodeId { (void)view; (void)nodeId; ++_destroyCount; }
@end

namespace {

void check_sensitive_input_cache_isolation() {
  [NvAppleTextLayout clearSharedCache];
  [NvAppleTextLayout resetCacheStats];

  // Mounting and drawing a secure password input via the text-input plugin must never touch shared text layout caches.
  constexpr uint8_t kTextInputSlot = 20u;
  RCTNvMacComponentView *view = macos_test::make_view();
  [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  Nv02FrameBuilder b(1u);
  b.declare_core_tables()
      .declare({Key64{NV_TABLE_TEXT_INPUT_KEY}, Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH}, kTextInputSlot,
                NV_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
                NV_TABLE_TEXT_INPUT_DEFAULTS, NV_TABLE_TEXT_INPUT_WORD_EFFECTS, NV_TABLE_TEXT_INPUT_STR_WORDS,
                NV_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nv.text_input",
                static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)})
      .create_nodes({1u, 2u});
  std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> inp{};
  std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), inp.begin());
  b.patch(kTextInputSlot, 2u,
          set_field(inp, NV_TABLE_TEXT_INPUT_SECURE, 1u) |
              set_field(inp, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_PASSWORD),
          inp);
  b.set_string(kTextInputSlot, 2u, NV_TABLE_TEXT_INPUT_VALUE.word, "hunter2-never-cache");
  b.set_children(1u, {2u});
  const std::vector<uint8_t> frame = b.finish();
  CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);
  (void)render_view(view);

  uint64_t hits = 0, misses = 0;
  NSUInteger entries = 0;
  [NvAppleTextLayout getCacheStatsHits:&hits misses:&misses entries:&entries];
  CHECK(hits == 0u && misses == 0u && entries == 0u);
}

void check_memory_pressure_and_dynamic_type_invalidation() {
  constexpr uint8_t kTextInputSlot = 20u;
  constexpr uint32_t kText = 2u, kInput = 3u, kOverlay = 4u, kModalText = 5u, kModalInput = 6u;
  auto core_slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };

  RCTNvMacComponentView *view = macos_test::make_view();
  [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  Nv02FrameBuilder b(1u);
  b.declare_core_tables()
      .declare({Key64{NV_TABLE_TEXT_INPUT_KEY}, Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH}, kTextInputSlot,
                NV_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
                NV_TABLE_TEXT_INPUT_DEFAULTS, NV_TABLE_TEXT_INPUT_WORD_EFFECTS, NV_TABLE_TEXT_INPUT_STR_WORDS,
                NV_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nv.text_input",
                static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)})
      .create_nodes({1u, kText, kInput, kOverlay, kModalText, kModalInput});
  b.set_string(core_slot(NV_TABLE_TEXT_KEY), kText, NV_TABLE_TEXT_TEXT.word, "Mounted headline");
  b.set_string(core_slot(NV_TABLE_TEXT_KEY), kModalText, NV_TABLE_TEXT_TEXT.word, "Modal headline");
  for (const uint32_t field : {kInput, kModalInput}) {
    std::array<uint32_t, NV_TABLE_TEXT_INPUT_WORDS> inp{};
    std::copy(std::begin(NV_TABLE_TEXT_INPUT_DEFAULTS), std::end(NV_TABLE_TEXT_INPUT_DEFAULTS), inp.begin());
    b.patch(kTextInputSlot, field, 0u, inp);
    b.set_string(kTextInputSlot, field, NV_TABLE_TEXT_INPUT_VALUE.word, "Draft");
  }
  std::array<uint32_t, NV_TABLE_OVERLAY_WORDS> ov{};
  std::copy(std::begin(NV_TABLE_OVERLAY_DEFAULTS), std::end(NV_TABLE_OVERLAY_DEFAULTS), ov.begin());
  b.patch(core_slot(NV_TABLE_OVERLAY_KEY), kOverlay,
          set_field(ov, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM) |
              set_field(ov, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL),
          ov);
  b.set_children(1u, {kText, kInput, kOverlay});
  b.set_children(kOverlay, {kModalText, kModalInput});
  const std::vector<uint8_t> frame = b.finish();
  CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);

  NSUInteger entries = 0;
  [NvAppleTextLayout getCacheStatsHits:nullptr misses:nullptr entries:&entries];
  CHECK(entries > 0u);

  const uint64_t genBeforePressure = [NvAppleTextLayout cacheGeneration];
  [view.nvHost notifyMemoryPressure:NV_MEMORY_PRESSURE_CRITICAL];
  [NvAppleTextLayout getCacheStatsHits:nullptr misses:nullptr entries:&entries];
  CHECK(entries == 0u);
  CHECK([NvAppleTextLayout cacheGeneration] > genBeforePressure);

  // Re-populate cache via draw, then trigger live Dynamic Type invalidation and verify measured
  // text metrics reflect a scaled font size after cache eviction.
  (void)render_view(view);
  const NvTextRun smallRun = run_for("Mounted headline", 14.0f, 400u, 0.0f);
  const NvTextRun scaledRun = run_for("Mounted headline", 21.0f, 400u, 0.0f);
  const Measured beforeScale =
      measure(paragraph("Mounted headline", &smallRun, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NO_WRAP), INFINITY);
  const uint64_t genBeforeDt = [NvAppleTextLayout cacheGeneration];
  [view.nvHost invalidateForDynamicTypeChange];
  CHECK([NvAppleTextLayout cacheGeneration] > genBeforeDt);
  const Measured afterScale =
      measure(paragraph("Mounted headline", &scaledRun, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NO_WRAP), INFINITY);
  CHECK(afterScale.width > beforeScale.width * 1.25);
  CHECK(afterScale.height > beforeScale.height * 1.25);
  CHECK([view nativeViewForNodeId:kText] != nil);
  CHECK([view nativeViewForNodeId:kInput] != nil);
  CHECK([view nativeViewForNodeId:kModalText] != nil);
  CHECK([view nativeViewForNodeId:kModalInput] != nil);
  (void)render_view(view);
}

void pump_default_runloop_once() {
  // Attach a short-lived timer and a one-shot `kCFRunLoopAfterWaiting` observer so
  // `CFRunLoopRunInMode` executes at most one `kCFRunLoopBeforeWaiting` idle cycle.
  CFRunLoopObserverRef stopAfterWait = CFRunLoopObserverCreateWithHandler(
      kCFAllocatorDefault, kCFRunLoopAfterWaiting, false, 0,
      ^(CFRunLoopObserverRef, CFRunLoopActivity) { CFRunLoopStop(CFRunLoopGetMain()); });
  CFRunLoopTimerRef timer = CFRunLoopTimerCreateWithHandler(
      kCFAllocatorDefault, CFAbsoluteTimeGetCurrent() + 0.001, 0.0, 0, 0, ^(CFRunLoopTimerRef) {});
  CFRunLoopAddObserver(CFRunLoopGetMain(), stopAfterWait, kCFRunLoopDefaultMode);
  CFRunLoopAddTimer(CFRunLoopGetMain(), timer, kCFRunLoopDefaultMode);
  CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.005, false);
  CFRunLoopRemoveTimer(CFRunLoopGetMain(), timer, kCFRunLoopDefaultMode);
  CFRunLoopRemoveObserver(CFRunLoopGetMain(), stopAfterWait, kCFRunLoopDefaultMode);
  CFRelease(timer);
  CFRelease(stopAfterWait);
}

void check_coretext_prewarm_and_idle_view_prealloc() {
  constexpr NSUInteger kExpectedPoolTotal =
      NV_PREALLOC_MAX_CONTAINERS + NV_PREALLOC_MAX_TEXTS + NV_PREALLOC_MAX_SCROLLS;
  constexpr uint32_t kMaxSlice = NV_PREALLOC_MAX_ITEMS_PER_SLICE;

  // 1. User-initiated-QoS CoreText prewarm is idempotent and completes off the main thread.
  nv::apple::prewarm_text_stack_async();
  nv::apple::prewarm_text_stack_async();
  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
  while (!nv::apple::is_text_stack_prewarmed() && std::chrono::steady_clock::now() < deadline) {
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
  CHECK(nv::apple::is_text_stack_prewarmed());

  // 2. Real CFRunLoopObserver on kCFRunLoopDefaultMode fills the pool up to policy budget & auto-disarms.
  RCTNvMacComponentView *view = macos_test::make_view();
  for (int i = 0; i < 64 && [view.nvHost preallocPoolCount] < kExpectedPoolTotal; ++i) {
    const NSUInteger before = [view.nvHost preallocPoolCount];
    pump_default_runloop_once();
    const NSUInteger delta = [view.nvHost preallocPoolCount] - before;
    CHECK(delta <= kMaxSlice);
  }
  CHECK([view.nvHost preallocPoolCount] == kExpectedPoolTotal);
  CHECK([view.nvHost runIdlePreallocSlice] == 0u);

  // 3. Reconciling new Container + static Text + selectable Text + Scroll nodes acquires all four
  //    from the unified prealloc pool (`NvAppleStaticTextView` for both static and selectable text).
  auto core_slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
  constexpr uint32_t kBox = 2u, kStaticText = 3u, kScroll = 4u, kSelectableText = 5u;
  Nv02FrameBuilder b(1u);
  b.declare_core_tables().create_nodes({1u, kBox, kStaticText, kScroll, kSelectableText});
  b.set_string(core_slot(NV_TABLE_TEXT_KEY), kStaticText, NV_TABLE_TEXT_TEXT.word, "Pooled static text");
  b.set_string(core_slot(NV_TABLE_TEXT_KEY), kSelectableText, NV_TABLE_TEXT_TEXT.word, "Selectable text");
  std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> ty{};
  std::copy(std::begin(NV_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NV_TABLE_TYPOGRAPHY_DEFAULTS), ty.begin());
  b.patch(core_slot(NV_TABLE_TYPOGRAPHY_KEY), kSelectableText,
          set_field(ty, NV_TABLE_TYPOGRAPHY_USER_SELECT, NV_USER_SELECT_TEXT), ty);
  std::array<uint32_t, NV_TABLE_SCROLL_WORDS> sc{};
  std::copy(std::begin(NV_TABLE_SCROLL_DEFAULTS), std::end(NV_TABLE_SCROLL_DEFAULTS), sc.begin());
  b.patch(core_slot(NV_TABLE_SCROLL_KEY), kScroll,
          set_field(sc, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL), sc);
  b.set_children(1u, {kBox, kStaticText, kScroll, kSelectableText});
  const std::vector<uint8_t> frame = b.finish();
  CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);
  CHECK([view.nvHost preallocPoolCount] == kExpectedPoolTotal - 4u);
  CHECK([view nativeViewForNodeId:kBox] != nil);
  CHECK([[view nativeViewForNodeId:kStaticText] isKindOfClass:[NvAppleStaticTextView class]]);
  CHECK(![(NvAppleStaticTextView *)[view nativeViewForNodeId:kStaticText] nvSelectable]);
  CHECK([[view nativeViewForNodeId:kSelectableText] isKindOfClass:[NvAppleStaticTextView class]]);
  CHECK([(NvAppleStaticTextView *)[view nativeViewForNodeId:kSelectableText] nvSelectable]);
  CHECK([(NvAppleStaticTextView *)[view nativeViewForNodeId:kSelectableText] nvActiveSelectionEditor] == nil);
  NSView *scrollView = [view nativeViewForNodeId:kScroll];
  CHECK([scrollView isKindOfClass:[NSScrollView class]]);
  NSView *doc = ((NSScrollView *)scrollView).documentView;
  CHECK([doc isKindOfClass:[NvAppleContainerView class]] && ((NvAppleContainerView *)doc).nvNodeId == kScroll);

  // 4. Memory pressure (including off-thread delivery) drains and pauses until resumed;
  //    resuming re-arms the CFRunLoopObserver and refills on default-mode idle turns.
  dispatch_semaphore_t done = dispatch_semaphore_create(0);
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
    [view.nvHost notifyMemoryPressure:NV_MEMORY_PRESSURE_CRITICAL];
    dispatch_semaphore_signal(done);
  });
  dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
  __block BOOL pressureDrained = NO;
  dispatch_async(dispatch_get_main_queue(), ^{ pressureDrained = YES; });
  for (int i = 0; i < 64 && !pressureDrained; ++i) pump_default_runloop_once();
  CHECK(pressureDrained);
  CHECK([view.nvHost preallocPoolCount] == 0u);
  CHECK([view.nvHost runIdlePreallocSlice] == 0u);

  [view.nvHost resumePreallocAfterMemoryPressure];
  pump_default_runloop_once();
  CHECK([view.nvHost preallocPoolCount] >= 1u);

  // 5. clearNativeNodeViews drains pool AND disarms observer (prepareForRecycle safety).
  [view.nvHost clearNativeNodeViews];
  CHECK([view.nvHost preallocPoolCount] == 0u);
  pump_default_runloop_once();
  CHECK([view.nvHost preallocPoolCount] == 0u);

  // 6. Frame-slack gating, overrun cooldown, nil-factory disarm, and reconciler dealloc drain.
  {
    NvTestNilFactoryAdapter *adapter = [NvTestNilFactoryAdapter new];
    @autoreleasepool {
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:adapter
                                                                          resources:^NSData *(uint32_t, uint64_t) { return nil; }];
      constexpr uint64_t kBudget = 16'666'666u;
      const uint64_t now = nv::host::steady_now_ns();
      BOOL failed = NO;
      // Tight slack: frame started 15ms ago -> only 1.67ms left < min_idle_slack_ns -> allocates 0.
      CHECK([rec preallocateIdleViewsWithBudgetNs:kBudget
                                 lastFrameStartNs:now - 15'000'000u
                                   lastFrameEndNs:now - 1'000'000u
                                    factoryFailed:&failed] == 0u);
      CHECK(!failed);
      // Overrun frame (20ms duration ended 1ms ago) -> cooldown blocks allocation.
      CHECK([rec preallocateIdleViewsWithBudgetNs:kBudget
                                 lastFrameStartNs:now - 21'000'000u
                                   lastFrameEndNs:now - 1'000'000u
                                    factoryFailed:&failed] == 0u);
      CHECK(!failed);
      // Genuine idle -> allocates capped slice.
      const uint32_t n = [rec preallocateIdleViewsWithBudgetNs:kBudget
                                              lastFrameStartNs:0u
                                                lastFrameEndNs:0u
                                                 factoryFailed:&failed];
      CHECK(n >= 1u && n <= kMaxSlice);
      CHECK(!failed);
      // Nil-returning factory reports `factoryFailed = YES` so host disarms instead of spinning.
      adapter.returnNil = YES;
      CHECK([rec preallocateIdleViewsWithBudgetNs:kBudget
                                 lastFrameStartNs:0u
                                   lastFrameEndNs:0u
                                    factoryFailed:&failed] == 0u);
      CHECK(failed);
      CHECK(rec.preallocPoolCount == n);
    }
    // Reconciler dealloc drained pooled views and notified `nvWillDestroyNativeView:forNodeId:`.
    CHECK(adapter.destroyCount >= 1u);
  }

  // 7. Same-frame view recycling: unmounting styled Container + Text and mounting new default
  //    Container + Text in the same frame reuses the exact view instances with zero stale state.
  {
    RCTNvMacComponentView *rv = macos_test::make_view();
    constexpr uint32_t kBoxA = 2u, kTxtA = 3u, kBoxB = 4u, kTxtB = 5u;
    auto f32_bits = [](float f) { uint32_t bits = 0u; std::memcpy(&bits, &f, sizeof bits); return bits; };
    Nv02FrameBuilder fa(1u);
    fa.declare_core_tables().create_nodes({1u, kBoxA, kTxtA});
    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    fa.patch(core_slot(NV_TABLE_VISUAL_KEY), kBoxA,
             set_field(vis, NV_TABLE_VISUAL_BACKGROUND, 0xFFFF0000u) |
                 set_field(vis, NV_TABLE_VISUAL_BORDER_COLOR, 0xFF00FF00u) |
                 set_field(vis, NV_TABLE_VISUAL_BORDER_WIDTH, f32_bits(3.0f)) |
                 set_field(vis, NV_TABLE_VISUAL_BORDER_RADIUS, f32_bits(12.0f)) |
                 set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.5f)),
             vis);
    std::array<uint32_t, NV_TABLE_ACCESSIBILITY_WORDS> a11y{};
    std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    fa.patch(core_slot(NV_TABLE_ACCESSIBILITY_KEY), kBoxA,
             set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON), a11y);
    fa.set_string(core_slot(NV_TABLE_ACCESSIBILITY_KEY), kBoxA, NV_TABLE_ACCESSIBILITY_LABEL.word, "Stale Button");
    fa.set_string(core_slot(NV_TABLE_TEXT_KEY), kTxtA, NV_TABLE_TEXT_TEXT.word, "Page A Text");
    fa.set_children(1u, {kBoxA, kTxtA});
    const std::vector<uint8_t> bytesA = fa.finish();
    CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:bytesA.data() length:bytesA.size()]]);
    NSView *boxA = [rv nativeViewForNodeId:kBoxA];
    NSView *txtA = [rv nativeViewForNodeId:kTxtA];
    CHECK(boxA != nil && txtA != nil && boxA.accessibilityElement == YES);

    // Frame 2: remove Page A nodes and mount Page B default nodes in the same frame.
    Nv02FrameBuilder fb(2u);
    fb.remove_nodes({kBoxA, kTxtA}).create_nodes({kBoxB, kTxtB});
    fb.set_string(core_slot(NV_TABLE_TEXT_KEY), kTxtB, NV_TABLE_TEXT_TEXT.word, "Page B Text");
    fb.set_children(1u, {kBoxB, kTxtB});
    const std::vector<uint8_t> bytesB = fb.finish();
    CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:bytesB.data() length:bytesB.size()]]);
    NSView *boxB = [rv nativeViewForNodeId:kBoxB];
    NSView *txtB = [rv nativeViewForNodeId:kTxtB];
    CHECK(boxB == boxA);
    CHECK(txtB == txtA);
    CHECK([txtB isKindOfClass:[NvAppleStaticTextView class]]);
    CHECK([txtB.accessibilityRole isEqualToString:NSAccessibilityStaticTextRole]);
    CHECK([txtB.accessibilityValue isEqual:@"Page B Text"]);
    CHECK(boxB.layer.backgroundColor == nil);
    CHECK(boxB.layer.borderWidth == 0.0);
    CHECK(boxB.layer.cornerRadius == 0.0);
    CHECK(std::fabs(boxB.layer.opacity - 1.0f) < 1e-4f);
    CHECK(boxB.accessibilityElement == NO);
    CHECK(boxB.accessibilityLabel == nil);

    // Unmount Page B -> views sit in recycle pool until memory pressure drains them.
    Nv02FrameBuilder fc(3u);
    fc.remove_nodes({kBoxB, kTxtB});
    fc.set_children(1u, {});
    const std::vector<uint8_t> bytesC = fc.finish();
    CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:bytesC.data() length:bytesC.size()]]);
    CHECK([rv.nvHost preallocPoolCount] >= 2u);
    [rv.nvHost notifyMemoryPressure:NV_MEMORY_PRESSURE_CRITICAL];
    CHECK([rv.nvHost preallocPoolCount] == 0u);
    [rv.nvHost teardownSession];
  }

  // 7b. Unified selectable text (`NvAppleStaticTextView` + lazy window-shared selection editor):
  //     begins selection on demand, transfers cleanly across views, clamps on text shrink, clears
  //     on Esc / recycle, and reuses the exact pooled view instance with zero stale state.
  {
    NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                styleMask:NSWindowStyleMaskTitled
                                                  backing:NSBackingStoreBuffered
                                                    defer:NO];
    win.releasedWhenClosed = NO;
    RCTNvMacComponentView *rv = macos_test::make_view();
    win.contentView = rv;
    constexpr uint32_t kSelA = 2u, kSelB = 3u, kStaticB = 4u;
    Nv02FrameBuilder fa(1u);
    fa.declare_core_tables().create_nodes({1u, kSelA});
    fa.set_string(core_slot(NV_TABLE_TEXT_KEY), kSelA, NV_TABLE_TEXT_TEXT.word, "Page A Selectable");
    std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> tyA{};
    std::copy(std::begin(NV_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NV_TABLE_TYPOGRAPHY_DEFAULTS), tyA.begin());
    fa.patch(core_slot(NV_TABLE_TYPOGRAPHY_KEY), kSelA,
             set_field(tyA, NV_TABLE_TYPOGRAPHY_USER_SELECT, NV_USER_SELECT_TEXT) |
                 set_field(tyA, NV_TABLE_TYPOGRAPHY_MAX_LINES, 2u) |
                 set_field(tyA, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, NV_TEXT_DECORATION_OVERLINE),
             tyA);
    fa.set_children(1u, {kSelA});
    const std::vector<uint8_t> bytesA = fa.finish();
    CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:bytesA.data() length:bytesA.size()]]);
    NSView *selAView = [rv nativeViewForNodeId:kSelA];
    CHECK([selAView isKindOfClass:[NvAppleStaticTextView class]]);
    NvAppleStaticTextView *selA = (NvAppleStaticTextView *)selAView;
    CHECK(selA.nvMaxLines == 2u);
    CHECK([selA.attributedStringValue attribute:@"nv.text.deco" atIndex:0u effectiveRange:nullptr] != nil);
    CHECK(selA.nvSelectable == YES);
    CHECK(selA.nvActiveSelectionEditor == nil);
    // Lazily attach the window's shared selection editor and verify VoiceOver + selection clamping.
    NSTextView *editor = [selA nvBeginTextSelection];
    CHECK(editor != nil && selA.nvActiveSelectionEditor == editor);
    editor.selectedRange = NSMakeRange(0, 4);
    CHECK([selA.accessibilitySelectedText isEqualToString:@"Page"]);
    CHECK(NSEqualRanges(selA.accessibilitySelectedTextRange, NSMakeRange(0, 4)));
    // Live text shrink clamps selectedRange safely without throwing.
    selA.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Hi"];
    CHECK(NSMaxRange(editor.selectedRange) <= 2u);

    // Frame 2: unmount kSelA, mount new selectable kSelB + non-selectable kStaticB.
    Nv02FrameBuilder fb(2u);
    fb.remove_nodes({kSelA}).create_nodes({kSelB, kStaticB});
    fb.set_string(core_slot(NV_TABLE_TEXT_KEY), kSelB, NV_TABLE_TEXT_TEXT.word, "Page B Selectable");
    fb.set_string(core_slot(NV_TABLE_TEXT_KEY), kStaticB, NV_TABLE_TEXT_TEXT.word, "Page B Static");
    std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> tyB{};
    std::copy(std::begin(NV_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NV_TABLE_TYPOGRAPHY_DEFAULTS), tyB.begin());
    fb.patch(core_slot(NV_TABLE_TYPOGRAPHY_KEY), kSelB,
             set_field(tyB, NV_TABLE_TYPOGRAPHY_USER_SELECT, NV_USER_SELECT_TEXT), tyB);
    fb.set_children(1u, {kSelB, kStaticB});
    const std::vector<uint8_t> bytesB = fb.finish();
    CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:bytesB.data() length:bytesB.size()]]);
    NSView *selBView = [rv nativeViewForNodeId:kSelB];
    NSView *staticBView = [rv nativeViewForNodeId:kStaticB];
    CHECK(selBView == selAView);
    CHECK([staticBView isKindOfClass:[NvAppleStaticTextView class]]);
    NvAppleStaticTextView *selB = (NvAppleStaticTextView *)selBView;
    CHECK(selB.nvMaxLines == 0u);
    CHECK([selB.attributedStringValue attribute:@"nv.text.deco" atIndex:0u effectiveRange:nullptr] == nil);
    CHECK(selB.nvSelectable == YES);
    CHECK(selB.nvActiveSelectionEditor == nil);
    CHECK([selB.stringValue isEqualToString:@"Page B Selectable"]);
    // Re-attaching reuses the same window-shared editor with zero stale selection; Esc detaches it.
    NSTextView *reusedEditor = [selB nvBeginTextSelection];
    CHECK(reusedEditor == editor);
    CHECK(reusedEditor.selectedRange.length == 0u);
    CHECK([reusedEditor.string isEqualToString:@"Page B Selectable"]);
    [reusedEditor cancelOperation:nil];
    CHECK(selB.nvActiveSelectionEditor == nil);
    // Non-selectable view declines selection.
    CHECK([(NvAppleStaticTextView *)staticBView nvBeginTextSelection] == nil);

    // Unmount kSelB + kStaticB -> recycled into unified text pool; memory pressure drains it.
    Nv02FrameBuilder fc(3u);
    fc.remove_nodes({kSelB, kStaticB});
    fc.set_children(1u, {});
    const std::vector<uint8_t> bytesC = fc.finish();
    CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:bytesC.data() length:bytesC.size()]]);
    CHECK([rv.nvHost preallocPoolCount] >= 2u);
    [rv.nvHost notifyMemoryPressure:NV_MEMORY_PRESSURE_CRITICAL];
    CHECK([rv.nvHost preallocPoolCount] == 0u);
    [rv.nvHost teardownSession];
    [win close];
  }

  // 8. Session teardown immediately drains any remaining pooled views.
  [view.nvHost teardownSession];
  CHECK([view.nvHost preallocPoolCount] == 0u);
}

/// A `text-overflow` cut is painted by both AppKit text views (static and selectable) while
/// VoiceOver reads the logical text: label and value are the full text, the drawn string is the
/// cut with its mark, and both agree again once the text fits.
void check_truncated_text_reads_the_full_text() {
  using nv::host::length_points;
  RCTNvMacComponentView *rv = macos_test::make_view();
  [rv.nvHost updateSurfaceWidth:400.0f height:300.0f scaleFactor:1.0f];
  nv::host::Nv02Writer w;
  constexpr uint32_t kStatic = 2u, kSelectable = 3u;
  const std::string_view full = "Hello wonderful world, read me in full";
  for (uint32_t node : {1u, kStatic, kSelectable}) w.create(node);
  w.set_children(1u, std::array{kStatic, kSelectable});
  for (uint32_t node : {kStatic, kSelectable}) {
    CHECK(w.set_str(node, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, full));
    CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(80)));
    CHECK(w.set(node, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_MAX_LINES, 1u));
    CHECK(w.set(node, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_WHITE_SPACE, NV_WHITE_SPACE_NO_WRAP));
    CHECK(w.set(node, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_OVERFLOW, NV_TEXT_OVERFLOW_ELLIPSIS));
  }
  CHECK(w.set(kSelectable, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_USER_SELECT, NV_USER_SELECT_TEXT));
  auto submit = [&](uint64_t revision) {
    const auto frame = w.finish(revision);
    CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);
  };
  submit(1u);
  NSString *fullStr = [[NSString alloc] initWithBytes:full.data() length:full.size() encoding:NSUTF8StringEncoding];
  for (uint32_t node : {kStatic, kSelectable}) {
    NSView *view = [rv nativeViewForNodeId:node];
    CHECK([view isKindOfClass:[NvAppleStaticTextView class]]);
    NSString *painted = [(id)view stringValue];
    CHECK([painted hasSuffix:@"\u2026"] && painted.length < fullStr.length);
    CHECK([fullStr hasPrefix:[painted substringToIndex:painted.length - 1]]);
    CHECK([view.accessibilityLabel isEqualToString:fullStr]);
    CHECK([view.accessibilityValue isEqual:fullStr]);
  }
  // Widened so it fits: the painted text is the spoken text again.
  CHECK(w.set(kStatic, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(390)));
  submit(2u);
  NSView *wide = [rv nativeViewForNodeId:kStatic];
  CHECK([[(id)wide stringValue] isEqualToString:fullStr]);
  CHECK([wide.accessibilityValue isEqual:fullStr]);
  [rv.nvHost teardownSession];
}

}  // namespace

void macos_test::run_text_lifecycle_tests() {
  check_sensitive_input_cache_isolation();
  check_memory_pressure_and_dynamic_type_invalidation();
  check_coretext_prewarm_and_idle_view_prealloc();
  check_truncated_text_reads_the_full_text();
}
