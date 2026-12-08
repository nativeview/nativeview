#import <nv/color_picker/apple/plugin.h>

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/color_picker/nv_color_picker_policy.generated.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>

namespace nv::color_picker::apple {

namespace {

CGColorSpaceRef srgb_color_space() noexcept {
  static CGColorSpaceRef cs = nullptr;
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  });
  return cs;
}

uint32_t normalize_rgba_alpha(uint32_t packed, bool supports_alpha) noexcept {
  return supports_alpha ? packed : (packed | 0xFF000000u);
}

uint8_t clamp_channel_u8(CGFloat c) noexcept {
  if (!std::isfinite(c) || c <= 0.0) return 0u;
  if (c >= 1.0) return 255u;
  return static_cast<uint8_t>(std::lround(c * 255.0));
}

/// Converts any `CGColorRef` (including Display-P3, Extended sRGB, and Grayscale) into a packed
/// engine sRGB RGBA8888 word (`r | g<<8 | b<<16 | a<<24`), clamping alpha to `0xFF` when
/// `!supports_alpha`.
uint32_t rgba_from_cgcolor(CGColorRef _Nullable cg, bool supports_alpha, uint32_t fallback) noexcept {
  if (cg == nullptr) return normalize_rgba_alpha(fallback, supports_alpha);
  CGColorSpaceRef srgb = srgb_color_space();
  CGColorRef converted = srgb != nullptr
      ? CGColorCreateCopyByMatchingToColorSpace(srgb, kCGRenderingIntentDefault, cg, nullptr)
      : nullptr;
  CGColorRef src = converted != nullptr ? converted : cg;
  const size_t n = CGColorGetNumberOfComponents(src);
  const CGFloat *comps = CGColorGetComponents(src);
  uint32_t out = fallback;
  if (comps != nullptr && n >= 4u) {
    const uint8_t r = clamp_channel_u8(comps[0]);
    const uint8_t g = clamp_channel_u8(comps[1]);
    const uint8_t b = clamp_channel_u8(comps[2]);
    const uint8_t a = supports_alpha ? clamp_channel_u8(comps[3]) : 0xFFu;
    out = static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
          (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
  } else if (comps != nullptr && n == 2u) {
    const uint8_t v = clamp_channel_u8(comps[0]);
    const uint8_t a = supports_alpha ? clamp_channel_u8(comps[1]) : 0xFFu;
    out = static_cast<uint32_t>(v) | (static_cast<uint32_t>(v) << 8u) |
          (static_cast<uint32_t>(v) << 16u) | (static_cast<uint32_t>(a) << 24u);
  }
  if (converted != nullptr) CGColorRelease(converted);
  return normalize_rgba_alpha(out, supports_alpha);
}

#if TARGET_OS_OSX
NSColor *nscolor_from_rgba(uint32_t packed) {
  const CGFloat r = static_cast<CGFloat>(packed & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((packed >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((packed >> 16u) & 0xFFu) / 255.0;
  const CGFloat a = static_cast<CGFloat>((packed >> 24u) & 0xFFu) / 255.0;
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
}

uint32_t rgba_from_nscolor(NSColor *_Nullable color, bool supports_alpha, uint32_t fallback) {
  if (color == nil) return normalize_rgba_alpha(fallback, supports_alpha);
  NSColor *srgb = [color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (srgb != nil) {
    CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
    [srgb getRed:&r green:&g blue:&b alpha:&a];
    const uint8_t ru = clamp_channel_u8(r);
    const uint8_t gu = clamp_channel_u8(g);
    const uint8_t bu = clamp_channel_u8(b);
    const uint8_t au = supports_alpha ? clamp_channel_u8(a) : 0xFFu;
    return static_cast<uint32_t>(ru) | (static_cast<uint32_t>(gu) << 8u) |
           (static_cast<uint32_t>(bu) << 16u) | (static_cast<uint32_t>(au) << 24u);
  }
  return rgba_from_cgcolor(color.CGColor, supports_alpha, fallback);
}
#else
UIColor *uicolor_from_rgba(uint32_t packed) {
  const CGFloat comps[4] = {
      static_cast<CGFloat>(packed & 0xFFu) / 255.0,
      static_cast<CGFloat>((packed >> 8u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((packed >> 16u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((packed >> 24u) & 0xFFu) / 255.0,
  };
  CGColorSpaceRef srgb = srgb_color_space();
  if (srgb != nullptr) {
    CGColorRef cg = CGColorCreate(srgb, comps);
    if (cg != nullptr) {
      UIColor *out = [UIColor colorWithCGColor:cg];
      CGColorRelease(cg);
      return out;
    }
  }
  return [UIColor colorWithRed:comps[0] green:comps[1] blue:comps[2] alpha:comps[3]];
}
#endif

NSString *format_hex_nsstring(uint32_t packed, bool supports_alpha) {
  static constexpr char kHex[] = "0123456789abcdef";
  const uint8_t r = static_cast<uint8_t>(packed & 0xFFu);
  const uint8_t g = static_cast<uint8_t>((packed >> 8u) & 0xFFu);
  const uint8_t b = static_cast<uint8_t>((packed >> 16u) & 0xFFu);
  const uint8_t a = supports_alpha ? static_cast<uint8_t>((packed >> 24u) & 0xFFu) : 0xFFu;
  char buf[9];
  buf[0] = '#';
  buf[1] = kHex[r >> 4u];
  buf[2] = kHex[r & 0x0Fu];
  buf[3] = kHex[g >> 4u];
  buf[4] = kHex[g & 0x0Fu];
  buf[5] = kHex[b >> 4u];
  buf[6] = kHex[b & 0x0Fu];
  buf[7] = kHex[a >> 4u];
  buf[8] = kHex[a & 0x0Fu];
  return [[NSString alloc] initWithBytes:buf
                                  length:(supports_alpha ? 9u : 7u)
                                encoding:NSUTF8StringEncoding];
}

}  // namespace

}  // namespace nv::color_picker::apple

#if TARGET_OS_OSX
/// Native `NSColorWell` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacColorWell : NSColorWell
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacColorWell

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
  (void)event;
  return YES;
}

- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}

- (BOOL)resignFirstResponder {
  return nv::apple::notify_responder_focus([super resignFirstResponder], self.nvFocusHost, self.nvNodeId, NO);
}

@end
#else
/// Wrapper `UIView` anchoring a native `UIColorWell` so stretched flex containers preserve its
/// intrinsic swatch size and disabled dimming never fights `Visual::opacity` on the outer layer.
@interface NvIosColorPickerContainer : UIView
@property (nonatomic, strong, readonly) UIColorWell *well;
@property (nonatomic, assign) BOOL nvRtl;
@end

@implementation NvIosColorPickerContainer

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _well = [[UIColorWell alloc] initWithFrame:CGRectZero];
    [self addSubview:_well];
    self.isAccessibilityElement = NO;
    self.accessibilityElements = @[_well];
  }
  return self;
}

- (void)layoutSubviews {
  [super layoutSubviews];
  const CGRect b = self.bounds;
  if (CGRectIsEmpty(b)) return;
  const CGSize fit = [_well sizeThatFits:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
  const CGFloat w = std::min(b.size.width, fit.width > 0.0 ? std::ceil(fit.width) : b.size.width);
  const CGFloat h = std::min(b.size.height, fit.height > 0.0 ? std::ceil(fit.height) : b.size.height);
  const CGFloat x = _nvRtl ? (b.size.width - w) : 0.0;
  const CGFloat y = std::floor((b.size.height - h) * 0.5);
  _well.frame = CGRectMake(x, y, w, h);
}

@end
#endif

@interface NvAppleColorPickerTarget : NSObject
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, assign) BOOL syncing;
@property (nonatomic, assign) BOOL supportsAlpha;
@property (nonatomic, assign) uint32_t controlledColor;
#if TARGET_OS_OSX
@property (nonatomic, assign) BOOL pendingCommit;
@property (nonatomic, assign) uint32_t lastEmittedColor;
@property (nonatomic, assign) BOOL observingPanelClose;
#endif

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)handleColorWellAction:(id)sender;
- (void)handleColorPanelWillClose:(NSNotification *)note;
#else
- (void)handleColorWellAction:(UIColorWell *)sender;
#endif
@end

@implementation NvAppleColorPickerTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _controlledColor = 0xFF000000u;
  }
  return self;
}

