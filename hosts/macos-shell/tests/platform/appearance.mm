// Observe the window pushes at the real runtime boundary, including the first synchronous tick.
#import <nv/macos_shell/testing/harness.hpp>

namespace {

struct Traits {
  uint32_t scheme = NV_COLOR_SCHEME_NONE;
  int contrast = -1;
  unsigned changes = 0;
  unsigned contrastUpdates = 0;
  int motion = -1;
  float textScale = 0.0f;

  static void receive(void *ctx, NvHostServiceId service, uint32_t event, uint32_t, NvOwnedBuf payload) {
    if (service == NV_SERVICE_WINDOW &&
        (event == NV_EVENT_WINDOW_COLOR_SCHEME || event == NV_EVENT_WINDOW_HIGH_CONTRAST ||
         event == NV_EVENT_WINDOW_REDUCED_MOTION || event == NV_EVENT_WINDOW_TEXT_SCALE)) {
      CHECK(NSThread.isMainThread);
      uint32_t value = 0;
      CHECK(payload.len == sizeof(value));
      if (payload.len == sizeof(value)) std::memcpy(&value, payload.ptr, sizeof(value));
      auto &self = *static_cast<Traits *>(ctx);
      if (event == NV_EVENT_WINDOW_COLOR_SCHEME) {
        self.scheme = CFSwapInt32LittleToHost(value);
        ++self.changes;
      } else if (event == NV_EVENT_WINDOW_HIGH_CONTRAST) {
        self.contrast = CFSwapInt32LittleToHost(value);
        ++self.contrastUpdates;
      } else if (event == NV_EVENT_WINDOW_TEXT_SCALE) {
        const uint32_t hostBits = CFSwapInt32LittleToHost(value);
        float scale = 0.0f;
        std::memcpy(&scale, &hostBits, sizeof(scale));
        self.textScale = scale;
      } else {
        self.motion = CFSwapInt32LittleToHost(value);
      }
    }
    if (payload.release) payload.release(payload.release_ctx);
  }

  void observe(NvAppleComponentHost *host) {
    const auto *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    CHECK(api->set_host_event_callback(host.runtimeHandle, receive, this) == NV_RUNTIME_OK);
  }
};

NSWindow *make_window(NSAppearanceName name) {
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                styleMask:NSWindowStyleMaskBorderless
                                                  backing:NSBackingStoreBuffered defer:NO];
  window.releasedWhenClosed = NO;
  if (name) window.appearance = [NSAppearance appearanceNamed:name];
  return window;
}

void boot(NSAppearanceName name, uint32_t expected) {
  NSWindow *window = make_window(name);
  RCTNvMacComponentView *view = make_view();
  Traits traits;
  traits.observe(view.nvHost);
  window.contentView = view;
  __block unsigned ticks = 0;
  auto *current = &traits;
  view.nvHost.onBeforeFrame = ^{
    if (ticks++ == 0) {
      CHECK(current->scheme == expected);
      CHECK(current->contrast == NSWorkspace.sharedWorkspace.accessibilityDisplayShouldIncreaseContrast);
      CHECK(current->textScale >= 0.5f && current->textScale <= 3.5f);
    }
  };
  CHECK([view loadNvDylibAtPath:@NV_TEST_STATEFUL_DYLIB surfaceId:1u error:nil]);
  CHECK(ticks == 1 && view.nvNodeCount > 0);
  [view teardownNvSession];
  [window close];
}

