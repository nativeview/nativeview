// Standalone macOS AppKit showcase for `packages/modules/native-component/apple`.
//
// Mounts a registered `RatingCard` AppKit `NSView` factory (`NvNativeComponentFactory`) decoding
// `NvBinValue` props and emitting `onRate`/`onReset` custom events back to `ScriptedApp` alongside
// an unregistered `LegacyUnregisteredBanner` node displaying `NvNativeComponentPlaceholderView`.

#import <AppKit/AppKit.h>
#import <nv/apple/appkit_surface_view.h>
#import <nv/apple/component_host.h>
#import <nv/native_component/apple/plugin.h>

#include <nv/host/testing/scripted_app.hpp>
#include <nv/native_component/core.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <string_view>
#include <vector>

namespace nc = nv::native_component;
namespace nct = nv::native_component::testing;

namespace {

constexpr uint32_t kRatingNodeId = 2u;
constexpr uint32_t kPlaceholderNodeId = 3u;
constexpr uint32_t kPropsResourceId = 10u;

NSString *to_ns_string(std::string_view sv) {
  if (sv.empty()) return @"";
  NSString *s = [[NSString alloc] initWithBytes:sv.data() length:sv.size() encoding:NSUTF8StringEncoding];
  return s ?: @"";
}

void pump_main_loop(int rounds = 5) {
  for (int i = 0; i < rounds; ++i) {
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
}

}  // namespace

@interface NvShowcaseRatingCardView : NSView {
  nct::RatingCardProps _props;
}
@property (nonatomic, copy) NvNativeComponentEmit emit;
@property (nonatomic, strong) NSTextField *titleLabel;
@property (nonatomic, strong) NSTextField *summaryLabel;
@property (nonatomic, strong) NSArray<NSButton *> *starButtons;
@property (nonatomic, strong) NSButton *resetButton;
- (instancetype)initWithEmit:(NvNativeComponentEmit)emit;
- (void)applyPropsData:(NSData *)props;
- (const nct::RatingCardProps &)currentProps;
@end

@implementation NvShowcaseRatingCardView

- (instancetype)initWithEmit:(NvNativeComponentEmit)emit {
  self = [super initWithFrame:NSMakeRect(0, 0, 608, 150)];
  if (!self) return nil;
  _emit = [emit copy];
  self.wantsLayer = YES;
  self.layer.cornerRadius = 8.0;
  self.layer.borderWidth = 1.0;
  self.layer.borderColor = NSColor.separatorColor.CGColor;

  _titleLabel = [NSTextField labelWithString:@""];
  _titleLabel.frame = NSMakeRect(12, 114, 584, 22);
  _titleLabel.font = [NSFont boldSystemFontOfSize:14.0];
  [self addSubview:_titleLabel];

  _summaryLabel = [NSTextField labelWithString:@""];
  _summaryLabel.frame = NSMakeRect(12, 84, 584, 20);
  _summaryLabel.font = [NSFont monospacedSystemFontOfSize:11.0 weight:NSFontWeightRegular];
  [self addSubview:_summaryLabel];

  NSMutableArray<NSButton *> *stars = [NSMutableArray arrayWithCapacity:5];
  for (NSInteger i = 1; i <= 5; ++i) {
    NSButton *btn = [NSButton buttonWithTitle:[NSString stringWithFormat:@" %ld ", (long)i]
                                       target:self
                                       action:@selector(handleStarClick:)];
    btn.tag = i;
    btn.frame = NSMakeRect(12 + (i - 1) * 58, 28, 52, 28);
    [self addSubview:btn];
    [stars addObject:btn];
  }
  _starButtons = [stars copy];

  _resetButton = [NSButton buttonWithTitle:@"Reset" target:self action:@selector(handleResetClick:)];
  _resetButton.frame = NSMakeRect(310, 28, 72, 28);
  [self addSubview:_resetButton];
  return self;
}

- (void)applyPropsData:(NSData *)props {
  const auto span = props.length > 0u
                        ? std::span<const uint8_t>(static_cast<const uint8_t *>(props.bytes), props.length)
                        : std::span<const uint8_t>();
  _props = nct::decode_rating_card_props(span);
  _titleLabel.stringValue = to_ns_string(_props.title);
  _summaryLabel.stringValue = to_ns_string(nct::format_rating_card_summary(_props));

  const int maxR = std::clamp(_props.max_rating, 1, 5);
  for (int i = 0; i < 5; ++i) {
    NSButton *btn = _starButtons[static_cast<NSUInteger>(i)];
    btn.hidden = (i >= maxR);
    btn.enabled = _props.interactive ? YES : NO;
    btn.title = i < _props.rating ? [NSString stringWithFormat:@"[%d]", i + 1]
                                  : [NSString stringWithFormat:@" %d ", i + 1];
  }
  _resetButton.enabled = _props.interactive ? YES : NO;
}

- (const nct::RatingCardProps &)currentProps {
  return _props;
}

- (void)handleStarClick:(NSButton *)sender {
  if (!_props.interactive || _emit == nil) return;
  const int32_t star = static_cast<int32_t>(sender.tag);
  const auto bytes = nct::encode_rate_event(star, _props.rating, "macos-star-" + std::to_string(star));
  NSData *payload = [NSData dataWithBytes:bytes.data() length:bytes.size()];
  (void)_emit(@"onRate", payload);
}

- (void)handleResetClick:(id)sender {
  (void)sender;
  if (!_props.interactive || _emit == nil) return;
  (void)_emit(@"onReset", nil);
}

@end

@interface NvShowcaseRatingCardFactory : NSObject <NvNativeComponentFactory>
@property (nonatomic) NSInteger createCount;
@property (nonatomic) NSInteger updateCount;
@property (nonatomic) NSInteger releaseCount;
@end

@implementation NvShowcaseRatingCardFactory

- (NSView *)createViewWithProps:(NSData *)props emit:(NvNativeComponentEmit)emit {
  ++_createCount;
  NvShowcaseRatingCardView *card = [[NvShowcaseRatingCardView alloc] initWithEmit:emit];
  [card applyPropsData:props];
  return card;
}

- (void)updateView:(NSView *)view props:(NSData *)props {
  ++_updateCount;
  if ([view isKindOfClass:[NvShowcaseRatingCardView class]]) {
    [(NvShowcaseRatingCardView *)view applyPropsData:props];
  }
}

- (void)releaseView:(NSView *)view {
  ++_releaseCount;
  if ([view isKindOfClass:[NvShowcaseRatingCardView class]]) {
    ((NvShowcaseRatingCardView *)view).emit = nil;
  }
}

@end

@interface NvShowcaseWindowDelegate : NSObject <NSApplicationDelegate, NSWindowDelegate>
@end

@implementation NvShowcaseWindowDelegate

- (void)stopRunLoop {
  [NSApp stop:nil];
  NSEvent *wakeup = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                       location:NSZeroPoint
                                  modifierFlags:0
                                      timestamp:0
                                   windowNumber:0
                                        context:nil
                                        subtype:0
                                          data1:0
                                          data2:0];
  if (wakeup != nil) {
    [NSApp postEvent:wakeup atStart:YES];
  }
}

