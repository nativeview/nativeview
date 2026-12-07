#import <nv/native_component/apple/plugin.h>
#import <nv/apple/component_host.h>

#include <nv/host/apple_objc.hpp>
#include <nv/host/bound_table.hpp>
#include <nv/host/xxh64.hpp>
#include <nv/native_component/core.hpp>

#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <utility>

using nv::native_component::Emit;
/// The registry's handle type, spelled with the ownership ARC infers for the template argument.
using ViewHandle = NvPlatformView *__strong;
using AppleFactory = nv::native_component::Factory<ViewHandle>;

namespace {

[[nodiscard]] std::span<const uint8_t> bytes_of(NSData *_Nullable data) noexcept {
  return data.length > 0u ? std::span<const uint8_t>(static_cast<const uint8_t *>(data.bytes), data.length)
                          : std::span<const uint8_t>();
}

[[nodiscard]] NSData *data_of(std::span<const uint8_t> bytes) {
  return [NSData dataWithBytes:bytes.data() length:bytes.size()];
}

[[nodiscard]] NSString *nsstring_of(std::string_view s) {
  return [[NSString alloc] initWithBytes:s.data() length:s.size() encoding:NSUTF8StringEncoding] ?: @"";
}

void warn(std::string_view message) { NSLog(@"nativeview: %@", nsstring_of(message)); }

/// Adapts an ObjC `NvNativeComponentFactory` to the shared C++ `Factory`.
class ObjcFactory final : public AppleFactory {
 public:
  explicit ObjcFactory(id<NvNativeComponentFactory> factory) : factory_(factory) {}

  // The reconciler parents the view after `create_view`, so `parent` is always nil here.
  ViewHandle create(ViewHandle, std::span<const uint8_t> props, Emit emit) override {
    NvNativeComponentEmit block = ^BOOL(NSString *name, NSData *_Nullable payload) {
      const char *utf8 = name.UTF8String;
      return utf8 != nullptr && emit(std::string_view(utf8), bytes_of(payload)) ? YES : NO;
    };
    return [factory_ createViewWithProps:data_of(props) emit:block] ?: [[NvPlatformView alloc] initWithFrame:CGRectZero];
  }

  void update(NvPlatformView *view, std::span<const uint8_t> props) override {
    [factory_ updateView:view props:data_of(props)];
  }

  void release(NvPlatformView *view) noexcept override {
    if ([factory_ respondsToSelector:@selector(releaseView:)]) [factory_ releaseView:view];
  }

  ViewHandle child_container(ViewHandle view) const noexcept override {
    if (![factory_ respondsToSelector:@selector(childContainerForView:)]) return view;
    return [factory_ childContainerForView:view] ?: view;
  }

 private:
  id<NvNativeComponentFactory> factory_;
};

/// Reports `name` + `data` as a non-bubbling custom event on `nid` through `host` (main queue).
bool emit_custom(NvAppleComponentHost *_Nullable host, uint32_t nid, std::string_view name,
                 std::span<const uint8_t> data) {
  if (host == nil || nid == 0u || name.empty()) return false;
  NSString *eventName = [[NSString alloc] initWithBytes:name.data() length:name.size() encoding:NSUTF8StringEncoding];
  if (eventName == nil) return false;
  NSData *payload = data.empty() ? nil : data_of(data);
  nv::host::apple::run_on_main_async(^{
    [host dispatchCustomEvent:eventName payloadBytes:payload onNodeId:nid flags:NV_EVENT_FLAG_NO_BUBBLE];
  });
  return true;
}

}  // namespace

@interface NvNativeComponentPlaceholderView ()
- (instancetype)initWithLabel:(NSString *)label;
@end

@implementation NvNativeComponentRegistry

+ (void)registerFactory:(id<NvNativeComponentFactory>)factory forName:(NSString *)name {
  const char *utf8 = name.UTF8String;
  if (utf8 == nullptr || factory == nil) return;
  nv::native_component::registry<ViewHandle>().add(std::string(utf8), std::make_shared<ObjcFactory>(factory));
}

@end

@implementation NvNativeComponentPlaceholderView

- (instancetype)initWithLabel:(NSString *)label {
  if ((self = [super initWithFrame:CGRectZero])) {
    _label = [label copy];
    // Fill / stroke live on an inner box so host chrome (background, borders) never clobbers them.
    NvPlatformView *box = [[NvPlatformView alloc] initWithFrame:CGRectZero];
#if TARGET_OS_OSX
    box.wantsLayer = YES;
    box.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    NSTextField *text = [NSTextField wrappingLabelWithString:_label];
    text.alignment = NSTextAlignmentCenter;
    text.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    text.textColor = nv::host::apple::color_from_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA);
    self.accessibilityLabel = _label;
#else
    box.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    UILabel *text = [[UILabel alloc] initWithFrame:CGRectZero];
    text.text = _label;
    text.numberOfLines = 0;
    text.textAlignment = NSTextAlignmentCenter;
    text.adjustsFontSizeToFitWidth = YES;
    text.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    text.textColor = nv::host::apple::color_from_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA);
    self.isAccessibilityElement = YES;
    self.accessibilityLabel = _label;
#endif
    box.layer.backgroundColor = nv::host::apple::color_from_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA).CGColor;
    box.layer.borderColor = nv::host::apple::color_from_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA).CGColor;
    box.layer.borderWidth = 1.0;
    [box addSubview:text];
    [self addSubview:box];
  }
  return self;
}

