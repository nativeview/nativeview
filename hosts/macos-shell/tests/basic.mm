// macOS host suite over the real `libnv_runtime`: demo-app mount + styling, props, press ->
// outbound events, resize, calls re-entering from reconcile, runtime-loaded dylib error codes,
// Tier-2 reload with state, core-table scenes (text input, image, scroll, accessibility, rewritten
// image resources), min-content measurement, pairing errors, and the real kitchen-sink / studio
// dylibs (the kitchen-sink `section` deep link mounts every `nv.svg` demo as `NvApplePaintHostView`).
#include <nv/macos_shell/testing/harness.hpp>
#include "image_scene_support.hpp"
#import <nv/image/apple/plugin.h>
#import <nv/apple/keyboard_observer.h>
#import <nv/apple/paint_host_view.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>
#import <nv/text_input/apple/mac_input_field.h>

extern "C" __attribute__((visibility("default"))) const void *nv_get_interface_test_demo(uint32_t id) {
  return DemoApp::get_interface(id);
}

extern "C" __attribute__((visibility("default"))) const void *nv_get_interface_test_null_surface(uint32_t) {
  return nullptr;
}

/// Minimal test app supporting custom event echo (`ping` -> `pong`) and zero-dimension measurement.
struct ZeroAndCustomApp {
  uint32_t surface_ = 1u;
  float measure_w_ = 320.0f;
  float measure_h_ = 0.0f;
  nv::host::OwnedEvents emitted_;
  nv::host::OwnedEvents drained_;

  static NvAppHandle create(uint32_t s) {
    auto *app = new ZeroAndCustomApp();
    app->surface_ = s;
    return app;
  }
  static void destroy(NvAppHandle h) { delete static_cast<ZeroAndCustomApp *>(h); }
  static NvBufferSlice render(NvAppHandle, uint64_t) { return NvBufferSlice{nullptr, 0u}; }
  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<ZeroAndCustomApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (nv::host::is_custom_event(ev)) {
        const auto name = nv::host::event_custom_name(ev, batch);
        const auto data = nv::host::event_custom_data(ev, batch);
        if (name == "collapse") {
          app->measure_w_ = 0.0f;
          app->measure_h_ = 0.0f;
        } else {
          (void)app->emitted_.push_custom(app->surface_, 0u, ev.timestamp, "echo", data);
        }
      }
    }
    return 1u;
  }
  static NvIntrinsicSize measure(NvAppHandle h, NvSizeConstraints) {
    const auto *app = static_cast<ZeroAndCustomApp *>(h);
    return NvIntrinsicSize{app->measure_w_, app->measure_h_};
  }
  static uint8_t hit_test(NvAppHandle, float, float, uint8_t) { return 0u; }
  static uint32_t set_props(NvAppHandle, const NvMapEntry *, uint32_t) { return 0u; }
  static NvEventBatch drain_emitted(NvAppHandle h) {
    auto *app = static_cast<ZeroAndCustomApp *>(h);
    app->drained_.swap(app->emitted_);
    app->emitted_.clear();
    return app->drained_.batch();
  }
  static const void *get_interface(uint32_t id) {
    static constexpr NvSurfaceApi kS{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    static constexpr NvLayoutApi kL{&measure, &hit_test};
    static constexpr NvComponentApi kC{&set_props, &drain_emitted};
    if (id == NV_IFACE_SURFACE) return &kS;
    if (id == NV_IFACE_LAYOUT) return &kL;
    if (id == NV_IFACE_COMPONENT) return &kC;
    return nullptr;
  }
};

/// Minimal test app recording VoiceOver accessibility action dispatches.
struct A11yActionSpy {
  struct Rec {
    uint64_t table{0u};
    uint32_t event{0u};
    uint32_t node{0u};
    bool is_custom{false};
    std::string key;
    std::string custom_name;
    std::vector<uint8_t> custom_data;
  };
  static inline std::vector<Rec> log;
  static inline std::vector<uint8_t> frame_buf;

