// Apple (`nv::native_component_apple`) leaf over a live in-process app on a real AppKit host:
// - registered factory: create with verbatim props bytes, update on changed bytes only (not on a
//   new resource id with equal bytes), events back to the app as custom events (name + payload,
//   also from a background thread), NV children mounted into the factory's child container;
// - unknown and oversized names: placeholder views (label, policy fill) and exactly one
//   diagnostic per name across nodes;
// - a rename remounts through the subtag (old view released, new factory creates);
// - a factory registered after host start serves nodes mounted afterwards; removal releases.

#import <nv/native_component/apple/plugin.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/host/xxh64.hpp>
#include <nv/native_component/core.hpp>
#include <nv/native_component/nv_native_component_policy.generated.h>
#include <nv/native_component/nv_native_component_tables.generated.h>
#include <nv/native_component/testing/rating_card_codec.hpp>

#include <fcntl.h>
#include <unistd.h>

#include <array>
#include <string>
#include <vector>

@interface NvTestFactory : NSObject <NvNativeComponentFactory>
@property (nonatomic) NSInteger created, updated, released;
@property (nonatomic, strong) NSData *lastProps;
@property (nonatomic, copy) NvNativeComponentEmit emit;
@property (nonatomic, strong) NSView *lastView, *lastContainer, *releasedView;
@end

@implementation NvTestFactory
- (NSView *)createViewWithProps:(NSData *)props emit:(NvNativeComponentEmit)emit {
  ++_created;
  _lastProps = props;
  _emit = emit;
  _lastView = [[NSView alloc] initWithFrame:NSZeroRect];
  _lastContainer = [[NSView alloc] initWithFrame:NSZeroRect];
  [_lastView addSubview:_lastContainer];
  return _lastView;
}
- (void)updateView:(NSView *)view props:(NSData *)props {
  if (view == _lastView) ++_updated;
  _lastProps = props;
}
- (void)releaseView:(NSView *)view {
  ++_released;
  _releasedView = view;
}
- (NSView *)childContainerForView:(NSView *)view {
  return view.subviews.firstObject;
}
@end

@interface NvRatingCardFactory : NSObject <NvNativeComponentFactory>
@property (nonatomic, strong) NSTextField *lastLabel;
@property (nonatomic, strong) NSView *lastView, *lastContainer;
@property (nonatomic, copy) NvNativeComponentEmit emit;
@end

@implementation NvRatingCardFactory
- (void)applyProps:(NSData *)props toLabel:(NSTextField *)label {
  const auto span = props.length > 0u
                        ? std::span<const uint8_t>(static_cast<const uint8_t *>(props.bytes), props.length)
                        : std::span<const uint8_t>();
  const auto decoded = nv::native_component::testing::decode_rating_card_props(span);
  const std::string text = nv::native_component::testing::format_rating_card_summary(decoded);
  label.stringValue = [[NSString alloc] initWithBytes:text.data() length:text.size() encoding:NSUTF8StringEncoding] ?: @"";
}
- (NSView *)createViewWithProps:(NSData *)props emit:(NvNativeComponentEmit)emit {
  _emit = emit;
  _lastView = [[NSView alloc] initWithFrame:NSZeroRect];
  _lastLabel = [NSTextField labelWithString:@""];
  _lastContainer = [[NSView alloc] initWithFrame:NSZeroRect];
  [self applyProps:props toLabel:_lastLabel];
  [_lastView addSubview:_lastLabel];
  [_lastView addSubview:_lastContainer];
  return _lastView;
}
- (void)updateView:(NSView *)view props:(NSData *)props {
  if (view == _lastView && _lastLabel != nil) {
    [self applyProps:props toLabel:_lastLabel];
  }
}
- (NSView *)childContainerForView:(NSView *)view {
  return view == _lastView ? _lastContainer : nil;
}
@end

/// Only the required methods: the optional `releaseView:` / `childContainerForView:` are skipped.
@interface NvTestMinimalFactory : NSObject <NvNativeComponentFactory>
@property (nonatomic) NSInteger created;
@property (nonatomic, strong) NSData *lastProps;
@end