- (void)dealloc {
#if TARGET_OS_OSX
  if (_observingPanelClose) {
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    _observingPanelClose = NO;
  }
#endif
}

- (void)invalidate {
#if TARGET_OS_OSX
  if (_observingPanelClose) {
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    _observingPanelClose = NO;
  }
  _pendingCommit = NO;
#endif
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _syncing = NO;
}

- (void)_dispatchColorEvent:(uint32_t)eventId packed:(uint32_t)packed {
  if (self.host == nil || self.nodeId == 0u || !self.interactive) return;
  [self.host dispatchTableEvent:eventId
                       forTable:NV_TABLE_COLOR_PICKER_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:&packed
                   payloadCount:1u
                          bytes:nil];
}

#if TARGET_OS_OSX
- (void)_ensurePanelCloseObserver {
  if (self.observingPanelClose || ![NSColorPanel sharedColorPanelExists]) return;
  [[NSNotificationCenter defaultCenter] addObserver:self
                                           selector:@selector(handleColorPanelWillClose:)
                                               name:NSWindowWillCloseNotification
                                             object:[NSColorPanel sharedColorPanel]];
  self.observingPanelClose = YES;
}

- (void)handleColorPanelWillClose:(NSNotification *)note {
  (void)note;
  if (!self.pendingCommit || self.nodeId == 0u || !self.interactive) {
    self.pendingCommit = NO;
    return;
  }
  const uint32_t committed = nv::color_picker::apple::normalize_rgba_alpha(
      self.lastEmittedColor, self.supportsAlpha ? true : false);
  self.pendingCommit = NO;
  [self _dispatchColorEvent:NV_COLOR_PICKER_EVENT_COMMIT packed:committed];
}

