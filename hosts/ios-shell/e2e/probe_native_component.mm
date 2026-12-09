#import "probe_native_component.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import "../RCTNvComponentView.h"
#import "nv_host_modules.generated.h"

#if defined(NV_MOD_NATIVE_COMPONENT) && NV_MOD_NATIVE_COMPONENT

#import <nv/apple/component_host.h>
#import <nv/native_component/apple/plugin.h>
#include <nv/native_component/core.hpp>

#include <nv/host/platform/apple_objc.hpp>
#include <nv/host/nv02_writer.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/host/xxh64.hpp>
#include <nv/native_component/nv_native_component_policy.generated.h>
#include <nv/native_component/nv_native_component_tables.generated.h>

#include <array>
#include <cstdio>
#include <cstring>
#include <string>
#include <unistd.h>
#include <vector>

@interface NvIosTestNativeFactory : NSObject <NvNativeComponentFactory>
@property (nonatomic) NSInteger created;
@property (nonatomic) NSInteger updated;
@property (nonatomic) NSInteger released;
@property (nonatomic, strong) NSData *lastProps;
@property (nonatomic, copy) NvNativeComponentEmit emit;
@property (nonatomic, strong) UIView *lastView;
@property (nonatomic, strong) UIView *lastContainer;
@property (nonatomic, strong) UIView *releasedView;
@end

@implementation NvIosTestNativeFactory
- (UIView *)createViewWithProps:(NSData *)props emit:(NvNativeComponentEmit)emit {
  ++_created;
  _lastProps = props;
  _emit = emit;
  _lastView = [[UIView alloc] initWithFrame:CGRectZero];
  _lastContainer = [[UIView alloc] initWithFrame:CGRectZero];
  [_lastView addSubview:_lastContainer];
  return _lastView;
}
- (void)updateView:(UIView *)view props:(NSData *)props {
  if (view == _lastView) ++_updated;
  _lastProps = props;
}
- (void)releaseView:(UIView *)view {
  ++_released;
  _releasedView = view;
}
- (UIView *)childContainerForView:(UIView *)view {
  return view.subviews.firstObject;
}
@end

@interface NvIosMinimalNativeFactory : NSObject <NvNativeComponentFactory>
@property (nonatomic) NSInteger created;
@property (nonatomic, strong) NSData *lastProps;
@end

@implementation NvIosMinimalNativeFactory
- (UIView *)createViewWithProps:(NSData *)props emit:(NvNativeComponentEmit)emit {
  (void)emit;
  ++_created;
  _lastProps = props;
  return [[UIView alloc] initWithFrame:CGRectZero];
}
- (void)updateView:(UIView *)view props:(NSData *)props {
  (void)view;
  _lastProps = props;
}
@end

namespace nv::ios::e2e {
namespace {

constexpr uint32_t kRoot = 1u;
constexpr uint32_t kGauge = 2u;
constexpr uint32_t kMissing = 3u;
constexpr uint32_t kOversized = 4u;
constexpr uint32_t kMissing2 = 5u;
constexpr uint32_t kLate = 6u;
constexpr uint32_t kChild = 7u;

constexpr std::array<uint8_t, 8> kP1{0x81, 0xA1, 0x61, 0x01, 0x02, 0x03, 0x04, 0x05};
constexpr std::array<uint8_t, 8> kP2{0x81, 0xA1, 0x61, 0x09, 0x08, 0x07, 0x06, 0x05};

struct RecordedEvent {
  uint32_t node;
  uint32_t flags;
  std::string name;
  std::vector<uint8_t> payload;
};

void set_nc_box(nv::host::Nv02Writer &w, uint32_t node, float left, float top, float width, float height) {
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(left));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(top));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(width));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(height));
}

struct NcIosApp {
  static inline int step = 0;
  static inline std::string gauge_name = "NvIosTestGauge";
  static inline std::string oversized_name;
  static inline std::vector<RecordedEvent> events;

