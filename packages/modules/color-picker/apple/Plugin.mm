#import <nv/color_picker/apple/plugin.h>

#if TARGET_OS_OSX || TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import "Internal.h"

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

@class NvAppleColorPickerTarget;

#if TARGET_OS_OSX
/// Native `NSColorWell` subclass preserving first-click activation, runtime focus forwarding,
/// per-well `NSColorPanel.showsAlpha` sync on activation, and `Commit` flush on deactivation.
@interface NvMacColorWell : NSColorWell <NvNativePointerView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@property (nonatomic, weak, nullable) NvAppleColorPickerTarget *nvActionTarget;
@property (nonatomic, assign) BOOL nvSupportsAlpha;
@end
#else
/// `UIColorWell` subclass owning primary pointer taps directly and preserving custom VoiceOver labels
/// (UIKit's `UIColorWell` otherwise overrides `-accessibilityLabel` with localized `"Color"`).
@interface NvIosColorWell : UIColorWell <NvNativePointerView>
@property (nonatomic, copy, nullable) NSString *nvAccessibilityLabel;
@end

@implementation NvIosColorWell
- (BOOL)nvOwnsNativePointer { return self.enabled; }
- (nullable NSString *)accessibilityLabel {
  return self.nvAccessibilityLabel.length > 0u ? self.nvAccessibilityLabel : [super accessibilityLabel];
}
@end

/// Wrapper `UIView` anchoring a native `UIColorWell` so stretched flex containers preserve its
/// intrinsic swatch size and disabled dimming never fights `Visual::opacity` on the outer layer.
@interface NvIosColorPickerContainer : UIView <NvNativePointerView>
@property (nonatomic, strong, readonly) NvIosColorWell *well;
@property (nonatomic, assign) BOOL nvRtl;
@end

@implementation NvIosColorPickerContainer
- (BOOL)nvOwnsNativePointer { return _well.enabled; }

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _well = [[NvIosColorWell alloc] initWithFrame:CGRectZero];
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
- (void)flushPendingCommitAndStopObservingPanel;
#else
- (void)handleColorWellAction:(UIColorWell *)sender;
#endif
@end

#if TARGET_OS_OSX
@implementation NvMacColorWell

- (BOOL)nvOwnsNativePointer { return self.enabled; }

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

- (void)activate:(BOOL)exclusive {
  NvAppleColorPickerTarget *target = self.nvActionTarget;
  const BOOL prevSyncing = target != nil ? target.syncing : NO;
  if (target != nil) target.syncing = YES;
  [super activate:exclusive];
  if ([NSColorPanel sharedColorPanelExists]) {
    NSColorPanel *panel = [NSColorPanel sharedColorPanel];
    if (panel.showsAlpha != self.nvSupportsAlpha) {
      panel.showsAlpha = self.nvSupportsAlpha;
    }
  }
  if (target != nil) target.syncing = prevSyncing;
}

- (void)deactivate {
  const BOOL wasActive = self.active;
  [super deactivate];
  if (wasActive && self.nvActionTarget != nil) {
    [self.nvActionTarget flushPendingCommitAndStopObservingPanel];
  }
}

@end
#endif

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
  [self _stopObservingPanelClose];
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

- (void)_stopObservingPanelClose {
  if (self.observingPanelClose) {
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    self.observingPanelClose = NO;
  }
}

- (void)flushPendingCommitAndStopObservingPanel {
  [self _stopObservingPanelClose];
  if (!self.pendingCommit || self.nodeId == 0u || !self.interactive) {
    self.pendingCommit = NO;
    return;
  }
  const uint32_t committed = nv::color_picker::apple::normalize_rgba_alpha(
      self.lastEmittedColor, self.supportsAlpha ? true : false);
  self.pendingCommit = NO;
  [self _dispatchColorEvent:NV_COLOR_PICKER_EVENT_COMMIT packed:committed];
}