- (void)windowWillClose:(NSNotification *)notification {
  (void)notification;
  [self stopRunLoop];
}

- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender {
  (void)sender;
  [self stopRunLoop];
  return NSTerminateCancel;
}

@end

namespace {

struct ShowcaseState {
  nct::RatingCardProps props{};
  std::string secondary_component = "LegacyUnregisteredBanner";
  uint32_t next_res_id = kPropsResourceId;
  int rate_events = 0;
  int reset_events = 0;
  nct::RatingCardRateEvent last_rate{};
};

void push_rating_props(nv::host::Nv02Writer &w, ShowcaseState &st) {
  const uint32_t res_id = st.next_res_id++;
  const auto raw_props = nct::encode_rating_card_props(st.props);
  w.define_resource(res_id, nc::kPropsKind, nc::encode_props_words(raw_props));
  (void)w.set(kRatingNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, res_id);
}

void init_scene(nv::host::Nv02Writer &w, ShowcaseState &st) {
  w.create(1u);
  w.create(kRatingNodeId);
  w.create(kPlaceholderNodeId);

  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(640.0f));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(340.0f));
  w.set(kRatingNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(608.0f));
  w.set(kRatingNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(150.0f));
  w.set(kPlaceholderNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(608.0f));
  w.set(kPlaceholderNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(96.0f));

  (void)w.set_str(kRatingNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT,
                  nct::kRatingCardComponent);
  push_rating_props(w, st);

  (void)w.set_str(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT,
                  st.secondary_component);
  (void)w.set(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);

  const uint32_t kids[] = {kRatingNodeId, kPlaceholderNodeId};
  w.set_children(1u, kids);
}