  nv::host::Nv02Writer writer;
  std::vector<uint8_t> frame;
  bool dirty = true;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }

  static NvAppHandle create(uint32_t) { return new NcIosApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<NcIosApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<NcIosApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto &w = app->writer;
    switch (step) {
      case 0:
        for (uint32_t id : {kRoot, kGauge, kMissing, kOversized, kMissing2, kChild}) w.create(id);
        w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(300.0f));
        w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(240.0f));
        set_nc_box(w, kGauge, 8.0f, 8.0f, 120.0f, 44.0f);
        set_nc_box(w, kChild, 4.0f, 4.0f, 40.0f, 20.0f);
        set_nc_box(w, kMissing, 8.0f, 60.0f, 200.0f, 36.0f);
        set_nc_box(w, kOversized, 8.0f, 104.0f, 200.0f, 36.0f);
        set_nc_box(w, kMissing2, 8.0f, 148.0f, 200.0f, 36.0f);
        w.define_resource(1u, nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP1));
        w.set_str(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, gauge_name);
        w.set(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 1u);
        w.set_str(kMissing, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, "IosMissing");
        w.set(kMissing, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);
        w.set_str(kOversized, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, oversized_name);
        w.set(kOversized, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);
        w.set_str(kMissing2, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, "IosMissing");
        w.set(kMissing2, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);
        w.set_children(kRoot, std::array<uint32_t, 4>{kGauge, kMissing, kOversized, kMissing2});
        w.set_children(kGauge, std::array<uint32_t, 1>{kChild});
        break;
      case 1:
        w.define_resource(2u, nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP2));
        w.set(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 2u);
        break;
      case 2:
        w.define_resource(3u, nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP2));
        w.set(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 3u);
        break;
      case 3:
        w.set_str(kGauge, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, gauge_name);
        break;
      case 4:
        w.create(kLate);
        set_nc_box(w, kLate, 8.0f, 192.0f, 140.0f, 36.0f);
        w.define_resource(4u, nv::host::Key64{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND},
                          nv::native_component::encode_props_words(kP1));
        w.set_str(kLate, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, "IosMissing");
        w.set(kLate, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 4u);
        w.set_children(kRoot, std::array<uint32_t, 4>{kGauge, kOversized, kMissing2, kLate});
        w.remove(kMissing);
        break;
      default:
        w.set_children(kRoot, std::array<uint32_t, 3>{kOversized, kMissing2, kLate});
        w.remove(kChild);
        w.remove(kGauge);
        break;
    }
    const auto bytes = w.finish(frame_id);
    app->frame.assign(bytes.begin(), bytes.end());
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<NcIosApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      const std::string_view name = nv::host::event_custom_name(ev, batch);
      if (name.empty()) continue;
      if (name == "step") {
        ++step;
        app->dirty = true;
        continue;
      }
      const auto data = nv::host::event_custom_data(ev, batch);
      events.push_back({ev.node, ev.flags, std::string(name), {data.begin(), data.end()}});
    }
    return app->dirty ? 1u : 0u;
  }
};

bool bytes_eq(NSData *data, std::span<const uint8_t> bytes) {
  return data.length == bytes.size() && std::memcmp(data.bytes, bytes.data(), bytes.size()) == 0;
}

void pump_runloop() {
  for (int i = 0; i < 6; ++i) {
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
  }
}

void advance_step(RCTNvComponentView *view) {
  [view.nvHost dispatchCustomEvent:@"step" payloadBytes:nil onNodeId:kRoot flags:NV_EVENT_FLAG_NO_BUBBLE];
  [view renderNvFrame];
  pump_runloop();
}

template <class Fn>
std::string capture_ios_stderr(Fn &&fn) {
  NSString *tmp = [NSTemporaryDirectory() stringByAppendingPathComponent:@"nv_ios_nc_stderr.XXXXXX"];
  std::string tmpl(tmp.fileSystemRepresentation);
  std::vector<char> path(tmpl.begin(), tmpl.end());
  path.push_back('\0');
  const int fd = mkstemp(path.data());
  if (fd < 0) {
    fn();
    return {};
  }
  std::fflush(stderr);
  const int orig = dup(STDERR_FILENO);
  dup2(fd, STDERR_FILENO);
  fn();
  std::fflush(stderr);
  dup2(orig, STDERR_FILENO);
  close(orig);
  std::string captured;
  lseek(fd, 0, SEEK_SET);
  char chunk[2048];
  for (ssize_t got = read(fd, chunk, sizeof chunk); got > 0; got = read(fd, chunk, sizeof chunk)) {
    captured.append(chunk, static_cast<size_t>(got));
  }
  close(fd);
  unlink(path.data());
  return captured;
}

size_t count_occurrences(const std::string &haystack, const std::string &needle) {
  if (needle.empty()) return 0u;
  size_t hits = 0u;
  for (size_t pos = 0u; (pos = haystack.find(needle, pos)) != std::string::npos; pos += needle.size()) {
    ++hits;
  }
  return hits;
}

}  // namespace