- (void)handleColorPanelWillClose:(NSNotification *)note {
  (void)note;
  [self flushPendingCommitAndStopObservingPanel];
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
      [self _stopObservingPanelClose];
      self.pendingCommit = NO;
      [self _dispatchColorEvent:NV_COLOR_PICKER_EVENT_COMMIT packed:packed];
    }
  }
  if (self.nodeId == 0u) return;
  // Compare with `supports_alpha = true` so visual alpha mismatches strip cleanly when `!supports_alpha`.
  const uint32_t current =
      nv::color_picker::apple::rgba_from_nscolor(well.color, /*supports_alpha=*/true, self.controlledColor);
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
  // Compare with `supports_alpha = true` so visual alpha mismatches strip cleanly when `!supports_alpha`.
  const uint32_t current = nv::color_picker::apple::rgba_from_cgcolor(
      sender.selectedColor.CGColor, /*supports_alpha=*/true, self.controlledColor);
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
  NvIosColorWell *iosWell = [view isKindOfClass:[NvIosColorWell class]] ? (NvIosColorWell *)view : nil;
  view.accessibilityElementsHidden = hidden ? YES : NO;
  if (hidden) {
    view.isAccessibilityElement = NO;
    iosWell.nvAccessibilityLabel = nil;
    view.accessibilityLabel = nil;
    view.accessibilityHint = nil;
    view.accessibilityValue = nil;
    return;
  }
  if (!explicit_role && default_role) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitButton;
  }
  UIAccessibilityTraits traits = view.accessibilityTraits;
  if (!interactive) traits |= UIAccessibilityTraitNotEnabled;
  else traits &= ~UIAccessibilityTraitNotEnabled;
  view.accessibilityTraits = traits;
  NSString *a11yLabel = explicit_label
      ? nv::apple::nsstring_or_nil_from_utf8(sem->label)
      : (props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label));
  iosWell.nvAccessibilityLabel = a11yLabel;
  view.accessibilityLabel = a11yLabel;
  view.accessibilityHint =
      (sem != nullptr && !sem->hint.empty()) ? nv::apple::nsstring_or_nil_from_utf8(sem->hint) : nil;
  view.accessibilityValue = explicit_value ? (nv::apple::nsstring_or_nil_from_utf8(sem->value) ?: @"") : hexVal;
#endif
}

class ColorPickerViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_COLOR_PICKER_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &in, float &w, float &h) const noexcept override { return measure_leaf_impl(in, w, h); }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    const float policy_w = static_cast<float>(NV_COLOR_PICKER_DEFAULT_WIDTH_PX);
    const float policy_h = static_cast<float>(NV_COLOR_PICKER_DEFAULT_HEIGHT_PX);
    float w = policy_w;
    float h = policy_h;
#if TARGET_OS_OSX
    static std::atomic<bool> probed{false};
    static CGSize cached = CGSizeZero;
    if (probed.load(std::memory_order_acquire)) {
      w = static_cast<float>(cached.width);
      h = static_cast<float>(cached.height);
    } else if ([NSThread isMainThread]) {
      @autoreleasepool {
        NSColorWell *probe = [[NSColorWell alloc] initWithFrame:NSZeroRect];
        const CGSize sz = probe.fittingSize;
        cached = CGSizeMake(sz.width > 0.0 ? std::ceil(sz.width) : policy_w,
                            sz.height > 0.0 ? std::ceil(sz.height) : policy_h);
      }
      probed.store(true, std::memory_order_release);
      w = static_cast<float>(cached.width);
      h = static_cast<float>(cached.height);
    }
#else
    static std::atomic<float> s_last_w{0.0f};
    static std::atomic<float> s_last_h{0.0f};
    if ([NSThread isMainThread]) {
      @autoreleasepool {
        static NSString *s_cat = nil;
        static CGSize s_size = CGSizeZero;
        NSString *curCat = UIApplication.sharedApplication.preferredContentSizeCategory;
        if (s_size.width <= 0.0 || (curCat != s_cat && ![curCat isEqualToString:s_cat])) {
          UIColorWell *probe = [[UIColorWell alloc] initWithFrame:CGRectZero];
          const CGSize sz = [probe sizeThatFits:CGSizeZero];
          s_size = CGSizeMake(sz.width > 0.0 ? std::ceil(sz.width) : policy_w,
                              sz.height > 0.0 ? std::ceil(sz.height) : policy_h);
          s_cat = [curCat copy];
          s_last_w.store(static_cast<float>(s_size.width), std::memory_order_relaxed);
          s_last_h.store(static_cast<float>(s_size.height), std::memory_order_relaxed);
        }
        w = static_cast<float>(s_size.width);
        h = static_cast<float>(s_size.height);
      }
    } else {
      const float lw = s_last_w.load(std::memory_order_relaxed);
      const float lh = s_last_h.load(std::memory_order_relaxed);
      if (lw > 0.0f && lh > 0.0f) { w = lw; h = lh; }
    }
