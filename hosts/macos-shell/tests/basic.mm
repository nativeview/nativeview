// macOS host suite over the real `libnv_runtime`: demo-app mount + styling, props, press ->
// outbound events, resize, calls re-entering from reconcile, runtime-loaded dylib error codes,
// Tier-2 reload with state, core-table scenes (`basic_scene.mm`), and real apps + accessibility
// (`basic_runtime_a11y.mm`).
#include <nv/macos_shell/testing/harness.hpp>

void run_basic_scene_tests(RCTNvMacComponentView *view);
void run_basic_runtime_a11y_tests();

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

    run_basic_scene_tests(view);
    run_basic_runtime_a11y_tests();

    std::printf("macos_shell_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