  static NvAppHandle create(uint32_t) { return reinterpret_cast<NvAppHandle>(1); }
  static void destroy(NvAppHandle) {}
  static NvBufferSlice render(NvAppHandle, uint64_t) {
    return NvBufferSlice{frame_buf.data(), frame_buf.size()};
  }
  static uint32_t dispatch(NvAppHandle, NvEventBatch batch) {
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      Rec r{ev.table, ev.event, ev.node, nv::host::is_custom_event(ev), "", "", {}};
      if (nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_KEY_DOWN) ||
          nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_KEY_UP)) {
        r.key = std::string(nv::host::event_key(ev, batch));
      } else if (r.is_custom) {
        r.custom_name = std::string(nv::host::event_custom_name(ev, batch));
        const auto bytes = nv::host::event_custom_data(ev, batch);
        r.custom_data.assign(bytes.begin(), bytes.end());
      }
      log.push_back(std::move(r));
    }
    return 0u;
  }
  static NvIntrinsicSize measure(NvAppHandle, NvSizeConstraints) { return NvIntrinsicSize{320.0f, 240.0f}; }
  static uint8_t hit_test(NvAppHandle, float, float, uint8_t) { return 0u; }
  static uint32_t set_props(NvAppHandle, const NvMapEntry *, uint32_t) { return 0u; }
  static NvEventBatch drain_emitted(NvAppHandle) { return NvEventBatch{}; }
  static const void *get_interface(uint32_t id) {
    static constexpr NvSurfaceApi kSurf{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    static constexpr NvLayoutApi kLayout{&measure, &hit_test};
    static constexpr NvComponentApi kComp{&set_props, &drain_emitted};
    if (id == NV_IFACE_SURFACE) return &kSurf;
    if (id == NV_IFACE_LAYOUT) return &kLayout;
    if (id == NV_IFACE_COMPONENT) return &kComp;
    return nullptr;
  }
};

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];

    // 1. Demo app mounts native views with resolved styling and parent-relative frames.
    RCTNvMacComponentView *view = make_view();
    CHECK(view.nvHost != nil);
    NSMutableArray<NSArray *> *events = [NSMutableArray array];
    view.onNvEvent = ^(NSString *name, NSDictionary *payload) { [events addObject:@[ name, payload ]]; };
    CHECK([view attachNvInterface:&DemoApp::get_interface surfaceId:7u]);
    CHECK(view.nvSurfaceId == 7u && view.nvNodeCount == 5u);
    CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"NV Apple Host"]);
    CHECK([label_text(view, DemoApp::kLabel) isEqualToString:@"Clicks: 0"]);
    NSView *card = [view nativeViewForNodeId:DemoApp::kCard];
    NSView *button = [view nativeViewForNodeId:DemoApp::kButton];
    CHECK(card != nil && button != nil && button.superview == card);
    CHECK(near(card.layer.cornerRadius, 12.0));
    CHECK(card.layer.backgroundColor != nil);
    CHECK(near(button.frame.origin.x, 16.0) && near(button.frame.size.height, 44.0));  // card padding, relative frame
    CHECK(near(font_size(view, DemoApp::kTitle), 18.0));  // inherited typography from the card
    CHECK(button.gestureRecognizers.count == 1u && card.gestureRecognizers.count == 0u);
    CGSize rootSize = CGSizeZero;
    CHECK([view nativeViewForNodeId:1u] == nil);  // the root's style paints on the host view itself
    CHECK([view.nvHost getRootLayoutSize:&rootSize] && rootSize.width > 0.0 &&
          near(view.intrinsicContentSize.width, 320.0) && near(view.intrinsicContentSize.height, 200.0));

    // 2. Props + 3. press -> re-render + outbound custom event.
    CHECK([view applyPropsDictionary:@{@"title" : @"Hello props", @"ignored" : @[ @1, @{@"k" : NSNull.null} ]}]);
    CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"Hello props"]);
    // Inherited typography: only the card's row changes, its text descendants restyle too.
    CHECK([view applyPropsDictionary:@{@"accent" : @(0xFF00FF00u)}]);
    for (const uint32_t inherits : {DemoApp::kTitle, DemoApp::kLabel}) {
      NSColor *c = [label_attribute(view, inherits, NSForegroundColorAttributeName)
          colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(c != nil && near(c.greenComponent, 1.0) && near(c.redComponent, 0.0));
    }
    [view simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointMake(4, 4)];
    [view simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointMake(4, 4)];
    CHECK([label_text(view, DemoApp::kLabel) isEqualToString:@"Clicks: 2"]);
    CHECK(events.count == 2u && [events.lastObject[0] isEqualToString:@"countChanged"]);
    CHECK([events.lastObject[1][@"value"] isEqual:@2]);
    CHECK(view.nvLastReconciledDirtyCount >= 1u && view.nvLastReconciledRemovedCount == 0u);

    // 3b. Binary props (`applyNvPropsBytes:`), binary emitted events (`onNvEventBytes`),
    //     dry-run intrinsic measure (`measureNvSurfaceWithMaxWidth:maxHeight:`), invalidation
    //     callback (`onNvIntrinsicSizeInvalidated`), and symbol lookup (`attachNvSymbol:`).
    {
      RCTNvMacComponentView *binView = make_view();
      // Unattached view reports unavailable for intrinsic measurement (`NO` / `NSViewNoIntrinsicMetric`).
      CGSize unattachedSize = CGSizeMake(99.0, 99.0);
      CHECK(![binView measureNvSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&unattachedSize]);
      const CGSize sentinel = [binView measureNvSurfaceWithMaxWidth:0.0 maxHeight:0.0];
      CHECK(near(sentinel.width, NSViewNoIntrinsicMetric) && near(sentinel.height, NSViewNoIntrinsicMetric));

      // Strict symbol validation rejects empty, arbitrary libc, trailing underscore, and embedded NULs.
      NSError *symErr = nil;
      CHECK(![binView attachNvSymbol:@"" surfaceId:9u error:&symErr] &&
            [symErr.userInfo[NvAppleRuntimeStatusErrorKey] integerValue] == NV_RUNTIME_INVALID_ARG);
      symErr = nil;
      CHECK(![binView attachNvSymbol:@"exit" surfaceId:9u error:&symErr] &&
            [symErr.userInfo[NvAppleRuntimeStatusErrorKey] integerValue] == NV_RUNTIME_INVALID_ARG);
      symErr = nil;
      CHECK(![binView attachNvSymbol:@"nv_get_interface_" surfaceId:9u error:&symErr] &&
            [symErr.userInfo[NvAppleRuntimeStatusErrorKey] integerValue] == NV_RUNTIME_INVALID_ARG);
      const unichar nulChars[] = {'n','v','e','_','g','e','t','_','i','n','t','e','r','f','a','c','e','_','a',0,'b'};
      NSString *nulSym = [[NSString alloc] initWithCharacters:nulChars length:sizeof(nulChars) / sizeof(nulChars[0])];
      symErr = nil;
      CHECK(![binView attachNvSymbol:nulSym surfaceId:9u error:&symErr] &&
            [symErr.userInfo[NvAppleRuntimeStatusErrorKey] integerValue] == NV_RUNTIME_INVALID_ARG);
      symErr = nil;
      CHECK(![binView attachNvSymbol:@"nv_get_interface_missing_xyz" surfaceId:9u error:&symErr] &&
            [symErr.userInfo[NvAppleRuntimeStatusErrorKey] integerValue] == NV_RUNTIME_NOT_FOUND);

      CHECK([binView attachNvSymbol:@"nv_get_interface_test_demo" surfaceId:9u error:&symErr]);
      CHECK(binView.nvSurfaceId == 9u && [label_text(binView, DemoApp::kTitle) isEqualToString:@"NV Apple Host"]);

      // Failing re-attach (invalid symbol or null-surface interface) preserves surfaceId and live app.
      CHECK(![binView attachNvSymbol:@"nv_get_interface_test_null_surface" surfaceId:42u error:&symErr] &&
            [symErr.userInfo[NvAppleRuntimeStatusErrorKey] integerValue] == NV_RUNTIME_UNSUPPORTED);
      CHECK(binView.nvSurfaceId == 9u && [label_text(binView, DemoApp::kTitle) isEqualToString:@"NV Apple Host"]);
      CHECK(![binView attachNvInterface:&nv_get_interface_test_null_surface surfaceId:77u]);
      CHECK(binView.nvSurfaceId == 9u && binView.nvHost.isAppAttached);

      // Fast-path zero-boxing query: binary-only listener disables dictionary boxing; dict-only disables bytes copy.
      CHECK(![binView nvWantsEventPayloadDictionary] && ![binView nvWantsEventPayloadBytes]);
      NSMutableArray<NSArray *> *binEvents = [NSMutableArray array];
      binView.onNvEventBytes = ^(NSString *name, NSData *payloadBytes) {
        [binEvents addObject:@[ name, payloadBytes ]];
      };
      CHECK(![binView nvWantsEventPayloadDictionary] && [binView nvWantsEventPayloadBytes]);
      __block int viewInvalidations = 0;
      __block int hostInvalidations = 0;
      binView.onNvIntrinsicSizeInvalidated = ^{ ++viewInvalidations; };
      binView.nvHost.onIntrinsicSizeInvalidated = ^{ ++hostInvalidations; };

      nv::host::BinWriter pw;
      const auto pm = pw.begin_map(3u);
      pw.write_map_key("title");
      pw.write_str("Binary Props");
      pw.write_map_key("accent");
      pw.write_i64(static_cast<int64_t>(0xFFFF0000u));  // ABGR blue (R=0, G=0, B=255, A=255)
      pw.write_map_key("nested");
      const auto nm = pw.begin_map(1u);
      pw.write_map_key("items");
      const auto am = pw.begin_array(2u);
      pw.write_i64(10);
      pw.write_str("ok");
      pw.end(am);
      pw.end(nm);
      pw.end(pm);
      NSData *propData = [NSData dataWithBytes:pw.bytes().data() length:pw.bytes().size()];
      CHECK([binView applyNvPropsBytes:propData]);
      CHECK([label_text(binView, DemoApp::kTitle) isEqualToString:@"Binary Props"]);
      NSColor *blue = [label_attribute(binView, DemoApp::kTitle, NSForegroundColorAttributeName)
          colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(blue != nil && near(blue.blueComponent, 1.0) && near(blue.redComponent, 0.0));
      CHECK([binView applyNvPropsBytes:[NSData data]]);  // empty map accepted

      // Malformed / non-map / trailing binary payloads are rejected cleanly.
      nv::host::BinWriter nonMap;
      nonMap.write_i64(7);
      CHECK(![binView applyNvPropsBytes:[NSData dataWithBytes:nonMap.bytes().data() length:nonMap.bytes().size()]]);
      std::vector<uint8_t> withTrailing(pw.bytes().begin(), pw.bytes().end());
      withTrailing.push_back(0u);
      CHECK(![binView applyNvPropsBytes:[NSData dataWithBytes:withTrailing.data() length:withTrailing.size()]]);
      const uint8_t truncated[] = {7u, 10u, 0u, 0u, 0u, 1u, 0u, 0u, 0u};
      CHECK(![binView applyNvPropsBytes:[NSData dataWithBytes:truncated length:sizeof truncated]]);

      // Outbound binary event arrives with exact `NvBinValue` payload (`i64 = 1`).
      [binView simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointMake(4, 4)];
      CHECK(binEvents.count == 1u && [binEvents[0][0] isEqualToString:@"countChanged"]);
      NSData *evData = binEvents[0][1];
      nv::host::BinReader br(std::span<const uint8_t>(static_cast<const uint8_t *>(evData.bytes), evData.length));
      CHECK(br.peek_tag() == nv::host::BinTag::I64 && br.read_i64() == 1 && br.ok() && br.at_end());

      // Dry-run intrinsic measure respects bounds and treats 0 / CGFLOAT_MAX as unconstrained.
      const CGSize bounded = [binView measureNvSurfaceWithMaxWidth:240.0 maxHeight:500.0];
      CHECK(near(bounded.width, 240.0) && near(bounded.height, 200.0));
      const CGSize idealZero = [binView measureNvSurfaceWithMaxWidth:0.0 maxHeight:0.0];
      CHECK(near(idealZero.width, 320.0) && near(idealZero.height, 200.0));
      const CGSize idealMax = [binView measureNvSurfaceWithMaxWidth:CGFLOAT_MAX maxHeight:CGFLOAT_MAX];
      CHECK(near(idealMax.width, 320.0) && near(idealMax.height, 200.0));

      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
      CHECK(viewInvalidations >= 1 && hostInvalidations >= 1);

      // Zero-dimension live measurement (`(320, 0)` and `(0, 0)`) and `dispatchNvCustomEvent:payloadBytes:`.
      RCTNvMacComponentView *zeroView = make_view();
      CHECK([zeroView attachNvInterface:&ZeroAndCustomApp::get_interface surfaceId:12u]);
      CGSize zsz = CGSizeMake(-1.0, -1.0);
      CHECK([zeroView measureNvSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&zsz] &&
            near(zsz.width, 320.0) && near(zsz.height, 0.0));
      CHECK(near(zeroView.intrinsicContentSize.width, 320.0) && near(zeroView.intrinsicContentSize.height, 0.0));
      NSMutableArray<NSData *> *echoes = [NSMutableArray array];
      zeroView.onNvEventBytes = ^(NSString *name, NSData *payloadBytes) {
        if ([name isEqualToString:@"echo"]) [echoes addObject:payloadBytes];
      };
      const uint8_t customRaw[] = {1u, 2u, 3u, 4u};
      [zeroView dispatchNvCustomEvent:@"ping"
                          payloadBytes:[NSData dataWithBytes:customRaw length:sizeof customRaw]];
      CHECK(echoes.count == 1u && echoes[0].length == sizeof customRaw &&
            std::memcmp(echoes[0].bytes, customRaw, sizeof customRaw) == 0);
      [zeroView dispatchNvCustomEvent:@"collapse" payloadBytes:nil];
      CHECK([zeroView measureNvSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&zsz] &&
            near(zsz.width, 0.0) && near(zsz.height, 0.0));

      // `teardownNvSession` breaks strong self-capture cycles in all view callback properties.
      __weak RCTNvMacComponentView *weakCycleView = nil;
      __weak NvAppleComponentHost *weakCycleHost = nil;
      @autoreleasepool {
        RCTNvMacComponentView *cycle = make_view();
        CHECK([cycle attachNvInterface:&DemoApp::get_interface surfaceId:13u]);
        RCTNvMacComponentView *strongRef = cycle;
        cycle.onNvEvent = ^(NSString *, NSDictionary *) { (void)strongRef.nvSurfaceId; };
        cycle.onNvEventBytes = ^(NSString *, NSData *) { (void)strongRef.nvSurfaceId; };
        cycle.onNvIntrinsicSizeInvalidated = ^{ (void)strongRef.nvSurfaceId; };
        cycle.onUnconsumedEscape = ^{ (void)strongRef.nvSurfaceId; };
        weakCycleView = cycle;
        weakCycleHost = cycle.nvHost;
        [cycle teardownNvSession];
      }
      CHECK(weakCycleView == nil && weakCycleHost == nil);
    }

    // 4. Resize relayouts through the runtime viewport.
    const CGFloat before = card.frame.size.width;
    [view setFrameSize:NSMakeSize(600, 300)];
    CHECK(card.frame.size.width > before + 100.0);
    CHECK(view.nvHost.lastReconciledMovedCount >= 1u);  // re-placed children without a content update

    // 4b. Calls made from inside reconcile (a frame-change observer) run on the next main-queue
    //     turn, and the deferred block never keeps a released host alive.
    card.postsFrameChangedNotifications = YES;
    __block BOOL deferredAccepted = NO;
    id observer = [NSNotificationCenter.defaultCenter addObserverForName:NSViewFrameDidChangeNotification object:card queue:nil
        usingBlock:^(NSNotification *) { deferredAccepted = [view applyPropsDictionary:@{@"title" : @"Deferred"}]; }];
    [view setFrameSize:NSMakeSize(500, 300)];
    [NSNotificationCenter.defaultCenter removeObserver:observer];
    CHECK(deferredAccepted && ![label_text(view, DemoApp::kTitle) isEqualToString:@"Deferred"]);
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"Deferred"]);
    __weak NvAppleComponentHost *released = nil;
    @autoreleasepool {
      RCTNvMacComponentView *transient = make_view();
      CHECK([transient attachNvInterface:&DemoApp::get_interface surfaceId:8u]);
      NSView *transientCard = [transient nativeViewForNodeId:DemoApp::kCard];
      transientCard.postsFrameChangedNotifications = YES;
      id o = [NSNotificationCenter.defaultCenter addObserverForName:NSViewFrameDidChangeNotification object:transientCard
          queue:nil usingBlock:^(NSNotification *) { [transient.nvHost dispatchPressOnNodeId:DemoApp::kButton x:0 y:0]; }];
      [transient setFrameSize:NSMakeSize(700, 300)];
      [NSNotificationCenter.defaultCenter removeObserver:o];
      released = transient.nvHost;
    }
    CHECK(released == nil);  // the pending press holds no strong reference
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];  // and runs as a no-op

    // 5. Load errors (the runtime loads app modules) keep the running app.
    NSError *err = nil;
    using nv::host::ModuleError;
    auto code = [](ModuleError e) { return static_cast<NSInteger>(e); };
    CHECK(![view loadNvDylibAtPath:@"" surfaceId:7u error:&err] && err.code == code(ModuleError::Open));
    CHECK(![view loadNvDylibAtPath:@"/nonexistent/libapp.dylib" surfaceId:7u error:&err] && err.code == code(ModuleError::Open));
    CHECK(![view loadNvDylibAtPath:@NV_TEST_NO_ENTRY_DYLIB surfaceId:7u error:&err] && err.code == code(ModuleError::MissingEntry));
    CHECK(![view loadNvDylibAtPath:@NV_TEST_NO_SURFACE_DYLIB surfaceId:7u error:&err] && err.code == code(ModuleError::MissingSurface));
    CHECK([err.localizedDescription containsString:@"Loading"]);
    CHECK([label_text(view, DemoApp::kLabel) isEqualToString:@"Clicks: 2"]);
    RCTNvMacComponentView *failing = make_view();
    CHECK(![failing loadNvDylibAtPath:@NV_TEST_CREATE_FAIL_DYLIB surfaceId:1u error:&err] && err.code == code(ModuleError::Attach));
    CHECK(!failing.nvHost.isAppAttached);

    // 6. Tier-2 reload keeps state; a failed reload keeps the live app.
    RCTNvMacComponentView *dylibView = make_view();
    CHECK([dylibView loadNvDylibAtPath:@NV_TEST_STATEFUL_DYLIB surfaceId:3u error:&err]);
    [dylibView simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointZero];
    CHECK([dylibView reloadNvDylibAtPath:@NV_TEST_STATEFUL_DYLIB error:&err]);
    CHECK([label_text(dylibView, DemoApp::kLabel) isEqualToString:@"Clicks: 1"]);
    CHECK(![dylibView reloadNvDylibAtPath:@NV_TEST_NO_SURFACE_DYLIB error:&err]);
    [dylibView simulatePressOnNodeId:DemoApp::kButton atPoint:CGPointZero];
    CHECK([label_text(dylibView, DemoApp::kLabel) isEqualToString:@"Clicks: 2"]);

    // 7. Core tables: secure text input, image with a11y, scroll document sizing.
    RCTNvMacComponentView *scene = make_view();
    [scene registerTablePlugin:nv::image::apple::make_image_view_component()];
    [scene registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    CHECK([scene.nvHost submitNv02Frame:core_table_scene()]);
    NSView *input = [scene nativeViewForNodeId:2u];
    CHECK([input isKindOfClass:[NSSecureTextField class]]);
    CHECK([((NSTextField *)input).stringValue isEqualToString:@"hunter2"]);
    CHECK([((NSTextField *)input).placeholderString isEqualToString:@"Password"]);
    // Its text lays out in the CSS content box (padding 12 left, 8 top), not the border box.
    CHECK([input isKindOfClass:[NvSecureInputTextField class]]);
    const CGRect inputContent = ((NvSecureInputTextField *)input).nvContentBox;
    CHECK(near(inputContent.origin.x, 12.0) && near(inputContent.origin.y, 8.0) &&
          near(inputContent.size.width, input.bounds.size.width - 12.0) &&
          near(inputContent.size.height, input.bounds.size.height - 8.0));
    NSView *image = [scene nativeViewForNodeId:3u];
    CHECK([image isKindOfClass:[NvAppleImageView class]] && ((NvAppleImageView *)image).image != nil);
    NSColor *tint = [((NvAppleImageView *)image).contentTintColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    CHECK(tint != nil && near(tint.greenComponent, 1.0) && near(tint.redComponent, 0.0));
    CHECK([image.accessibilityLabel isEqualToString:@"Brand logo"] && [image.accessibilityRole isEqualToString:NSAccessibilityImageRole]);
    CHECK(![scene nativeViewForNodeId:6u].accessibilityElement);  // `NV_ARIA_ROLE_PRESENTATION` -> non-element
    NSView *scroller = [scene nativeViewForNodeId:4u];
    CHECK([scroller isKindOfClass:[NSScrollView class]]);
    NSScrollView *macScroll = (NSScrollView *)scroller;
    CHECK([scene nativeViewForNodeId:5u].superview == macScroll.documentView);
    CHECK(near(macScroll.documentView.frame.size.height, 400.0));
    CHECK(macScroll.verticalScrollElasticity == NSScrollElasticityNone);
    CHECK(near(macScroll.contentView.bounds.origin.y, 75.0));
    // Non-seek scene re-render must NOT snap active out-of-bounds rubber-band back to clamped bounds,
    // whereas an explicit `requested_scroll_seq` jump overrides immediately (P1 #6).
    NSImage *before4 = ((NvAppleImageView *)image).image;
    CHECK(near(before4.size.width, 4.0));
    [macScroll.contentView scrollToPoint:NSMakePoint(0.0, -24.0)];
    CHECK(near(macScroll.contentView.bounds.origin.y, -24.0));
    CHECK([scene.nvHost submitNv02Frame:rewritten_image_scene()]);
    CHECK(near(macScroll.contentView.bounds.origin.y, -24.0));
    CHECK([scene nativeViewForNodeId:3u] == image && near(((NvAppleImageView *)image).image.size.width, 8.0));
    CHECK(scene.nvLastReconciledDirtyCount == 1u && scene.nvLastReconciledRemovedCount == 0u);
    CHECK(![scene nvUpdateScrollView:macScroll contentOffset:CGPointMake(0.0, 60.0) explicitSeek:NO]);
    CHECK(near(macScroll.contentView.bounds.origin.y, -24.0));  // out-of-bounds rubber-band preserved
    CHECK([scene nvUpdateScrollView:macScroll contentOffset:CGPointMake(0.0, 60.0) explicitSeek:YES]);
    CHECK(near(macScroll.contentView.bounds.origin.y, 60.0));   // explicit seek applies immediately
    CHECK([scene nvUpdateScrollView:macScroll contentOffset:CGPointMake(0.0, 90.0) explicitSeek:NO]);
    CHECK(near(macScroll.contentView.bounds.origin.y, 90.0));   // in-bounds anchor delta applies immediately
    // Verify nested `overscroll-behavior: contain` swallows boundary wheel events on `NvMacScrollView`.
    {
      NSScrollView *outerSv = [[NSScrollView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 200.0, 200.0)];
      NSView *outerDoc = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 200.0, 800.0)];
      outerSv.documentView = outerDoc;
      [outerSv.contentView scrollToPoint:NSMakePoint(0.0, 100.0)];
      nv::apple::NodeView scrollNode{};
      scrollNode.node_id = 99u;
      scrollNode.kind = nv::apple::NodeKind::Scroll;
      scrollNode.scroll_axes = NV_SCROLL_AXES_VERTICAL;
      scrollNode.overscroll_behavior_y = NV_OVERSCROLL_BEHAVIOR_CONTAIN;
      NSView *innerSv = [scene nvCreateNativeViewForNode:scrollNode];
      innerSv.frame = NSMakeRect(0.0, 0.0, 200.0, 120.0);
      [scene nvUpdateNativeView:innerSv
                         forNode:scrollNode];
      [scene nvUpdateScrollView:innerSv contentSize:CGSizeMake(200.0, 400.0)];
      [outerDoc addSubview:innerSv];
      CGEventRef cgWheel = CGEventCreateScrollWheelEvent(nullptr, kCGScrollEventUnitPixel, 1, 40);
      NSEvent *wheelUp = [NSEvent eventWithCGEvent:cgWheel];
      CFRelease(cgWheel);
      [innerSv scrollWheel:wheelUp];
      CHECK(near(outerSv.contentView.bounds.origin.y, 100.0));  // Contain blocked wheel-up leak to outer
      // Verify `NvMacScrollView` paints opaque, semi-transparent (matching NSView without double-blending),
      // and cleared backgrounds cleanly across real AppKit `updateLayer` display passes.
      {
        NSWindow *bgWin = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 120.0, 60.0)
                                                      styleMask:NSWindowStyleMaskBorderless
                                                        backing:NSBackingStoreBuffered
                                                          defer:NO];
        bgWin.releasedWhenClosed = NO;
        NSView *backdrop = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 120.0, 60.0)];
        backdrop.wantsLayer = YES;
        backdrop.layer.backgroundColor = NSColor.blackColor.CGColor;
        bgWin.contentView = backdrop;

        nv::apple::NodeView bgScrollNode{};
        bgScrollNode.node_id = 101u;
        bgScrollNode.kind = nv::apple::NodeKind::Scroll;
        bgScrollNode.style.clips_children = true;
        NSView *sv = [scene nvCreateNativeViewForNode:bgScrollNode];
        sv.frame = NSMakeRect(0.0, 0.0, 60.0, 60.0);
        [backdrop addSubview:sv];

        nv::apple::NodeView bgBoxNode{};
        bgBoxNode.node_id = 102u;
        bgBoxNode.kind = nv::apple::NodeKind::Container;
        NSView *box = [scene nvCreateNativeViewForNode:bgBoxNode];
        box.frame = NSMakeRect(60.0, 0.0, 60.0, 60.0);
        [backdrop addSubview:box];

        auto samplePixel = [&](NSInteger x, NSInteger y) -> NSColor * {
          [backdrop layoutSubtreeIfNeeded];
          [backdrop displayIfNeeded];
          NSBitmapImageRep *rep = [backdrop bitmapImageRepForCachingDisplayInRect:backdrop.bounds];
          [backdrop cacheDisplayInRect:backdrop.bounds toBitmapImageRep:rep];
          return [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        };

        // 1. Opaque color persists through displayIfNeeded / updateLayer.
        bgScrollNode.style.background_rgba = 0xFF141820u;
        bgBoxNode.style.background_rgba = 0xFF141820u;
        [scene nvUpdateNativeView:sv forNode:bgScrollNode];
        [scene nvUpdateNativeView:box forNode:bgBoxNode];
        NSColor *svOpaque = samplePixel(30, 30);
        NSColor *boxOpaque = samplePixel(90, 30);
        CHECK(svOpaque != nil && boxOpaque != nil);
        CHECK(std::abs(svOpaque.redComponent - boxOpaque.redComponent) < 0.02 &&
              std::abs(svOpaque.greenComponent - boxOpaque.greenComponent) < 0.02 &&
              std::abs(svOpaque.blueComponent - boxOpaque.blueComponent) < 0.02);
        CHECK(svOpaque.redComponent > 0.05);  // not cleared to black/white

        // 2. Semi-transparent color matches plain NSView (no double-blending with NSClipView).
        bgScrollNode.style.background_rgba = 0x80FFFFFFu;
        bgBoxNode.style.background_rgba = 0x80FFFFFFu;
        [scene nvUpdateNativeView:sv forNode:bgScrollNode];
        [scene nvUpdateNativeView:box forNode:bgBoxNode];
        NSColor *svSemi = samplePixel(30, 30);
        NSColor *boxSemi = samplePixel(90, 30);
        CHECK(svSemi != nil && boxSemi != nil);
        CHECK(std::abs(svSemi.redComponent - boxSemi.redComponent) < 0.02 &&
              std::abs(svSemi.greenComponent - boxSemi.greenComponent) < 0.02 &&
              std::abs(svSemi.blueComponent - boxSemi.blueComponent) < 0.02);

        // 3. Clearing background_rgba to 0u renders transparent over the black backdrop.
        bgScrollNode.style.background_rgba = 0u;
        [scene nvUpdateNativeView:sv forNode:bgScrollNode];
        NSColor *svClear = samplePixel(30, 30);
        CHECK(svClear != nil && svClear.redComponent < 0.02 &&
              svClear.greenComponent < 0.02 && svClear.blueComponent < 0.02);

        [scene nvWillDestroyNativeView:sv forNodeId:101u];
        [scene nvWillDestroyNativeView:box forNodeId:102u];
        [bgWin close];
      }
      [scene nvWillDestroyNativeView:innerSv forNodeId:99u];
    }

    // 7'. Inline images decode once per resource, re-decode on tag-1 rewrite, and clear their
    //     cache in `clearNativeNodeViews`; a still-live detached child leaves its parent; scroll
    //     content follows a resized child and its moved sibling.
    {
      RCTNvMacComponentView *det = make_view();
      [det registerTablePlugin:nv::image::apple::make_image_view_component()];
      __weak NSImage *weakImg8 = nil;
      @autoreleasepool {
        CHECK([det.nvHost submitNv02Frame:detach_scene(1u)]);
        NvAppleImageView *a = (NvAppleImageView *)[det nativeViewForNodeId:2u];
        NvAppleImageView *b = (NvAppleImageView *)[det nativeViewForNodeId:3u];
        CHECK([a isKindOfClass:[NvAppleImageView class]] && [b isKindOfClass:[NvAppleImageView class]]);
        CHECK(a.image != nil && a.image == b.image);  // one decode shared by both nodes
        NSScrollView *sv = (NSScrollView *)[det nativeViewForNodeId:4u];
        CHECK([sv isKindOfClass:[NSScrollView class]] && near(sv.documentView.frame.size.height, 600.0));
        NSView *parent = b.superview;
        CHECK(parent != nil && [parent.subviews containsObject:b]);
        CHECK([det.nvHost submitNv02Frame:detach_scene(2u)]);
        CHECK([det nativeViewForNodeId:3u] == b);  // still live, so still realized ...
        CHECK(b.superview == nil && ![parent.subviews containsObject:b]);  // ... but detached
        CHECK(a.superview == parent && sv.superview == parent);
        CHECK(near([det nativeViewForNodeId:6u].frame.origin.y, 100.0));
        CHECK(near(sv.documentView.frame.size.height, 300.0));

        // Rewriting tag-1 inline image under the same resource id 9 evicts cache and re-decodes.
        NSImage *img4 = a.image;
        CHECK(near(img4.size.width, 4.0));
        CHECK([det.nvHost submitNv02Frame:detach_scene(3u)]);
        CHECK([det nativeViewForNodeId:2u] == a);
        CHECK(a.image != nil && a.image != img4 && near(a.image.size.width, 8.0));
        weakImg8 = a.image;
        [det.nvHost clearNativeNodeViews];
      }
      CHECK([det nativeViewForNodeId:2u] == nil && [det nativeViewForNodeId:3u] == nil);
      CHECK(weakImg8 == nil);  // `det` is still alive; `_adapter.inline_images` released its NSImage on clear
    }

    // 7''. Deferred `z_index` batch restacking updates sibling order in `finish_sync` without a
    //      `set_children` change on the parent.
    {
      RCTNvMacComponentView *zview = make_view();
      CHECK([zview.nvHost submitNv02Frame:z_order_scene(1u)]);
      NSView *box = [zview nativeViewForNodeId:2u];
      NSView *n3 = [zview nativeViewForNodeId:3u];
      NSView *n4 = [zview nativeViewForNodeId:4u];
      NSView *n5 = [zview nativeViewForNodeId:5u];
      CHECK(box != nil && [box.subviews isEqualToArray:(@[ n3, n4, n5 ])]);
      CHECK([zview.nvHost submitNv02Frame:z_order_scene(2u)]);
      CHECK([box.subviews isEqualToArray:(@[ n5, n4, n3 ])]);
      CHECK([zview.nvHost submitNv02Frame:z_order_scene(3u)]);
      CHECK([box.subviews isEqualToArray:(@[ n5, n3, n4 ])]);
    }

    // 7a. CSS Text 3 min-content parity across `Word`, `BreakWord`, `Anywhere`, `BreakAll`, and
    //     `None` (`white-space: nowrap | pre` never collapses to single words).
    {
      const auto measure = [](std::string_view sv, uint8_t white_space, uint8_t word_break, uint8_t overflow_wrap,
                              float max_w) {
        NvTextRun run = nv::host::make_text_run(0u, static_cast<uint32_t>(sv.size()), 14.0f, 400u);
        NvTextParagraphView pv = nv::host::make_single_run_paragraph(sv, &run);
        pv.white_space = white_space;
        pv.word_break = word_break;
        pv.overflow_wrap = overflow_wrap;
        float w = 0.0f, h = 0.0f;
        nv::apple::native_paragraph_measure(nullptr, &pv, max_w, &w, &h);
        return std::pair{w, h};
      };
      constexpr std::string_view kPhrase = "considerably long";
      const auto [lw, lh] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, INFINITY);
      const auto [ww, wh] = measure("considerably", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, INFINITY);
      const auto [mw_word, mh_word] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
      CHECK(mw_word > 0.0f && mw_word < lw && mh_word > lh && std::fabs(mw_word - ww) <= 1.0f);

      const auto [mw_bw, mh_bw] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_BREAK_WORD, 0.0f);
      CHECK(std::fabs(mw_bw - ww) <= 1.0f && mh_bw > lh);

      const auto [mw_any, mh_any] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, 0.0f);
      CHECK(mw_any > 0.0f && mw_any < ww && mh_any > mh_word);

      const auto [mw_wbw, mh_wbw] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_BREAK_WORD, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
      CHECK(mw_wbw > 0.0f && mw_wbw < ww && mh_wbw > mh_word);

      const auto [mw_ba, mh_ba] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_BREAK_ALL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
      CHECK(mw_ba > 0.0f && mw_ba < ww && mh_ba > mh_word);

      // Whitespace-only min-content parity: `Anywhere` and `BreakAll` skip whitespace clusters
      // just like `Word`/`BreakWord` (falling back to unconstrained layout instead of space-width wrapping).
      const auto [ws_word_w, ws_word_h] = measure("   ", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
      const auto [ws_any_w, ws_any_h] = measure("   ", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, 0.0f);
      const auto [ws_ba_w, ws_ba_h] = measure("   ", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_BREAK_ALL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
      CHECK(near(ws_any_w, ws_word_w) && near(ws_any_h, ws_word_h));
      CHECK(near(ws_ba_w, ws_word_w) && near(ws_ba_h, ws_word_h));

      // Long repeated-character string exercises per-call cluster deduplication.
      const std::string repeated = std::string(1000u, 'i') + "W";
      const auto [rep_w, rep_h] = measure(repeated, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, 0.0f);
      const auto [single_w, single_h] = measure("W", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, INFINITY);
      CHECK(std::fabs(rep_w - single_w) <= 1.0f && rep_h > single_h);

      for (const uint8_t ws : {uint8_t{NV_WHITE_SPACE_NO_WRAP}, uint8_t{NV_WHITE_SPACE_PRE}}) {
        const auto [nw0, nh0] = measure(kPhrase, ws, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
        const auto [nw40, nh40] = measure(kPhrase, ws, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 40.0f);
        CHECK(near(nw0, lw) && near(nh0, lh) && near(nw40, lw) && near(nh40, lh));
      }
      // Multi-run CoreText hit-testing resolves per-run NodeIds, skips HIDDEN runs, and misses trailing whitespace.
      {
        const std::string_view multi = "Hello hidden World";
        NvTextRun runs[3] = {
            nv::host::make_text_run(0u, 6u, 16.0f, 400u),
            nv::host::make_text_run(6u, 7u, 16.0f, 400u),
            nv::host::make_text_run(13u, 5u, 16.0f, 700u),
        };
        runs[0].node_id = 10u;
        runs[1].node_id = 11u;
        runs[1].run_flags = NV_TEXT_RUN_FLAG_HIDDEN;
        runs[2].node_id = 12u;
        NvTextParagraphView mpv{};
        mpv.text = NvStrSlice{reinterpret_cast<const uint8_t *>(multi.data()), multi.size()};
        mpv.runs = runs;
        mpv.run_count = 3u;
        float mw = 0.0f, mh = 0.0f;
        nv::apple::native_paragraph_measure(nullptr, &mpv, 400.0f, &mw, &mh);
        CHECK(mw > 0.0f && mh > 0.0f);
        const float mid_y = mh * 0.5f;
        CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, 4.0f, mid_y) == 10u);
        CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, mw * 0.5f, mid_y) == 0u);  // HIDDEN
        CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, mw - 10.0f, mid_y) == 12u);
        CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, mw + 40.0f, mid_y) == 0u);  // trailing space
      }
      (void)wh;
    }

    // 7b. Inherited typography cascades through dirty non-typography children to a recycled
    //     (generation 1) child, and clearing an ancestor's Typography restyles the subtree.
    RCTNvMacComponentView *typo = make_view();
    CHECK([typo.nvHost submitNv02Frame:typography_scene(1u)]);
    CHECK(near(font_size(typo, 4u), 30.0) && near(font_size(typo, kRecycledLeaf), 30.0));
    CHECK([typo.nvHost submitNv02Frame:typography_scene(2u)]);
    CHECK(near(font_size(typo, 4u), 20.0));             // through the dirty `mid`
    CHECK(near(font_size(typo, kRecycledLeaf), 20.0));  // raw NodeId resolved to its slot
    CHECK([typo.nvHost submitNv02Frame:typography_scene(3u)]);
    CHECK(font_size(typo, 4u) > 0.0 && !near(font_size(typo, 4u), 20.0));
    CHECK(font_size(typo, kRecycledLeaf) > 0.0 && !near(font_size(typo, kRecycledLeaf), 20.0));

    // 7c. Foundation values: mixed-type dictionary keys are skipped (never compared), nesting is
    //     depth-limited per level.
    CHECK([view applyPropsDictionary:(NSDictionary *)@{@"title" : @"Mixed keys", @1 : @"numeric key", NSNull.null : @2}]);
    CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"Mixed keys"]);
    {
      nv::apple::ValueArena arena;
      id deep = @"leaf";
      for (int i = 0; i < 40; ++i) deep = @{@"k" : deep};
      const NvValue v = nv::apple::nv_value_from_objc_object(deep, arena);
      uint32_t levels = 0u;
      for (const NvValue *p = &v; p->tag == NV_VAL_MAP && p->data.map_val.len == 1u; p = &p->data.map_val.ptr[0].value) {
        ++levels;
      }
      CHECK(levels == 33u);  // depth 0..32 are maps; the 34th level is cut to null
      id list = @"leaf";
      for (int i = 0; i < 40; ++i) list = @[ list ];
      const NvValue a = nv::apple::nv_value_from_objc_object(list, arena);
      levels = 0u;
      for (const NvValue *p = &a; p->tag == NV_VAL_ARRAY && p->data.array_val.len == 1u; p = &p->data.array_val.ptr[0]) {
        ++levels;
      }
      CHECK(levels == 33u);  // arrays and dictionaries count one level each
    }

    // 7d. Track 1B-1d uniform 64-byte `NvEvent` bridge: interaction, text, scroll, key, and custom `NvBinValue`.
    {
      nv::host::OwnedEvents evs;
      CHECK(evs.push_table_event_text(NV_TABLE_TEXT_INPUT_KEY, 7u, 2u, 100u, NV_TEXT_INPUT_EVENT_CHANGE, "hello"));
      CHECK(evs.push_scroll(7u, 4u, 200u, 10.0f, 20.0f, 300.0f, 400.0f));
      CHECK(evs.push_key(7u, 2u, 300u, NV_INTERACTION_EVENT_KEY_DOWN, "Enter", "Enter", 0u, 13u));
      nv::host::BinWriter bin;
      const auto m = bin.begin_map(1u);
      bin.write_map_key("msg");
      bin.write_str("ok");
      bin.end(m);
      CHECK(evs.push_custom(7u, 3u, 400u, "customPing", bin.bytes()));
      const NvEventBatch batch = evs.batch();
      const auto span = nv::host::batch_events(batch);
      CHECK(span.size() == 4u);
      CHECK([nv::apple::event_name(span[0], batch) isEqualToString:@"tableEvent"]);
      NSDictionary<NSString *, id> *textDict = nv::apple::payload_dictionary_from_event(span[0], batch);
      CHECK([textDict[@"table"] isEqual:@(NV_TABLE_TEXT_INPUT_KEY)]);
      CHECK([textDict[@"event"] isEqual:@(NV_TEXT_INPUT_EVENT_CHANGE)]);
      CHECK([textDict[@"text"] isEqualToString:@"hello"]);
      CHECK([nv::apple::event_name(span[1], batch) isEqualToString:@"scroll"]);
      CHECK([nv::apple::payload_dictionary_from_event(span[1], batch)[@"height"] isEqual:@400.0f]);
      CHECK([nv::apple::event_name(span[2], batch) isEqualToString:@"keyDown"]);
      CHECK([nv::apple::payload_dictionary_from_event(span[2], batch)[@"key"] isEqualToString:@"Enter"]);
      CHECK([nv::apple::event_name(span[3], batch) isEqualToString:@"customPing"]);
      CHECK([nv::apple::payload_dictionary_from_event(span[3], batch)[@"value"][@"msg"] isEqualToString:@"ok"]);
    }

    // 7e. FlatResource kind validation rejects `nv.res.draw_list` payloads on `nv.image` lookups
    //     (including the colliding `[1, 1, 0]` wire vector and valid `ImageSrc` bytes under the wrong
    //     kind), `NvAppleSceneReconciler` passes `kImageSrcKind`, and empty `EncodedBytes` (`[1, 0]`)
    //     never routes through the URL cache.
    {
      const Key64 kDrawListKind = Key64::of("nv.res.draw_list");
      // `[1, 1, 0]` = valid DrawList([Clear(0)]) and valid ImageSrc::EncodedBytes([0]).
      const std::vector<uint8_t> colliding = {1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0};
      const std::vector<uint8_t> valid_png_src = nv::image::encode_image_url(png_data_uri(4));
      auto make_img_scene = [&](Key64 kind, std::vector<uint8_t> payload, bool with_draw_holders) -> NSData * {
        Nv02FrameBuilder b(1u);
        b.declare_core_tables();
        declare_image_table(b);
        constexpr uint8_t kHolderSlot = 30u;
        const std::array<uint32_t, 1> holder_def = {0u};
        const std::array<uint8_t, 1> holder_fx = {0u};
        if (with_draw_holders) {
          b.declare({Key64::of("test.draw_holder"), Key64::of("test.draw_holder.v1"), kHolderSlot, true, 0u,
                     holder_def, holder_fx, 0u, 1u, "test.draw_holder"});
          b.create_nodes({1u, 2u, 3u, 4u});
        } else {
          b.create_nodes({1u, 2u});
        }
        b.define_resource(9u, kind, payload);
        std::array<uint32_t, NV_TABLE_IMAGE_WORDS> img{};
        std::copy(std::begin(NV_TABLE_IMAGE_DEFAULTS), std::end(NV_TABLE_IMAGE_DEFAULTS), img.begin());
        b.patch(kImageWireSlot, 2u, set_field(img, NV_TABLE_IMAGE_SRC, 9u), img);
        if (with_draw_holders) {
          b.define_resource(10u, kDrawListKind, colliding);
          b.define_resource(11u, kDrawListKind, valid_png_src);
          const std::array<uint32_t, 1> r10 = {10u}, r11 = {11u};
          b.patch(kHolderSlot, 3u, 1u, r10);
          b.patch(kHolderSlot, 4u, 1u, r11);
          b.set_children(1u, {2u, 3u, 4u});
        } else {
          b.set_children(1u, {2u});
        }
        const std::vector<uint8_t> frame = b.finish();
        return [NSData dataWithBytes:frame.data() length:frame.size()];
      };
      // Rust `WireDecoder` rejects binding a `kDrawListKind` resource directly to a core typed resource word.
      {
        Nv02FrameBuilder b(1u);
        b.declare_core_tables().create_nodes({1u, 2u});
        b.define_resource(9u, kDrawListKind, colliding);
        std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
        std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
        b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
                set_field(vis, NV_TABLE_VISUAL_BOX_SHADOWS, 9u), vis);
        b.set_children(1u, {2u});
        const std::vector<uint8_t> bad = b.finish();
        RCTNvMacComponentView *v_wire = make_view();
        CHECK(![v_wire.nvHost submitNv02Frame:[NSData dataWithBytes:bad.data() length:bad.size()]]);
      }
      // Host-side plugin lookup enforces `expectedKind` on dynamically declared `nv.image` tables too.
      {
        RCTNvMacComponentView *v_mismatch = make_view();
        [v_mismatch registerTablePlugin:nv::image::apple::make_image_view_component()];
        CHECK([v_mismatch.nvHost submitNv02Frame:make_img_scene(kDrawListKind, colliding, false)]);
        CHECK(((NvAppleImageView *)[v_mismatch nativeViewForNodeId:2u]).image == nil);
      }
      // Host-side lookup enforces `expectedKind` on live runtime resources (colliding `[1, 1, 0]` and PNG bytes).
      RCTNvMacComponentView *v1 = make_view();
      [v1 registerTablePlugin:nv::image::apple::make_image_view_component()];
      CHECK([v1.nvHost submitNv02Frame:make_img_scene(nv::image::kImageSrcKind, valid_png_src, true)]);
      CHECK(((NvAppleImageView *)[v1 nativeViewForNodeId:2u]).image != nil);
      CHECK([v1.nvHost resourceBytesForId:9u expectedKind:nv::image::kImageSrcKind.value] != nil);
      CHECK([v1.nvHost resourceBytesForId:9u expectedKind:kDrawListKind.value] == nil);
      NSData *draw10 = [v1.nvHost resourceBytesForId:10u expectedKind:kDrawListKind.value];
      CHECK(draw10 != nil && draw10.length == colliding.size());
      CHECK([v1.nvHost resourceBytesForId:10u expectedKind:nv::image::kImageSrcKind.value] == nil);
      CHECK([v1.nvHost resourceBytesForId:11u expectedKind:kDrawListKind.value] != nil);
      CHECK([v1.nvHost resourceBytesForId:11u expectedKind:nv::image::kImageSrcKind.value] == nil);
      // Direct `NvAppleSceneReconciler` check: requests `kImageSrcKind`, rejects mismatched kind.
      {
        auto sess = nv::host::RuntimeSession::create(nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION));
        CHECK(sess.has_value());
        NSData *f = make_img_scene(nv::image::kImageSrcKind, valid_png_src, false);
        CHECK(sess->submit_nv02(std::span<const uint8_t>(static_cast<const uint8_t *>(f.bytes), f.length)) == NV_RUNTIME_OK);
        __block uint64_t seen_kind = 0u;
        RCTNvMacComponentView *adapter = make_view();
        NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc]
            initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter
                  resources:^NSData *(uint32_t rid, uint64_t expectedKind) {
                    seen_kind = expectedKind;
                    // Pretend resource 9 had kind `kDrawListKind`: provider must reject `kImageSrcKind`.
                    if (rid != 9u || expectedKind != kDrawListKind.value) return nil;
                    return [NSData dataWithBytes:valid_png_src.data() length:valid_png_src.size()];
                  }];
        [rec registerTablePlugin:nv::image::apple::make_image_view_component()];
        auto guard = sess->acquire_scene();
        CHECK(guard.has_value());
        [rec syncFromScene:guard->reader()];
        CHECK(seen_kind == nv::image::kImageSrcKind.value);
        NvAppleImageView *iv = (NvAppleImageView *)[rec nativeViewForNodeId:2u];
        CHECK([iv isKindOfClass:[NvAppleImageView class]] && iv.image == nil);
      }
      // Empty `EncodedBytes` (`[1, 0]`) under `kImageSrcKind` yields nil and never hits URL cache.
      RCTNvMacComponentView *v4 = make_view();
      [v4 registerTablePlugin:nv::image::apple::make_image_view_component()];
      CHECK([v4.nvHost submitNv02Frame:make_img_scene(nv::image::kImageSrcKind, nv::image::encode_image_bytes({}), false)]);
      CHECK(((NvAppleImageView *)[v4 nativeViewForNodeId:2u]).image == nil);
    }

    // 7b. The root's style paints on the host view: its radius follows the host's size (CSS
    //     scales `radius.full` down to half the shorter side; above that CA draws nothing).
    {
      RCTNvMacComponentView *pill = make_view();
      CHECK([pill.nvHost submitNv02Frame:rounded_root_scene()]);
      CHECK(near(pill.layer.cornerRadius, 150.0) && pill.layer.backgroundColor != nil);
      [pill setFrameSize:NSMakeSize(200, 80)];
      CHECK(near(pill.layer.cornerRadius, 40.0));
      [pill setFrameSize:NSMakeSize(600, 500)];
      CHECK(near(pill.layer.cornerRadius, 250.0));
      CHECK(oversized_corner_radii(pill) == 0u);
    }

    // 8. Pairing errors surface the runtime's diagnostics.
    CHECK(![scene connectPairedEndpoint:@"" token:@"" surfaceId:1u error:&err] && err.localizedDescription.length > 0);
    CHECK(!scene.isPaired);

    // 9. Real Rust apps (`check-all.sh`: kitchen-sink + studio `cdylib`s) mount, render text, and
    //    reload with state.
    for (const char *env : {"NV_TEST_KITCHEN_SINK_DYLIB", "NV_TEST_STUDIO_DYLIB"}) {
      const char *dylib = std::getenv(env);
      if (dylib == nullptr || *dylib == '\0') continue;
      RCTNvMacComponentView *real = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 768)];
      [real registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
      [real registerTablePlugin:nv::image::apple::make_image_view_component()];
      CHECK([real loadNvDylibAtPath:@(dylib) surfaceId:11u error:&err]);
      // Async apps (reactive tasks) render after a runtime wake, delivered through the main queue.
      for (int i = 0; i < 200 && real.nvNodeCount <= 10u; ++i) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
      }
      CHECK(real.nvNodeCount > 10u);
      NSUInteger labels = 0;
      for (NSTextField *field in views_of_class(real, [NSTextField class])) labels += field.stringValue.length > 0 ? 1u : 0u;
      CHECK(labels > 0u);
      // No label's text exceeds the frame layout gave it, and no pill loses its background.
      const auto check_fit = [&](const char *section) {
        [real layoutSubtreeIfNeeded];
        NSArray<NSString *> *clipped = clipped_labels(real);
        for (NSString *c in clipped) std::fprintf(stderr, "  clipped label (%s, %s): %s\n", env, section, c.UTF8String);
        CHECK(clipped.count == 0u);
        CHECK(oversized_corner_radii(real) == 0u);
      };
      check_fit("initial");
      if (std::strcmp(env, "NV_TEST_KITCHEN_SINK_DYLIB") == 0) {
        // Vector Graphics section: 36 `nv.svg` nodes (10 icons, 5 tones, 3 mixed, 2 tint,
        // 4 fill-rule, 3 curves, 6 sizes, 3 meet boxes), each a CoreGraphics view holding its
        // picture bytes.
        CHECK([real applyPropsDictionary:@{@"section" : @"vector"}]);
        NSArray *svgs = @[];
        for (int i = 0; i < 200 && svgs.count < 36u; ++i) {
          [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
          svgs = views_of_class(real, [NvApplePaintHostView class]);
        }
        CHECK(svgs.count == 36u);
        NSUInteger icons = 0, meetWide = 0;
        for (NvApplePaintHostView *svg in svgs) {
          CHECK(svg.hasPaintPayload && svg.paintPayloadLength > 16u && svg.redrawCount >= 1u);
          icons += NSEqualSizes(svg.bounds.size, NSMakeSize(24, 24)) ? 1u : 0u;
          meetWide += NSEqualSizes(svg.bounds.size, NSMakeSize(168, 56)) ? 1u : 0u;
        }
        CHECK(icons == 11u && meetWide == 1u);  // 10 icons + the 24 pt size tile
        check_fit("vector");
        // Opt-in QA snapshot (same `NV_KS_QA_DIR` as the web E2E), drawn in-process.
        if (const char *qa = std::getenv("NV_KS_QA_DIR"); qa != nullptr && *qa != '\0') {
          NSBitmapImageRep *rep = [real bitmapImageRepForCachingDisplayInRect:real.bounds];
          [real cacheDisplayInRect:real.bounds toBitmapImageRep:rep];
          NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
          CHECK([png writeToFile:[@(qa) stringByAppendingPathComponent:@"macos-vector.png"] atomically:YES]);
        }
        std::printf("  kitchen-sink vector section: %lu NvApplePaintHostView\n", static_cast<unsigned long>(svgs.count));
        // Edge-to-edge hosts (iOS) report the system bars as safe-area insets; the shell keeps its
        // text out of them (its toolbar's background still bleeds under the status bar).
        const NSEdgeInsets unsafe = NSEdgeInsetsMake(59.0, 44.0, 34.0, 44.0);
        uint8_t insets[NV_WINDOW_SAFE_AREA_INSETS_BYTES];
        nv::apple::encode_safe_area_insets_le(59.0f, 44.0f, 34.0f, 44.0f, insets);
        CHECK([real.nvHost pushHostEvent:NV_EVENT_WINDOW_SAFE_AREA_INSETS serviceId:NV_SERVICE_WINDOW bytes:insets
                                   length:sizeof insets]);
        NSArray<NSString *> *unsafeLabels = labels_in_unsafe_area(real, unsafe);
        for (int i = 0; i < 200 && unsafeLabels.count > 0u; ++i) {
          [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
          [real layoutSubtreeIfNeeded];
          unsafeLabels = labels_in_unsafe_area(real, unsafe);
        }
        for (NSString *l in unsafeLabels) std::fprintf(stderr, "  label under a system bar: %s\n", l.UTF8String);
        CHECK(unsafeLabels.count == 0u);
        nv::apple::encode_safe_area_insets_le(0.0f, 0.0f, 0.0f, 0.0f, insets);
        CHECK([real.nvHost pushHostEvent:NV_EVENT_WINDOW_SAFE_AREA_INSETS serviceId:NV_SERVICE_WINDOW bytes:insets
                                   length:sizeof insets]);
      }
      const uint32_t before = real.nvNodeCount;
      CHECK([real reloadNvDylibAtPath:@(dylib) error:&err]);
      for (int i = 0; i < 200 && real.nvNodeCount < before; ++i) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
      }
      CHECK(real.nvNodeCount == before);
      std::printf("  real app %s: %u nodes, %lu labels\n", env, real.nvNodeCount, static_cast<unsigned long>(labels));
    }

    // 10. Apple accessibility: `aria-current` and `aria-selected` expose element + selected state,
    //     and clearing `aria-current` across frames clears both `accessibilitySelected` and element exposure.
    {
      NSView *v = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 80, 32)];
      nv::apple::NodeSemantics sem{};
      sem.role = nv::apple::A11yRole::Group;
      sem.current = NV_ARIA_CURRENT_PAGE;
      nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
      CHECK(v.accessibilityElement == YES);
      CHECK(v.accessibilitySelected == YES);

      // Frame 2: clear `current` -> accessibilitySelected clears back to NO and plain Group hides.
      sem.current.reset();
      nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
      CHECK(v.accessibilitySelected == NO);
      CHECK(v.accessibilityElement == NO);

      // Frame 3: explicit `selected = TRUE` without `current` exposes element + selected=YES;
      // `selected = FALSE` clears selected back to NO while staying exposed.
      sem.selected = NV_ARIA_TRI_STATE_TRUE;
      nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
      CHECK(v.accessibilityElement == YES);
      CHECK(v.accessibilitySelected == YES);

      sem.selected = NV_ARIA_TRI_STATE_FALSE;
      nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
      CHECK(v.accessibilityElement == YES);
      CHECK(v.accessibilitySelected == NO);
    }

    // 11. Apple layer style dirty-gating: opacity-only update keeps outline CGPath & layer colors intact.
    {
      CALayer *parent = [CALayer layer];
      CALayer *layer = [CALayer layer];
      layer.frame = CGRectMake(10, 10, 100, 50);
      [parent addSublayer:layer];
      nv::apple::NodeStyle st{};
      st.background_rgba = 0xFF336699u;
      st.border_rgba = 0xFF112233u;
      st.border_width = 2.0f;
      st.border_radius = 8.0f;
      st.outline_rgba = 0xFF0000FFu;
      st.outline_width = 2.0f;
      st.outline_offset = 2.0f;
      st.clips_children = true;
      st.visible = true;
      st.opacity = 1.0f;
      nv::apple::apply_common_layer_style(layer, st, CGSizeMake(100, 50));
      CAShapeLayer *outline = nil;
      for (CALayer *sub in parent.sublayers) {
        if ([sub isKindOfClass:[CAShapeLayer class]]) { outline = static_cast<CAShapeLayer *>(sub); break; }
      }
      CHECK(outline != nil);
      CGPathRef initialPath = outline.path;
      CGColorRef initialBg = layer.backgroundColor;
      CHECK(initialPath != nullptr);
      CHECK(initialBg != nullptr);

      // Opacity-only change must update layer + sibling outline opacity without recreating outline.path or bg color.
      st.opacity = 0.4f;
      nv::apple::apply_common_layer_style(layer, st, CGSizeMake(100, 50));
      CHECK(std::fabs(layer.opacity - 0.4f) < 1e-4f);
      CHECK(std::fabs(outline.opacity - 0.4f) < 1e-4f);
      CHECK(outline.path == initialPath);
      CHECK(layer.backgroundColor == initialBg);

      // Geometry change (box resize) updates outline.path.
      nv::apple::apply_common_layer_style(layer, st, CGSizeMake(140, 50));
      CHECK(outline.path != initialPath);
      nv::apple::remove_outline_layer(layer);
    }

    // 12. VoiceOver bidirectional actions on NvAppleContainerView (Press, ShowMenu, Increment, Decrement, Slider value, disabled guard).
    {
      A11yActionSpy::log.clear();
      auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
      auto f32_bits = [](float f) {
        uint32_t b = 0u;
        std::memcpy(&b, &f, sizeof b);
        return b;
      };
      Nv02FrameBuilder b;
      b.declare_core_tables();
      b.create_nodes({1u, 2u, 3u, 4u, 5u});
      b.set_children(1u, {2u, 3u, 4u, 5u});
      const uint32_t btn = 2u, slider = 3u, disabled = 4u, sw = 5u;

      auto set_size = [&](uint32_t id, float w, float h) {
        std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
        std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
        b.patch(slot(NV_TABLE_LAYOUT_KEY), id,
                set_field(lay, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(w)) |
                    set_field(lay, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(h)),
                lay);
      };
      set_size(btn, 100.0f, 40.0f);
      set_size(slider, 120.0f, 30.0f);
      set_size(disabled, 80.0f, 30.0f);
      set_size(sw, 60.0f, 30.0f);

      std::array<uint32_t, NV_TABLE_ACCESSIBILITY_WORDS> a11y{};
      std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
      b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), btn, set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON), a11y);
      b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), btn, NV_TABLE_ACCESSIBILITY_LABEL.word, "Run");

      std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
      b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), slider,
              set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_SLIDER) |
                  set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_MIN, f32_bits(0.0f)) |
                  set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_MAX, f32_bits(100.0f)) |
                  set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_NOW, f32_bits(40.0f)),
              a11y);
      b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), slider, NV_TABLE_ACCESSIBILITY_LABEL.word, "Volume");

      std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
      b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), disabled, set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON), a11y);
      b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), disabled, NV_TABLE_ACCESSIBILITY_LABEL.word, "Disabled");

      std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
      b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), sw,
              set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_SWITCH) |
                  set_field(a11y, NV_TABLE_ACCESSIBILITY_CHECKED, NV_ARIA_TRI_STATE_TRUE),
              a11y);
      b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), sw, NV_TABLE_ACCESSIBILITY_LABEL.word, "Dark mode");

      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      inter[NV_TABLE_INTERACTION_EVENTS_WORD] = 1u << NV_INTERACTION_EVENT_PRESS;
      b.patch(slot(NV_TABLE_INTERACTION_KEY), btn, 1u << NV_TABLE_INTERACTION_EVENTS_WORD, inter);
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      inter[NV_TABLE_INTERACTION_EVENTS_WORD] = 1u << NV_INTERACTION_EVENT_PRESS;
      b.patch(slot(NV_TABLE_INTERACTION_KEY), disabled,
              (1u << NV_TABLE_INTERACTION_EVENTS_WORD) | set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u),
              inter);
      A11yActionSpy::frame_buf = b.finish();

      RCTNvMacComponentView *sv = make_view();
      CHECK([sv attachNvInterface:&A11yActionSpy::get_interface surfaceId:1u]);
      NSView *btnView = [sv nativeViewForNodeId:btn];
      NSView *sliderView = [sv nativeViewForNodeId:slider];
      NSView *disView = [sv nativeViewForNodeId:disabled];
      NSView *swView = [sv nativeViewForNodeId:sw];
      CHECK(btnView != nil && sliderView != nil && disView != nil && swView != nil);
      CHECK([sliderView.accessibilityRole isEqualToString:NSAccessibilitySliderRole]);
      CHECK([sliderView.accessibilityMinValue isEqual:@0.0f]);
      CHECK([sliderView.accessibilityMaxValue isEqual:@100.0f]);
      CHECK([sliderView.accessibilityValue isEqual:@40.0f]);
      CHECK([swView.accessibilitySubrole isEqualToString:NSAccessibilitySwitchSubrole]);
      CHECK([swView.accessibilityValue isEqual:@1]);

      // Verify custom plugin accessibilitySubrole is never clobbered on non-Switch nodes.
      NSView *pluginView = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 40, 20)];
      pluginView.accessibilitySubrole = NSAccessibilitySearchFieldSubrole;
      nv::apple::NodeSemantics textSem{};
      textSem.role = nv::apple::A11yRole::TextBox;
      nv::apple::apply_node_accessibility(pluginView, nv::apple::NodeKind::Container, textSem);
      CHECK([pluginView.accessibilitySubrole isEqualToString:NSAccessibilitySearchFieldSubrole]);

      CHECK([btnView accessibilityPerformPress]);
      CHECK([btnView accessibilityPerformShowMenu]);
      CHECK([sliderView accessibilityPerformIncrement]);
      CHECK([sliderView accessibilityPerformDecrement]);
      [sliderView setAccessibilityValue:@72.5];
      CHECK(![disView accessibilityPerformPress]);
      CHECK(![disView accessibilityPerformShowMenu]);

      bool saw_press = false, saw_menu = false, saw_inc = false, saw_dec = false, saw_num = false, saw_disabled = false;
      for (const auto &r : A11yActionSpy::log) {
        if (r.node == disabled) saw_disabled = true;
        if (r.node == btn && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_PRESS) saw_press = true;
        if (r.node == btn && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_CONTEXT_MENU) saw_menu = true;
        if (r.node == slider && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_KEY_DOWN && r.key == "ArrowRight") saw_inc = true;
        if (r.node == slider && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_KEY_DOWN && r.key == "ArrowLeft") saw_dec = true;
        if (r.node == slider && r.is_custom && r.custom_name == "setnumericvalue" && r.custom_data.size() == 8u) {
          double v = 0.0;
          std::memcpy(&v, r.custom_data.data(), sizeof(v));
          if (std::fabs(v - 72.5) < 1e-6) saw_num = true;
        }
      }
      CHECK(saw_press && saw_menu && saw_inc && saw_dec && saw_num && !saw_disabled);
    }

    std::printf("macos_shell_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}