#endif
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
    well.nvActionTarget = target;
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
      well.nvActionTarget = target;
      well.nvSupportsAlpha = props.supports_alpha ? YES : NO;
      if (@available(macOS 14.0, *)) {
        well.supportsAlpha = props.supports_alpha ? YES : NO;
      }
      if (well.active && [NSColorPanel sharedColorPanelExists]) {
        NSColorPanel *panel = [NSColorPanel sharedColorPanel];
        const BOOL nextShowsAlpha = props.supports_alpha ? YES : NO;
        if (panel.showsAlpha != nextShowsAlpha) {
          const BOOL prevSyncing = target != nil ? target.syncing : NO;
          if (target != nil) target.syncing = YES;
          panel.showsAlpha = nextShowsAlpha;
          if (target != nil) target.syncing = prevSyncing;
        }
      }
      if (!interactive && well.active) {
        [well deactivate];
      }
      const uint32_t current = rgba_from_nscolor(well.color, /*supports_alpha=*/true, 0u);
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
      const BOOL nextRtl = is_rtl ? YES : NO;
      const BOOL needsLayout = (wrap.nvRtl != nextRtl);
      wrap.nvRtl = nextRtl;
      UIColorWell *well = wrap.well;
      well.tag = static_cast<NSInteger>(ctx.node_id);
      well.supportsAlpha = props.supports_alpha ? YES : NO;
      well.title = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
      const uint32_t current = rgba_from_cgcolor(well.selectedColor.CGColor, /*supports_alpha=*/true, 0u);
      if (well.selectedColor == nil || current != normalized) {
        if (target != nil) target.syncing = YES;
        well.selectedColor = uicolor_from_rgba(normalized);
        if (target != nil) target.syncing = NO;
      }
      well.enabled = interactive ? YES : NO;
      const bool has_explicit_opacity = ctx.view_data != nullptr && ctx.view_data->style.opacity < 0.999f;
      well.alpha = (interactive || has_explicit_opacity)
                       ? 1.0
                       : (static_cast<CGFloat>(NV_COLOR_PICKER_DISABLED_ALPHA_PCT) / 100.0);
      well.semanticContentAttribute = is_rtl ? UISemanticContentAttributeForceRightToLeft
                                             : UISemanticContentAttributeForceLeftToRight;
      const BOOL hit = (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible)) ? YES : NO;
      wrap.userInteractionEnabled = hit;
      well.userInteractionEnabled = (hit && interactive) ? YES : NO;
      // Keep the wrapper transparent to accessibility and clear stale attributes written onto it.
      wrap.isAccessibilityElement = NO;
      wrap.accessibilityLabel = nil;
      wrap.accessibilityHint = nil;
      wrap.accessibilityValue = nil;
      wrap.accessibilityTraits = UIAccessibilityTraitNone;
      wrap.accessibilityContainerType = UIAccessibilityContainerTypeNone;
      wrap.accessibilityElementsHidden = (sem != nullptr && sem->hidden) ? YES : NO;
      wrap.accessibilityElements = (sem != nullptr && sem->hidden) ? @[] : @[well];
      apply_color_picker_accessibility(well, sem, props, interactive, normalized);
      if (needsLayout) [wrap setNeedsLayout];
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleColorPickerTarget *target = it->second;
#if TARGET_OS_OSX
      NvMacColorWell *wellToDeactivate = nil;
      if ([view isKindOfClass:[NvMacColorWell class]]) {
        NvMacColorWell *well = (NvMacColorWell *)view;
        well.nvActionTarget = nil;
        well.target = nil;
        well.action = nullptr;
        well.nvFocusHost = nil;
        if (well.active) wellToDeactivate = well;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
      [target invalidate];
      targets_.erase(it);
      if (wellToDeactivate != nil) [wellToDeactivate deactivate];
#else
      if ([view isKindOfClass:[NvIosColorPickerContainer class]]) {
        [((NvIosColorPickerContainer *)view).well removeTarget:target action:nil forControlEvents:UIControlEventAllEvents];
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
      [target invalidate];
      targets_.erase(it);
#endif
    }
  }

  bool focus_view(NvPlatformView *_Nonnull view) override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosColorPickerContainer class]]) view = ((NvIosColorPickerContainer *)view).well;
#endif
    return nv::apple::focus_platform_view(view);
  }
  bool blur_view(NvPlatformView *_Nonnull view) override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosColorPickerContainer class]]) view = ((NvIosColorPickerContainer *)view).well;
#endif
    return nv::apple::blur_platform_view(view);
  }
  bool is_view_focused(NvPlatformView *_Nonnull view) const override {
#if !TARGET_OS_OSX
    if ([view isKindOfClass:[NvIosColorPickerContainer class]]) view = ((NvIosColorPickerContainer *)view).well;
#endif
    return nv::apple::is_platform_view_focused(view);
  }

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

std::shared_ptr<nv::apple::NativeViewComponent> make_color_picker_view_component() { return std::make_shared<ColorPickerViewComponent>(); }
bool measure_color_picker_leaf(const NvLeafMeasureInput &in, float &w, float &h) noexcept { return ColorPickerViewComponent::measure_leaf_impl(in, w, h); }
}  // namespace nv::color_picker::apple
#else
namespace nv::color_picker::apple {
std::shared_ptr<nv::apple::NativeViewComponent> make_color_picker_view_component() { return nullptr; }
bool measure_color_picker_leaf(const NvLeafMeasureInput &, float &, float &) noexcept { return false; }
}  // namespace nv::color_picker::apple
#endif