- (void)handleColorWellAction:(id)sender {
  if (self.syncing) return;
  NSColorWell *well = [sender isKindOfClass:[NSColorWell class]] ? (NSColorWell *)sender : nil;
  if (well == nil) return;
  const bool allow_alpha = self.supportsAlpha ? true : false;
  const uint32_t packed =
      nv::color_picker::apple::rgba_from_nscolor(well.color, allow_alpha, self.controlledColor);
  if (self.interactive) {
    [self _dispatchColorEvent:NV_COLOR_PICKER_EVENT_CHANGE packed:packed];
    if (self.nodeId == 0u) return;
    const BOOL panelLive =
        well.active && [NSColorPanel sharedColorPanelExists] && [NSColorPanel sharedColorPanel].visible;
    if (panelLive) {
      self.pendingCommit = YES;
      self.lastEmittedColor = packed;
      [self _ensurePanelCloseObserver];
    } else {
      self.pendingCommit = NO;
      [self _dispatchColorEvent:NV_COLOR_PICKER_EVENT_COMMIT packed:packed];
    }
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledColor` if Rust rejected or clamped the color.
  const uint32_t current =
      nv::color_picker::apple::rgba_from_nscolor(well.color, allow_alpha, self.controlledColor);
  if (current != self.controlledColor) {
    self.syncing = YES;
    well.color = nv::color_picker::apple::nscolor_from_rgba(self.controlledColor);
    self.syncing = NO;
  }
}
#else
- (void)handleColorWellAction:(UIColorWell *)sender {
  if (self.syncing || sender == nil) return;
  const bool allow_alpha = self.supportsAlpha ? true : false;
  const uint32_t packed = nv::color_picker::apple::rgba_from_cgcolor(
      sender.selectedColor.CGColor, allow_alpha, self.controlledColor);
  if (self.interactive) {
    [self _dispatchColorEvent:NV_COLOR_PICKER_EVENT_CHANGE packed:packed];
    if (self.nodeId == 0u) return;
    [self _dispatchColorEvent:NV_COLOR_PICKER_EVENT_COMMIT packed:packed];
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledColor` if Rust rejected or clamped the color.
  const uint32_t current = nv::color_picker::apple::rgba_from_cgcolor(
      sender.selectedColor.CGColor, allow_alpha, self.controlledColor);
  if (current != self.controlledColor) {
    self.syncing = YES;
    sender.selectedColor = nv::color_picker::apple::uicolor_from_rgba(self.controlledColor);
    self.syncing = NO;
  }
}
#endif

@end

namespace nv::color_picker::apple {

namespace {

void apply_color_picker_accessibility(NvPlatformView *view,
                                      const nv::apple::NodeSemantics *sem,
                                      const ColorPickerProps &props,
                                      bool interactive,
                                      uint32_t normalized_color) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Button;
  NSString *hexVal = format_hex_nsstring(normalized_color, props.supports_alpha);

#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityColorWellRole;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel =
        props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = interactive ? YES : NO;
  if (!hidden && !explicit_value) {
    view.accessibilityValue = hexVal;
  }
#else
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitButton;
  }
  if (!hidden) {
    UIAccessibilityTraits traits = view.accessibilityTraits;
    if (!interactive) traits |= UIAccessibilityTraitNotEnabled;
    else traits &= ~UIAccessibilityTraitNotEnabled;
    view.accessibilityTraits = traits;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel =
        props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  if (!hidden && !explicit_value) {
    view.accessibilityValue = hexVal;
  }
#endif
}

class ColorPickerViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_COLOR_PICKER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }

  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    if (nv::host::leaf_has_visual_children(input)) return false;
    static std::atomic<bool> probed{false};
    static CGSize cached = CGSizeZero;
    const CGFloat policy_w = static_cast<CGFloat>(NV_COLOR_PICKER_DEFAULT_WIDTH_PX);
    const CGFloat policy_h = static_cast<CGFloat>(NV_COLOR_PICKER_DEFAULT_HEIGHT_PX);
    CGSize native_size{};
    if (probed.load(std::memory_order_acquire)) {
      native_size = cached;
    } else if ([NSThread isMainThread]) {
      @autoreleasepool {
#if TARGET_OS_OSX
        NSColorWell *probe = [[NSColorWell alloc] initWithFrame:NSZeroRect];
        const CGSize sz = probe.fittingSize;
        cached = CGSizeMake(sz.width > 0.0 ? std::ceil(sz.width) : policy_w,
                            sz.height > 0.0 ? std::ceil(sz.height) : policy_h);
#else
        UIColorWell *probe = [[UIColorWell alloc] initWithFrame:CGRectZero];
        const CGSize sz = [probe sizeThatFits:CGSizeZero];
        cached = CGSizeMake(sz.width > 0.0 ? std::ceil(sz.width) : policy_w,
                            sz.height > 0.0 ? std::ceil(sz.height) : policy_h);
#endif
      }
      probed.store(true, std::memory_order_release);
      native_size = cached;
    } else {
      native_size = CGSizeMake(policy_w, policy_h);
    }
    const float w = static_cast<float>(native_size.width);
    const float h = static_cast<float>(native_size.height);
    return nv::host::leaf_measure_clamped_box(input, w, h, w, out_w, out_h);
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_COLOR_PICKER_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleColorPickerTarget *target =
        [[NvAppleColorPickerTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
    targets_[ctx.node_id] = target;

    if (composite) {
      NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
#if TARGET_OS_OSX
      container.wantsLayer = YES;
#else
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      return container;
    }

#if TARGET_OS_OSX
    NvMacColorWell *well = [[NvMacColorWell alloc] initWithFrame:NSZeroRect];
    well.nvNodeId = ctx.node_id;
    well.nvFocusHost = ctx.host;
    well.target = target;
    well.action = @selector(handleColorWellAction:);
    well.wantsLayer = YES;
    return well;
#else
    NvIosColorPickerContainer *wrap = [[NvIosColorPickerContainer alloc] initWithFrame:CGRectZero];
    wrap.tag = static_cast<NSInteger>(ctx.node_id);
    wrap.userInteractionEnabled = YES;
    UIColorWell *well = wrap.well;
    well.tag = static_cast<NSInteger>(ctx.node_id);
    [well addTarget:target
             action:@selector(handleColorWellAction:)
   forControlEvents:UIControlEventValueChanged];
    return wrap;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    ColorPickerProps props{};
    props.value = row.bits(NV_TABLE_COLOR_PICKER_VALUE);
    props.supports_alpha = row.boolean(NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = ctx.tables != nullptr
        ? nv::host::is_subtree_disabled(*ctx.scene, ctx.tables->interaction, ctx.node_index)
        : nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    const bool is_rtl = ctx.scene->layout_direction(ctx.node_index) == NV_LAYOUT_DIR_RTL;
    props.disabled = row.boolean(NV_TABLE_COLOR_PICKER_DISABLED) || core_disabled || subtree_disabled;
    props.label = row.str(NV_TABLE_COLOR_PICKER_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_COLOR_PICKER_TINT)) props.tint = c->packed;

    const bool interactive = !props.disabled;
    const uint32_t normalized = normalize_rgba_alpha(props.value, props.supports_alpha);

    NvAppleColorPickerTarget *target = nil;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target.supportsAlpha = props.supports_alpha ? YES : NO;
      target.controlledColor = normalized;
    }

    const nv::apple::NodeSemantics *sem = ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr;

    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      NvAppleContainerView *container = (NvAppleContainerView *)view;
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
      container.nvFocusable = (sem == nullptr || sem->focusable) && interactive;
#if !TARGET_OS_OSX
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      apply_color_picker_accessibility(container, sem, props, interactive, normalized);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacColorWell class]]) {
      NvMacColorWell *well = (NvMacColorWell *)view;
      well.nvNodeId = ctx.node_id;
      well.nvFocusHost = ctx.host;
      if (@available(macOS 13.0, *)) {
        well.supportsAlpha = props.supports_alpha ? YES : NO;
      }
      if (well.active || [NSColorPanel sharedColorPanelExists]) {
        [NSColorPanel sharedColorPanel].showsAlpha = props.supports_alpha ? YES : NO;
      }
      if (!interactive && well.active) {
        [well deactivate];
      }
      const uint32_t current = rgba_from_nscolor(well.color, props.supports_alpha, 0u);
      if (current != normalized) {
        if (target != nil) target.syncing = YES;
        well.color = nscolor_from_rgba(normalized);
        if (target != nil) target.syncing = NO;
      }
      well.enabled = interactive ? YES : NO;
      well.userInterfaceLayoutDirection = is_rtl ? NSUserInterfaceLayoutDirectionRightToLeft
                                                 : NSUserInterfaceLayoutDirectionLeftToRight;
      well.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_color_picker_accessibility(well, sem, props, interactive, normalized);
    }