void wire_events(nv::host::testing::ScriptedApp &app, ShowcaseState &state) {
  app.on_event = [&](nv::host::testing::ScriptedApp &a, const nv::host::testing::RecordedEvent &rec) {
    if (rec.ev.table != NV_TABLE_CUSTOM || rec.ev.node != kRatingNodeId) return;
    const std::string_view name = rec.custom_name();
    if (name == "onRate") {
      if (const auto ev = nct::decode_rate_event(rec.custom_data())) {
        state.rate_events += 1;
        state.last_rate = *ev;
        state.props.rating = ev->rating;
        push_rating_props(a.w, state);
      }
    } else if (name == "onReset") {
      state.reset_events += 1;
      state.props.rating = 0;
      push_rating_props(a.w, state);
    }
  };
}

int run_self_test() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    ShowcaseState state{};
    NvShowcaseRatingCardFactory *factory = [NvShowcaseRatingCardFactory new];
    [NvNativeComponentRegistry registerFactory:factory forName:to_ns_string(nct::kRatingCardComponent)];

    nv::host::testing::ScriptedApp app;
    init_scene(app.w, state);
    wire_events(app, state);

    NvAppKitSurfaceView *surface = [[NvAppKitSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, 640, 340)];
    [surface.nvHost registerTablePlugin:nv::native_component::apple::make_native_component_view_component()];
    if (![surface attachNvInterface:&nv::host::testing::ScriptedApp::get_interface surfaceId:1u]) {
      std::fprintf(stderr, "attachNvInterface failed\n");
      return 1;
    }

    auto flush = [&]() {
      [surface.nvHost dispatchCustomEvent:@"flush"
                             payloadBytes:nil
                                 onNodeId:nv::host::testing::ScriptedApp::kFlushNode
                                    flags:NV_EVENT_FLAG_NO_BUBBLE];
      pump_main_loop();
    };
    flush();

    NSView *mounted = [surface.nvHost nativeViewForNodeId:kRatingNodeId];
    if (![mounted isKindOfClass:[NvShowcaseRatingCardView class]] || factory.createCount != 1) {
      std::fprintf(stderr, "expected NvShowcaseRatingCardView mounted once (create=%ld)\n",
                   static_cast<long>(factory.createCount));
      return 2;
    }
    NvShowcaseRatingCardView *card = (NvShowcaseRatingCardView *)mounted;
    if (![card.titleLabel.stringValue isEqualToString:@"RatingCard"] || card.currentProps.rating != 3) {
      std::fprintf(stderr, "initial props mismatch\n");
      return 3;
    }

    NSView *placeholderView = [surface.nvHost nativeViewForNodeId:kPlaceholderNodeId];
    const std::string expectedPlaceholder = nc::placeholder_label("LegacyUnregisteredBanner");
    if (![placeholderView isKindOfClass:[NvNativeComponentPlaceholderView class]] ||
        ![((NvNativeComponentPlaceholderView *)placeholderView).label isEqualToString:to_ns_string(expectedPlaceholder)]) {
      std::fprintf(stderr, "placeholder view or label mismatch\n");
      return 4;
    }

    // Click star 5 -> emits onRate -> updates scene props in-place without recreating view.
    [card.starButtons[4] performClick:nil];
    flush();
    if (state.rate_events != 1 || state.last_rate.rating != 5 || state.last_rate.previous_rating != 3 ||
        state.last_rate.source != "macos-star-5") {
      std::fprintf(stderr, "onRate payload mismatch\n");
      return 5;
    }
    if (factory.createCount != 1 || factory.updateCount < 1 || card.currentProps.rating != 5) {
      std::fprintf(stderr, "expected in-place prop update (create=%ld update=%ld rating=%d)\n",
                   static_cast<long>(factory.createCount), static_cast<long>(factory.updateCount),
                   card.currentProps.rating);
      return 6;
    }

    // Click Reset -> emits onReset -> rating becomes 0.
    [card.resetButton performClick:nil];
    flush();
    if (state.reset_events != 1 || card.currentProps.rating != 0) {
      std::fprintf(stderr, "onReset failed\n");
      return 7;
    }

    // Toggle interactive=false -> buttons disable in-place.
    state.props.interactive = false;
    state.props.variant = "compact";
    push_rating_props(app.w, state);
    flush();
    if (card.starButtons[0].enabled || card.resetButton.enabled || factory.createCount != 1) {
      std::fprintf(stderr, "interactive=false did not disable buttons in-place\n");
      return 8;
    }

    [surface.nvHost teardownSession];
    pump_main_loop();
    if (factory.releaseCount != 1) {
      std::fprintf(stderr, "expected releaseCount == 1 after teardown, got %ld\n",
                   static_cast<long>(factory.releaseCount));
      return 9;
    }

    std::printf("native_component_macos_showcase --self-test: PASS (create=%ld update=%ld release=%ld rate=%d reset=%d)\n",
                static_cast<long>(factory.createCount), static_cast<long>(factory.updateCount),
                static_cast<long>(factory.releaseCount), state.rate_events, state.reset_events);
    return 0;
  }
}

}  // namespace