@implementation NvTestMinimalFactory
- (NSView *)createViewWithProps:(NSData *)props emit:(NvNativeComponentEmit)emit {
  (void)emit;
  ++_created;
  _lastProps = props;
  return [[NSView alloc] initWithFrame:NSZeroRect];
}
- (void)updateView:(NSView *)view props:(NSData *)props {
  (void)view;
  _lastProps = props;
}
@end

namespace {

constexpr uint8_t kSlot = 21u;
constexpr uint32_t kGauge = 2u, kMissing = 3u, kOversized = 4u, kMissing2 = 5u, kLate = 6u, kChild = 7u;
const std::array<uint8_t, 8> kP1{0x81, 0xA1, 0x61, 0x01, 0x02, 0x03, 0x04, 0x05};
const std::array<uint8_t, 8> kP2{0x81, 0xA1, 0x61, 0x09, 0x08, 0x07, 0x06, 0x05};
const std::string kOversizedName(NV_NATIVE_COMPONENT_MAX_NAME_BYTES + 1u, 'x');

struct Recorded {
  uint32_t node;
  std::string name;
  std::vector<uint8_t> payload;
};

void row(Nv02FrameBuilder &b, uint32_t node, std::string_view name, uint32_t props_id) {
  std::array<uint32_t, NV_TABLE_NATIVE_COMPONENT_WORDS> words{};
  std::copy(std::begin(NV_TABLE_NATIVE_COMPONENT_DEFAULTS), std::end(NV_TABLE_NATIVE_COMPONENT_DEFAULTS), words.begin());
  const uint32_t mask = set_field(words, NV_TABLE_NATIVE_COMPONENT_PROPS, props_id);
  b.patch(kSlot, node, mask, words);
  b.set_string(kSlot, node, NV_TABLE_NATIVE_COMPONENT_COMPONENT.word, name);
}

/// Steps advance on the custom event `step`; every other custom event is recorded.
struct NcApp {
  static inline int step = 0;
  static inline std::string gauge_name = "NvTestGauge";
  static inline std::vector<Recorded> events;
  bool dirty = true;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) { return new NcApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<NcApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<NcApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    switch (step) {
      case 0:
        b.declare_core_tables().declare({Key64{NV_TABLE_NATIVE_COMPONENT_KEY}, Key64{NV_TABLE_NATIVE_COMPONENT_SCHEMA_HASH},
                                         kSlot, NV_TABLE_NATIVE_COMPONENT_DENSE == 0,
                                         static_cast<uint16_t>(NV_TABLE_NATIVE_COMPONENT_FLAGS),
                                         NV_TABLE_NATIVE_COMPONENT_DEFAULTS, NV_TABLE_NATIVE_COMPONENT_WORD_EFFECTS,
                                         NV_TABLE_NATIVE_COMPONENT_STR_WORDS, NV_TABLE_NATIVE_COMPONENT_RESOURCE_WORDS,
                                         "nv.native_component",
                                         static_cast<uint8_t>(NV_TABLE_NATIVE_COMPONENT_REALIZATION_PRIORITY)});
        b.create_nodes({1u, kGauge, kMissing, kOversized, kMissing2, kChild});
        b.define_resource(1u, Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP1));
        row(b, kGauge, gauge_name, 1u);
        row(b, kMissing, "Missing", 0u);
        row(b, kOversized, kOversizedName, 0u);
        row(b, kMissing2, "Missing", 0u);
        b.set_children(1u, {kGauge, kMissing, kOversized, kMissing2});
        b.set_children(kGauge, {kChild});
        break;
      case 1:  // changed bytes → update
        b.define_resource(2u, Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP2));
        row(b, kGauge, gauge_name, 2u);
        break;
      case 2:  // new resource id, equal bytes → no update
        b.define_resource(3u, Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP2));
        row(b, kGauge, gauge_name, 3u);
        break;
      case 3:  // rename → remount through the subtag
        row(b, kGauge, gauge_name, 3u);
        break;
      case 4:  // late-registered factory serves a newly mounted node
        b.create_nodes({kLate});
        b.define_resource(4u, Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP1));
        row(b, kLate, "Missing", 4u);
        b.set_children(1u, {kGauge, kOversized, kMissing2, kLate}).remove_nodes({kMissing});
        break;
      default:  // removal releases
        b.set_children(1u, {kOversized, kMissing2, kLate}).remove_nodes({kGauge, kChild});
        break;
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<NcApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      const std::string_view name = nv::host::event_custom_name(ev, batch);
      if (name.empty()) continue;
      if (name == "step") {
        ++step;
        app->dirty = true;
        continue;
      }
      const auto data = nv::host::event_custom_data(ev, batch);
      events.push_back({ev.node, std::string(name), {data.begin(), data.end()}});
    }
    return app->dirty ? 1u : 0u;
  }
};