void live_window_changes() {
  NSWindow *a = make_window(NSAppearanceNameAqua);
  NSWindow *b = make_window(NSAppearanceNameDarkAqua);
  RCTNvMacComponentView *view = make_view(), *other = make_view();
  Traits first, second;
  first.observe(view.nvHost);
  second.observe(other.nvHost);
  a.contentView = view;
  b.contentView = other;
  CHECK([view loadNvDylibAtPath:@NV_TEST_STATEFUL_DYLIB surfaceId:1u error:nil]);
  CHECK([other loadNvDylibAtPath:@NV_TEST_STATEFUL_DYLIB surfaceId:2u error:nil]);
  run_loop_for(0.05);  // drain attachment wakes
  __block unsigned ticks = 0;
  view.nvHost.onBeforeFrame = ^{ ++ticks; };
  const unsigned before = second.changes;
  a.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
  CHECK(first.scheme == NV_COLOR_SCHEME_DARK && second.changes == before);
  CHECK(run_loop_until(^bool { return ticks != 0; }));
  const unsigned settled = ticks;
  // Repeated notifications must not schedule an extra tick.
  const unsigned contrastBefore = first.contrastUpdates;
  NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
  [workspace.notificationCenter postNotificationName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:workspace];
  CHECK(first.contrastUpdates == contrastBefore + 1);
  CHECK(first.contrast == workspace.accessibilityDisplayShouldIncreaseContrast);
  CHECK(first.motion == workspace.accessibilityDisplayShouldReduceMotion);
  const unsigned repeated = first.changes;
  NSView *source = view.superview;
  [source willChangeValueForKey:@"effectiveAppearance"];
  [source didChangeValueForKey:@"effectiveAppearance"];
  CHECK(first.changes == repeated + 1 && first.scheme == NV_COLOR_SCHEME_DARK);
  run_loop_for(0.05);
  CHECK(ticks == settled);
  // The workspace notification above is system-wide. Window flips below are local.
  const unsigned afterWorkspace = second.changes;
  for (int i = 0; i < 10; ++i) {
    a.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    CHECK(first.scheme == NV_COLOR_SCHEME_LIGHT);
    a.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    CHECK(first.scheme == NV_COLOR_SCHEME_DARK);
  }
  a.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  CHECK(run_loop_until(^bool { return ticks > settled; }));
  CHECK(first.scheme == NV_COLOR_SCHEME_LIGHT);
  CHECK(second.scheme == NV_COLOR_SCHEME_DARK && second.changes == afterWorkspace);
  CHECK(ticks == settled + 1);

  // Reparent without destroying either window. Only the new source may publish.
  a.contentView = nil;
  b.contentView = view;
  CHECK(first.scheme == NV_COLOR_SCHEME_DARK);
  const unsigned rebound = first.changes;
  a.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
  a.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  CHECK(first.changes == rebound);
  b.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  CHECK(first.scheme == NV_COLOR_SCHEME_LIGHT);
  [view teardownNvSession];
  [other teardownNvSession];
  [a close];
  [b close];
}

void inherited_appearance() {
  NSAppearance *original = NSApp.appearance;
  NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  NSWindow *window = make_window(nil);
  RCTNvMacComponentView *view = make_view();
  Traits traits;
  traits.observe(view.nvHost);
  window.contentView = view;
  CHECK(traits.scheme == NV_COLOR_SCHEME_LIGHT);
  NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
  CHECK(traits.scheme == NV_COLOR_SCHEME_DARK);
  NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  CHECK(traits.scheme == NV_COLOR_SCHEME_LIGHT);
  [view teardownNvSession];
  [window close];
  NSApp.appearance = original;
}

void explicit_scheme() {
  NSWindow *window = make_window(NSAppearanceNameAqua);
  RCTNvMacComponentView *view = make_view();
  Traits traits;
  traits.observe(view.nvHost);
  window.contentView = view;
  Nv02FrameBuilder b;
  b.declare_core_tables().create_nodes({1u, 2u});
  std::array<uint32_t, NV_TABLE_VISUAL_WORDS> row{};
  std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), row.begin());
  b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
          set_field(row, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK), row);
  b.set_children(1u, {2u});
  const auto frame = b.finish();
  CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);
  CHECK(view.nvHost.colorScheme == NV_COLOR_SCHEME_DARK && traits.scheme == NV_COLOR_SCHEME_LIGHT);
  window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
  CHECK(traits.scheme == NV_COLOR_SCHEME_DARK);
  window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  CHECK(traits.scheme == NV_COLOR_SCHEME_LIGHT);
  CHECK([view.effectiveAppearance.name isEqualToString:NSAppearanceNameDarkAqua]);
  [view teardownNvSession];
  [window close];
}