bool run_native_component_uikit_probe(UIWindow *window,
                                      bool &outEnabled,
                                      std::string &outFailReason) noexcept {
  outEnabled = true;
  if (static_cast<uint8_t>(nv::host::xxh64(std::string_view("NvIosTestGauge"))) ==
      static_cast<uint8_t>(nv::host::xxh64(std::string_view("NvIosTestSwitch")))) {
    outFailReason = "native_component UIKit rename subtag collision";
    return false;
  }

  NcIosApp::step = 0;
  NcIosApp::gauge_name = "NvIosTestGauge";
  NcIosApp::oversized_name.assign(NV_NATIVE_COMPONENT_MAX_NAME_BYTES + 1u, 'x');
  NcIosApp::events.clear();

  NvIosTestNativeFactory *gauge = [NvIosTestNativeFactory new];
  NvIosMinimalNativeFactory *sw = [NvIosMinimalNativeFactory new];
  NvIosTestNativeFactory *late = [NvIosTestNativeFactory new];
  [NvNativeComponentRegistry registerFactory:gauge forName:@"NvIosTestGauge"];
  [NvNativeComponentRegistry registerFactory:sw forName:@"NvIosTestSwitch"];

  __weak UIView *weakLateView = nil;
  @autoreleasepool {
    RCTNvComponentView *ncRoot =
        [[RCTNvComponentView alloc] initWithFrame:CGRectMake(0.0, 0.0, 300.0, 240.0)];
    [ncRoot registerTablePlugin:nv::native_component::apple::make_native_component_view_component()];
    [window addSubview:ncRoot];
    BOOL attached = NO;
    const std::string stderrLog = capture_ios_stderr([&] {
      attached = [ncRoot attachNvInterface:&NcIosApp::get_interface surfaceId:92u];
      if (attached) {
        [ncRoot renderNvFrame];
        [ncRoot layoutIfNeeded];
      }
    });
    if (!attached) {
      outFailReason = "native_component UIKit attachNvInterface failed";
      [ncRoot removeFromSuperview];
      return false;
    }
    pump_runloop();

    // 1. Registered UIView factory create + verbatim props + childContainerForView:.
    if (gauge.created != 1 || !bytes_eq(gauge.lastProps, kP1) || gauge.emit == nil) {
      outFailReason = "native_component UIKit factory initial create/props failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }
    if ([ncRoot nativeViewForNodeId:kGauge] != gauge.lastView ||
        [ncRoot nativeViewForNodeId:kChild].superview != gauge.lastContainer) {
      outFailReason = "native_component UIKit view or childContainer mounting mismatch";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }

    // 2. Unknown & oversized placeholder: UILabel + policy fill color + accessibility + one-diagnostic-per-name.
    UIView *rawMissing = [ncRoot nativeViewForNodeId:kMissing];
    UIView *rawOversized = [ncRoot nativeViewForNodeId:kOversized];
    if (![rawMissing isKindOfClass:[NvNativeComponentPlaceholderView class]] ||
        ![[ncRoot nativeViewForNodeId:kMissing2] isKindOfClass:[NvNativeComponentPlaceholderView class]] ||
        ![rawOversized isKindOfClass:[NvNativeComponentPlaceholderView class]]) {
      outFailReason = "native_component UIKit placeholder view class mismatch";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }
    NvNativeComponentPlaceholderView *missing = (NvNativeComponentPlaceholderView *)rawMissing;
    NvNativeComponentPlaceholderView *oversized = (NvNativeComponentPlaceholderView *)rawOversized;
    UIView *innerBox = missing.subviews.firstObject;
    UILabel *innerLabel = [innerBox.subviews.firstObject isKindOfClass:[UILabel class]]
                              ? (UILabel *)innerBox.subviews.firstObject
                              : nil;
    NSString *expectedOversizedLabel =
        [NSString stringWithFormat:@"Unregistered native component: %s", NcIosApp::oversized_name.c_str()];
    if (![missing.label isEqualToString:@"Unregistered native component: IosMissing"] ||
        !missing.isAccessibilityElement || ![missing.accessibilityLabel isEqualToString:missing.label] ||
        ![oversized.label isEqualToString:expectedOversizedLabel] ||
        !oversized.isAccessibilityElement || ![oversized.accessibilityLabel isEqualToString:oversized.label] ||
        innerBox == nil || innerLabel == nil || ![innerLabel.text isEqualToString:missing.label] ||
        !CGColorEqualToColor(innerBox.layer.backgroundColor,
                             nv::host::apple::color_from_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA).CGColor)) {
      outFailReason = "native_component UIKit placeholder UILabel / accessibility / fill color mismatch";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }
    if (count_occurrences(stderrLog, "Unregistered native component: IosMissing") != 1u ||
        count_occurrences(stderrLog, "Unregistered native component: " + NcIosApp::oversized_name) != 1u) {
      outFailReason = "native_component UIKit one-diagnostic-per-name assertion failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }

    // 3. Custom event emit (main thread + background thread) back to the app.
    const uint8_t payload[] = {0x81, 0xA5, 0x76, 0x61, 0x6C, 0x75, 0x65, 0x01};
    if (!gauge.emit(@"onChange", [NSData dataWithBytes:payload length:sizeof payload]) || gauge.emit(@"", nil)) {
      outFailReason = "native_component UIKit emit return contract failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    NvNativeComponentEmit emitCopy = gauge.emit;
    __block BOOL bgOk = NO;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
      bgOk = emitCopy(@"onBlur", nil);
      dispatch_semaphore_signal(done);
    });
    const long waited = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5LL * NSEC_PER_SEC));
    if (waited != 0 || !bgOk) {
      outFailReason = "native_component UIKit background emit timed out or returned NO";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }
    pump_runloop();
    if (NcIosApp::events.size() != 2u ||
        (NcIosApp::events[0].node & 0x00FFFFFFu) != kGauge || NcIosApp::events[0].name != "onChange" ||
        (NcIosApp::events[0].flags & NV_EVENT_FLAG_NO_BUBBLE) == 0u ||
        NcIosApp::events[0].payload != std::vector<uint8_t>(std::begin(payload), std::end(payload)) ||
        (NcIosApp::events[1].node & 0x00FFFFFFu) != kGauge || NcIosApp::events[1].name != "onBlur" ||
        (NcIosApp::events[1].flags & NV_EVENT_FLAG_NO_BUBBLE) == 0u ||
        !NcIosApp::events[1].payload.empty()) {
      outFailReason = "native_component UIKit emitted custom events mismatch";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }

    // 4. Props update & byte-dedup across new resource id.
    advance_step(ncRoot);
    if (gauge.created != 1 || gauge.updated != 1 || !bytes_eq(gauge.lastProps, kP2)) {
      outFailReason = "native_component UIKit props update failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }
    advance_step(ncRoot);
    if (gauge.created != 1 || gauge.updated != 1) {
      outFailReason = "native_component UIKit props byte-dedup failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }

    // 5. Rename remount via 8-bit subtag.
    NcIosApp::gauge_name = "NvIosTestSwitch";
    UIView *oldGauge = gauge.lastView;
    advance_step(ncRoot);
    if (gauge.released != 1 || gauge.releasedView != oldGauge || oldGauge.superview != nil ||
        sw.created != 1 || !bytes_eq(sw.lastProps, kP2) || [ncRoot nativeViewForNodeId:kGauge] == oldGauge) {
      outFailReason = "native_component UIKit rename remount failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }

    // 6. Late registration serves newly mounted node while existing placeholder stays mounted.
    [NvNativeComponentRegistry registerFactory:late forName:@"IosMissing"];
    advance_step(ncRoot);
    weakLateView = late.lastView;
    if (late.created != 1 || !bytes_eq(late.lastProps, kP1) ||
        [ncRoot nativeViewForNodeId:kLate] != late.lastView ||
        [ncRoot nativeViewForNodeId:kMissing] != nil ||
        ![[ncRoot nativeViewForNodeId:kMissing2] isKindOfClass:[NvNativeComponentPlaceholderView class]]) {
      outFailReason = "native_component UIKit late registration failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }

    // 7. Removal + session teardown releases factories cleanly.
    advance_step(ncRoot);
    if ([ncRoot nativeViewForNodeId:kGauge] != nil || [ncRoot nativeViewForNodeId:kLate] != late.lastView) {
      outFailReason = "native_component UIKit node removal failed";
      [ncRoot teardownNvSession];
      [ncRoot removeFromSuperview];
      return false;
    }
    [ncRoot teardownNvSession];
    [ncRoot removeFromSuperview];
    gauge.lastView = nil;
    gauge.lastContainer = nil;
    gauge.releasedView = nil;
    late.lastView = nil;
    late.lastContainer = nil;
    late.releasedView = nil;
  }

  if (late.released != 1 || weakLateView != nil) {
    outFailReason = "native_component UIKit release or ARC teardown leaked UIView";
    return false;
  }
  return true;
}

}  // namespace nv::ios::e2e

#else

namespace nv::ios::e2e {
bool run_native_component_uikit_probe(UIWindow *, bool &outEnabled, std::string &) noexcept {
  outEnabled = false;
  return false;
}
}  // namespace nv::ios::e2e

#endif

#endif