/// Captures this process's stderr (where `NSLog` writes) while `fn` runs.
template <class Fn>
std::string capture_stderr(Fn &&fn) {
  char path[] = "/tmp/nv_native_component_stderr.XXXXXX";
  const int fd = mkstemp(path);
  fflush(stderr);
  const int saved = dup(STDERR_FILENO);
  dup2(fd, STDERR_FILENO);
  fn();
  fflush(stderr);
  dup2(saved, STDERR_FILENO);
  close(saved);
  std::string out;
  lseek(fd, 0, SEEK_SET);
  char buf[4096];
  for (ssize_t n; (n = read(fd, buf, sizeof buf)) > 0;) out.append(buf, static_cast<size_t>(n));
  close(fd);
  unlink(path);
  return out;
}

size_t count(const std::string &hay, const std::string &needle) {
  size_t n = 0u;
  for (size_t at = hay.find(needle); at != std::string::npos; at = hay.find(needle, at + needle.size())) ++n;
  return n;
}

bool bytes_eq(NSData *data, std::span<const uint8_t> bytes) {
  return data.length == bytes.size() && std::memcmp(data.bytes, bytes.data(), bytes.size()) == 0;
}

void step(RCTNvMacComponentView *view) {
  [view.nvHost dispatchCustomEvent:@"step" payloadBytes:nil onNodeId:1u flags:NV_EVENT_FLAG_NO_BUBBLE];
}