#if TARGET_OS_OSX
- (NSString *)accessibilityLabel {
  return [super accessibilityLabel] ?: _label;
}
#else
- (BOOL)isAccessibilityElement {
  return !self.accessibilityElementsHidden;
}

- (NSString *)accessibilityLabel {
  return super.accessibilityLabel ?: _label;
}
#endif

@end

namespace nv::native_component::apple {

namespace {

/// Mirrors `nv::native_component::Component` on the Apple plugin API: the name hash (low 8 bits:
/// the reconciler packs `tag_id << 8 | subtag`) remounts renamed nodes, the reconciler owns and
/// frees the views, factories only `release` per-view state.
class NativeComponentViewComponent final : public nv::apple::NativeViewComponent {
 public:
  explicit NativeComponentViewComponent(Registry<ViewHandle> &factories) : factories_(factories) {}
  ~NativeComponentViewComponent() override { clear(); }

  uint64_t table_key() const noexcept override { return NV_TABLE_NATIVE_COMPONENT_KEY; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_NATIVE_COMPONENT_DESC);
    scene_ = &scene;  // live for the sync pass that calls `subtag` / `create_view` / `update_view`
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return scene_ != nullptr ? static_cast<uint8_t>(nv::host::xxh64(name_at(*scene_, node_index))) : uint8_t{0};
  }

  uint32_t resource_id(uint32_t node_index) const noexcept override {
    const nv::host::RowRef row = table_.at(node_index);
    return row.present() ? row.bits(NV_TABLE_NATIVE_COMPONENT_PROPS) : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    release(ctx.node_id);
    if (ctx.scene == nullptr) return nil;
    View v{std::string(name_at(*ctx.scene, ctx.node_index)), props_of(ctx), nullptr, nil};
    v.factory = factories_.find(v.name);
    if (v.factory) {
      __weak NvAppleComponentHost *host = ctx.host;
      const uint32_t nid = ctx.node_id;
      v.view = v.factory->create(nil, v.props, [host, nid](std::string_view name, std::span<const uint8_t> data) {
        return emit_custom(host, nid, name, data);
      });
    } else {
      const std::string label = placeholder_label(v.name);
      if (warned_.insert(v.name).second) warn(label);
      v.view = [[NvNativeComponentPlaceholderView alloc] initWithLabel:nsstring_of(label)];
    }
    NvPlatformView *view = v.view;
    views_.insert_or_assign(ctx.node_id, std::move(v));
    return view;
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    const auto it = views_.find(ctx.node_id);
    if (it == views_.end() || it->second.view != view || ctx.scene == nullptr) return;
    View &v = it->second;
    const std::string_view name = name_at(*ctx.scene, ctx.node_index);
    if (v.name != name) {
      // An 8-bit subtag collision kept the node mounted across a rename.
      const std::string message = "nv.native_component: renamed node kept its view: " + std::string(name);
      if (warned_.insert(message).second) warn(message);
      return;
    }
    if (!v.factory) return;
    std::vector<uint8_t> props = props_of(ctx);
    if (props == v.props) return;
    v.props = std::move(props);
    v.factory->update(v.view, v.props);
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    const auto it = views_.find(node_id);
    if (it != views_.end() && it->second.view == view) release(node_id);
  }

  NvPlatformView *_Nullable child_container(NvPlatformView *_Nonnull view) const override {
    for (const auto &[_, v] : views_) {
      if (v.view == view) return v.factory ? v.factory->child_container(view) : view;
    }
    return view;
  }

  void clear() noexcept override {
    while (!views_.empty()) release(views_.begin()->first);
  }

 private:
  struct View {
    std::string name;
    std::vector<uint8_t> props;
    std::shared_ptr<AppleFactory> factory;  // null: placeholder
    NvPlatformView *view = nil;
  };

  [[nodiscard]] std::string_view name_at(const nv::host::SceneReader &scene, uint32_t index) const noexcept {
    const nv::host::RowRef row = table_.at(index);
    return row.present() ? row.str(NV_TABLE_NATIVE_COMPONENT_COMPONENT, scene) : std::string_view();
  }

  [[nodiscard]] std::vector<uint8_t> props_of(const nv::apple::TablePluginContext &ctx) const {
    if (ctx.resources == nil) return {};
    NSData *data = ctx.resources(resource_id(ctx.node_index), NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND);
    if (data.length > NV_NATIVE_COMPONENT_MAX_PROPS_BYTES) return {};
    const auto bytes = bytes_of(data);
    return {bytes.begin(), bytes.end()};
  }

  void release(uint32_t nid) noexcept {
    const auto it = views_.find(nid);
    if (it == views_.end()) return;
    View v = std::move(it->second);
    views_.erase(it);
    if (v.factory) v.factory->release(v.view);
  }

  Registry<ViewHandle> &factories_;
  nv::host::BoundTable table_;
  const nv::host::SceneReader *scene_ = nullptr;
  std::unordered_map<uint32_t, View> views_;
  std::unordered_set<std::string> warned_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_native_component_view_component() {
  return std::make_shared<NativeComponentViewComponent>(registry<ViewHandle>());
}

}  // namespace nv::native_component::apple