int main(int argc, char **argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_self_test();
    }
  }

  @autoreleasepool {
    NSApplication *app = [NSApplication sharedApplication];
    [app setActivationPolicy:NSApplicationActivationPolicyRegular];

    ShowcaseState state{};
    NvShowcaseRatingCardFactory *factory = [NvShowcaseRatingCardFactory new];
    [NvNativeComponentRegistry registerFactory:factory forName:to_ns_string(nct::kRatingCardComponent)];

    nv::host::testing::ScriptedApp scripted;
    init_scene(scripted.w, state);
    wire_events(scripted, state);

    NvShowcaseWindowDelegate *delegate = [NvShowcaseWindowDelegate new];
    app.delegate = delegate;

    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 640, 340)
                                                   styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                                              NSWindowStyleMaskResizable)
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.releasedWhenClosed = NO;
    window.delegate = delegate;
    window.title = @"NativeView Native Component — macOS AppKit Showcase";

    NvAppKitSurfaceView *surface = [[NvAppKitSurfaceView alloc] initWithFrame:window.contentView.bounds];
    surface.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [surface.nvHost registerTablePlugin:nv::native_component::apple::make_native_component_view_component()];
    if (![surface attachNvInterface:&nv::host::testing::ScriptedApp::get_interface surfaceId:1u]) {
      std::fprintf(stderr, "attachNvInterface failed\n");
      return 1;
    }
    [surface.nvHost dispatchCustomEvent:@"flush"
                           payloadBytes:nil
                               onNodeId:nv::host::testing::ScriptedApp::kFlushNode
                                  flags:NV_EVENT_FLAG_NO_BUBBLE];
    window.contentView = surface;
    [window center];
    [window makeKeyAndOrderFront:nil];
    [app activateIgnoringOtherApps:YES];
    [app run];
    window.delegate = nil;
    app.delegate = nil;
    [surface.nvHost teardownSession];
    return 0;
  }
}