void pump_main() {
  for (int i = 0; i < 5; ++i) [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
}

void test_native_component_lifecycle() {
  // The rename must change the 8-bit subtag, else the node keeps its view (by design, warned).
  CHECK(static_cast<uint8_t>(nv::host::xxh64(std::string_view("NvTestGauge"))) !=
        static_cast<uint8_t>(nv::host::xxh64(std::string_view("NvTestSwitch"))));

  NvTestFactory *gauge = [NvTestFactory new];
  NvTestMinimalFactory *sw = [NvTestMinimalFactory new];
  [NvNativeComponentRegistry registerFactory:gauge forName:@"NvTestGauge"];
  [NvNativeComponentRegistry registerFactory:sw forName:@"NvTestSwitch"];

  RCTNvMacComponentView *view = macos_test::make_view();
  [view registerTablePlugin:nv::native_component::apple::make_native_component_view_component()];
  BOOL attached = NO;
  const std::string log = capture_stderr([&] { attached = [view attachNvInterface:&NcApp::get_interface surfaceId:91u]; });
  CHECK(attached);
  if (!attached || gauge.emit == nil) {
    std::fprintf(stderr, "attach failed (host %s); host log:\n%s\n", view.nvHost != nil ? "live" : "nil", log.c_str());
    return;
  }

  // Registered: the factory's view with verbatim props; NV children go to its child container.
  CHECK(gauge.created == 1 && bytes_eq(gauge.lastProps, kP1));
  CHECK([view nativeViewForNodeId:kGauge] == gauge.lastView);
  CHECK([view nativeViewForNodeId:kChild].superview == gauge.lastContainer);

  // Unknown + oversized names: placeholders, one diagnostic per name across nodes.
  NvNativeComponentPlaceholderView *missing = (NvNativeComponentPlaceholderView *)[view nativeViewForNodeId:kMissing];
  CHECK([missing isKindOfClass:[NvNativeComponentPlaceholderView class]]);
  CHECK([missing.label isEqualToString:@"Unregistered native component: Missing"]);
  CHECK([[view nativeViewForNodeId:kMissing2] isKindOfClass:[NvNativeComponentPlaceholderView class]]);
  CHECK([[view nativeViewForNodeId:kOversized] isKindOfClass:[NvNativeComponentPlaceholderView class]]);
  CHECK(missing.subviews.count == 1u &&
        CGColorEqualToColor(missing.subviews.firstObject.layer.backgroundColor,
                            nv::host::apple::color_from_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA).CGColor));
  CHECK(count(log, "Unregistered native component: Missing") == 1u);
  CHECK(count(log, "Unregistered native component: " + kOversizedName) == 1u);

  // Events: custom event with node + payload, from the main thread and from a background thread.
  const uint8_t payload[] = {0x81, 0xA5, 0x76, 0x61, 0x6C, 0x75, 0x65, 0x01};
  CHECK(gauge.emit(@"onChange", [NSData dataWithBytes:payload length:sizeof payload]));
  dispatch_semaphore_t done = dispatch_semaphore_create(0);
  NvNativeComponentEmit emit = gauge.emit;
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
    (void)emit(@"onBlur", nil);
    dispatch_semaphore_signal(done);
  });
  dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
  pump_main();
  CHECK(NcApp::events.size() == 2u);
  if (NcApp::events.size() == 2u) {
    CHECK(NcApp::events[0].node == kGauge && NcApp::events[0].name == "onChange");
    CHECK(NcApp::events[0].payload == std::vector<uint8_t>(std::begin(payload), std::end(payload)));
    CHECK(NcApp::events[1].node == kGauge && NcApp::events[1].name == "onBlur" && NcApp::events[1].payload.empty());
  }
  CHECK(!gauge.emit(@"", nil));

  // Changed bytes update in place; a new resource id with equal bytes does not.
  step(view);
  CHECK(gauge.created == 1 && gauge.updated == 1 && bytes_eq(gauge.lastProps, kP2));
  step(view);
  CHECK(gauge.created == 1 && gauge.updated == 1);

  // Rename: remounted through the subtag; the old view is released, the new factory creates.
  NcApp::gauge_name = "NvTestSwitch";
  NSView *oldGauge = gauge.lastView;
  step(view);
  CHECK(gauge.released == 1 && gauge.releasedView == oldGauge);
  CHECK(sw.created == 1 && bytes_eq(sw.lastProps, kP2));
  CHECK([view nativeViewForNodeId:kGauge] != oldGauge && oldGauge.superview == nil);

  // A factory registered after start serves nodes mounted afterwards; no new diagnostic.
  NvTestFactory *late = [NvTestFactory new];
  [NvNativeComponentRegistry registerFactory:late forName:@"Missing"];
  const std::string log2 = capture_stderr([&] { step(view); });
  CHECK(late.created == 1 && bytes_eq(late.lastProps, kP1));
  CHECK([view nativeViewForNodeId:kLate] == late.lastView);
  CHECK([view nativeViewForNodeId:kMissing] == nil && missing.superview == nil);
  CHECK([[view nativeViewForNodeId:kMissing2] isKindOfClass:[NvNativeComponentPlaceholderView class]]);
  CHECK(count(log2, "Unregistered native component") == 0u);

  // Removal (minimal factory: no optional release) unmounts cleanly.
  step(view);
  CHECK([view nativeViewForNodeId:kGauge] == nil && [view nativeViewForNodeId:kLate] == late.lastView);
  [view.nvHost teardownSession];
  CHECK(late.released == 1);
}

