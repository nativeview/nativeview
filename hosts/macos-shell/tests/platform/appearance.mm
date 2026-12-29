// Observe the window pushes at the real runtime boundary, including the first synchronous tick.
#import <nv/macos_shell/testing/harness.hpp>

namespace {

struct Traits {
  uint32_t scheme = NV_COLOR_SCHEME_NONE;
  int contrast = -1;
  unsigned changes = 0;
  unsigned contrastUpdates = 0;
  int motion = -1;

  static void receive(void *ctx, NvHostServiceId service, uint32_t event, uint32_t, NvOwnedBuf payload) {
    if (service == NV_SERVICE_WINDOW &&
        (event == NV_EVENT_WINDOW_COLOR_SCHEME || event == NV_EVENT_WINDOW_HIGH_CONTRAST ||
         event == NV_EVENT_WINDOW_REDUCED_MOTION)) {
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
  [a willChangeValueForKey:@"effectiveAppearance"];
  [a didChangeValueForKey:@"effectiveAppearance"];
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
    teardown();
  }
  std::printf("macos_appearance_test: %d failure(s)\n", g_failures);
  return g_failures == 0 ? 0 : 1;
}