void natural_window_teardown() {
  // Neither the window nor the embedder explicitly tears down the surface.
  NSAppearance *original = NSApp.appearance;
  for (int i = 0; i != 8; ++i) {
    Traits traits;
    __weak NSWindow *closed;
    __weak NvAppleComponentHost *host;
    __weak NSView *surface;
    @autoreleasepool {
      RCTNvMacComponentView *view = make_view();
      traits.observe(view.nvHost);
      host = view.nvHost;
      surface = view;
      @autoreleasepool {
        NSWindow *window = make_window(NSAppearanceNameDarkAqua);
        closed = window;
        window.contentView = view;
        if (i % 2) [window close];
      }
      CHECK(closed == nil);
      const unsigned before = traits.changes;
      NSApp.appearance = [NSAppearance appearanceNamed:i % 2 ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
      CHECK(traits.changes == before);
    }
    CHECK(surface == nil && host == nil);
  }
  NSApp.appearance = original;
}

void embedded_appearance() {
  NSWindow *window = make_window(NSAppearanceNameAqua);
  NSView *sidebar = [[NSView alloc] initWithFrame:window.contentView.bounds];
  NSView *other = [[NSView alloc] initWithFrame:window.contentView.bounds];
  [window.contentView addSubview:other];
  sidebar.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
  RCTNvMacComponentView *view = make_view();
  Traits traits;
  traits.observe(view.nvHost);
  // An embedder may render its first frame before the parent joins a window.
  [sidebar addSubview:view];
  CHECK(traits.scheme == NV_COLOR_SCHEME_DARK);
  [window.contentView addSubview:sidebar];
  CHECK(traits.scheme == NV_COLOR_SCHEME_DARK);
  view.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  sidebar.appearance = nil;
  CHECK(traits.scheme == NV_COLOR_SCHEME_LIGHT);
  sidebar.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
  CHECK(traits.scheme == NV_COLOR_SCHEME_DARK);
  [other addSubview:view];
  CHECK(traits.scheme == NV_COLOR_SCHEME_LIGHT);
  const unsigned before = traits.changes;
  sidebar.appearance = nil;
  CHECK(traits.changes == before);
  [view teardownNvSession];
  [window close];
}

void open_popover_appearance() {
  NSWindow *window = make_window(NSAppearanceNameAqua);
  [window setFrameOrigin:NSMakePoint(-10000, -10000)];
  RCTNvMacComponentView *view = make_view();
  window.contentView = view;
  [window orderFront:nil];
  nv::host::Nv02Writer w;
  for (uint32_t node : {1u, 2u, 3u}) w.create(node);
  w.set_children(1u, std::array{2u});
  w.set_children(2u, std::array{3u});
  CHECK(w.set(3u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(160)));
  CHECK(w.set(3u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(80)));
  CHECK(w.set(3u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN));
  CHECK(w.set(3u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_POPOVER));
  CHECK(w.set(3u, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_PRESENTATION, NV_OVERLAY_PRESENTATION_NATIVE));
  auto publish = [&](uint32_t rev, uint32_t hint) {
    CHECK(w.set(2u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, hint));
    const auto frame = w.finish(rev);
    CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);
  };
  publish(1, NV_COLOR_SCHEME_HINT_AUTO);
  NSView *content = [view nativeViewForNodeId:3u];
  CHECK(content != nil);
  if (content && run_loop_until([&] { return content.window && content.window != window; })) {
    NSWindow *portal = content.window;
    CHECK(![NvAppleComponentHost isDarkAppearance:content.effectiveAppearance]);
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    CHECK([NvAppleComponentHost isDarkAppearance:content.effectiveAppearance]);
    publish(2, NV_COLOR_SCHEME_HINT_LIGHT);
    CHECK(![NvAppleComponentHost isDarkAppearance:content.effectiveAppearance]);
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    publish(3, NV_COLOR_SCHEME_HINT_DARK);
    CHECK([NvAppleComponentHost isDarkAppearance:content.effectiveAppearance]);
    publish(4, NV_COLOR_SCHEME_HINT_AUTO);
    CHECK(![NvAppleComponentHost isDarkAppearance:content.effectiveAppearance]);
    CHECK(content.window == portal && portal.visible);
  } else {
    CHECK(false && "native popover did not open");
  }
  [view teardownNvSession];
  [window close];
}

void teardown() {
  NSWindow *window = make_window(NSAppearanceNameAqua);
  __weak NvAppleComponentHost *weakHost;
  __weak RCTNvMacComponentView *weakView;
  @autoreleasepool {
    RCTNvMacComponentView *view = make_view();
    weakHost = view.nvHost;
    weakView = view;
    window.contentView = view;
    [view teardownNvSession];
    [view teardownNvSession];
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    CHECK(view.nvHost.runtimeHandle == nullptr);
    window.contentView = nil;
  }
  CHECK(weakHost == nil && weakView == nil);
  window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  [window close];
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    boot(NSAppearanceNameAqua, NV_COLOR_SCHEME_LIGHT);
    boot(NSAppearanceNameDarkAqua, NV_COLOR_SCHEME_DARK);
    live_window_changes();
    inherited_appearance();
    explicit_scheme();
    embedded_appearance();
    open_popover_appearance();
    natural_window_teardown();
    teardown();
  }
  std::printf("macos_appearance_test: %d failure(s)\n", g_failures);
  return g_failures == 0 ? 0 : 1;
}