struct RatingCardApp {
  static inline int step = 0;
  static inline std::vector<Recorded> events;
  static inline std::vector<uint8_t> props1;
  static inline std::vector<uint8_t> props2;
  bool dirty = true;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) { return new RatingCardApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<RatingCardApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<RatingCardApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    Nv02FrameBuilder b(frame_id);
    constexpr uint32_t kCard = 2u, kSlotChild = 3u;
    if (step == 0) {
      b.declare_core_tables().declare({Key64{NV_TABLE_NATIVE_COMPONENT_KEY}, Key64{NV_TABLE_NATIVE_COMPONENT_SCHEMA_HASH},
                                       kSlot, NV_TABLE_NATIVE_COMPONENT_DENSE == 0,
                                       static_cast<uint16_t>(NV_TABLE_NATIVE_COMPONENT_FLAGS),
                                       NV_TABLE_NATIVE_COMPONENT_DEFAULTS, NV_TABLE_NATIVE_COMPONENT_WORD_EFFECTS,
                                       NV_TABLE_NATIVE_COMPONENT_STR_WORDS, NV_TABLE_NATIVE_COMPONENT_RESOURCE_WORDS,
                                       "nv.native_component",
                                       static_cast<uint8_t>(NV_TABLE_NATIVE_COMPONENT_REALIZATION_PRIORITY)});
      b.create_nodes({1u, kCard, kSlotChild});
      b.define_resource(1u, Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND}, props1);
      row(b, kCard, nv::native_component::testing::kRatingCardComponent, 1u);
      b.set_children(1u, {kCard}).set_children(kCard, {kSlotChild});
    } else {
      b.define_resource(2u, Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND}, props2);
      row(b, kCard, nv::native_component::testing::kRatingCardComponent, 2u);
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<RatingCardApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      const std::string_view name = nv::host::event_custom_name(ev, batch);
      if (name.empty()) continue;
      if (name == "step") {
        ++step;
        app->dirty = true;
        continue;
      }
      const auto data = nv::host::event_custom_data(ev, batch);
      events.push_back({ev.node, std::string(name), {data.begin(), data.end()}});
    }
    return app->dirty ? 1u : 0u;
  }
};

void test_rating_card_dogfood_factory() {
  namespace nct = nv::native_component::testing;
  RatingCardApp::step = 0;
  RatingCardApp::events.clear();
  RatingCardApp::props1 = nv::native_component::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Release Readiness", 3, 5, true, "detailed", 0xFF0B9EF5u, 1.0}));
  RatingCardApp::props2 = nv::native_component::encode_props_words(nct::encode_rating_card_props(
      nct::RatingCardProps{"Audio Engine Latency", 4, 5, false, "compact", 0xFF81B910u, 0.55}));

  NvRatingCardFactory *factory = [NvRatingCardFactory new];
  [NvNativeComponentRegistry registerFactory:factory forName:@"RatingCard"];

  RCTNvMacComponentView *view = macos_test::make_view();
  [view registerTablePlugin:nv::native_component::apple::make_native_component_view_component()];
  CHECK([view attachNvInterface:&RatingCardApp::get_interface surfaceId:92u]);
  CHECK([factory.lastLabel.stringValue
      isEqualToString:@"Release Readiness [3/5] detailed interactive accent=ff0b9ef5 opacity=1.00"]);
  CHECK([view nativeViewForNodeId:3u].superview == factory.lastContainer);

  step(view);
  CHECK([factory.lastLabel.stringValue
      isEqualToString:@"Audio Engine Latency [4/5] compact readonly accent=ff81b910 opacity=0.55"]);

  const auto ev_bytes = nct::encode_rate_event(5, 4, "apple");
  CHECK(factory.emit(@"onRate", [NSData dataWithBytes:ev_bytes.data() length:ev_bytes.size()]));
  CHECK(factory.emit(@"onReset", nil));
  CHECK(RatingCardApp::events.size() == 2u);
  if (RatingCardApp::events.size() == 2u) {
    CHECK(RatingCardApp::events[0].node == 2u && RatingCardApp::events[0].name == "onRate");
    const auto decoded = nct::decode_rate_event(RatingCardApp::events[0].payload);
    CHECK(decoded.has_value() && decoded->rating == 5 && decoded->previous_rating == 4 && decoded->source == "apple");
    CHECK(RatingCardApp::events[1].node == 2u && RatingCardApp::events[1].name == "onReset" &&
          RatingCardApp::events[1].payload.empty());
  }
  [view.nvHost teardownSession];
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_native_component_lifecycle();
    test_rating_card_dogfood_factory();
    std::printf("apple_native_component_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