#else
    if ([view isKindOfClass:[NvIosColorPickerContainer class]]) {
      NvIosColorPickerContainer *wrap = (NvIosColorPickerContainer *)view;
      wrap.tag = static_cast<NSInteger>(ctx.node_id);
      wrap.nvRtl = is_rtl ? YES : NO;
      UIColorWell *well = wrap.well;
      well.tag = static_cast<NSInteger>(ctx.node_id);
      well.supportsAlpha = props.supports_alpha ? YES : NO;
      well.title = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
      const uint32_t current = rgba_from_cgcolor(well.selectedColor.CGColor, props.supports_alpha, 0u);
      if (well.selectedColor == nil || current != normalized) {
        if (target != nil) target.syncing = YES;
        well.selectedColor = uicolor_from_rgba(normalized);
        if (target != nil) target.syncing = NO;
      }
      well.enabled = interactive ? YES : NO;
      well.alpha = interactive ? 1.0 : (static_cast<CGFloat>(NV_COLOR_PICKER_DISABLED_ALPHA_PCT) / 100.0);
      well.semanticContentAttribute = is_rtl ? UISemanticContentAttributeForceRightToLeft
                                             : UISemanticContentAttributeForceLeftToRight;
      const BOOL hit =
          (ctx.view_data == nullptr ||
           (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      wrap.userInteractionEnabled = hit;
      well.userInteractionEnabled = (hit && interactive) ? YES : NO;
      wrap.isAccessibilityElement = NO;
      wrap.accessibilityElements = (sem != nullptr && sem->hidden) ? @[] : @[well];
      apply_color_picker_accessibility(well, sem, props, interactive, normalized);
      [wrap setNeedsLayout];
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleColorPickerTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacColorWell class]]) {
        NvMacColorWell *well = (NvMacColorWell *)view;
        if (well.active) [well deactivate];
        well.target = nil;
        well.action = nullptr;
        well.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#else
      if ([view isKindOfClass:[NvIosColorPickerContainer class]]) {
        [((NvIosColorPickerContainer *)view).well removeTarget:target
                                                        action:nil
                                              forControlEvents:UIControlEventAllEvents];
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#endif
      [target invalidate];
      targets_.erase(it);
    }
  }

  bool focus_view(NvPlatformView *_Nonnull view) override { return nv::apple::focus_platform_view(view); }
  bool blur_view(NvPlatformView *_Nonnull view) override { return nv::apple::blur_platform_view(view); }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override { return nv::apple::is_platform_view_focused(view); }

  void clear() noexcept override {
    for (auto &[_, target] : targets_) [target invalidate];
    targets_.clear();
    scene_ = nullptr;
  }

 private:
  const nv::host::SceneReader *scene_ = nullptr;
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, NvAppleColorPickerTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_color_picker_view_component() {
  return std::make_shared<ColorPickerViewComponent>();
}

}  // namespace nv::color_picker::apple
