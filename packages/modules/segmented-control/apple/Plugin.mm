#import <nv/segmented_control/apple/plugin.h>

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/platform/apple_objc.hpp>
#include <nv/paint_helpers.hpp>
#include <nv/segmented_control/nv_segmented_control_policy.generated.h>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <memory>
#include <string_view>
#include <unordered_map>
#include <vector>

#if TARGET_OS_OSX
/// Native `NSSegmentedControl` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacSegmentedControl : NSSegmentedControl <NvNativePointerView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacSegmentedControl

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

@end
#else
/// Native `UISegmentedControl` subclass owning primary pointer taps directly while letting
/// enclosing `UIScrollView`s cancel touches for vertical scrolling (`touchesShouldCancelInContentView:`).
@interface NvIosSegmentedControl : UISegmentedControl <NvNativePointerView>
@end

@implementation NvIosSegmentedControl
- (BOOL)nvOwnsNativePointer { return self.enabled; }
@end
#endif

@interface NvAppleSegmentedControlTarget : NSObject {
 @public
  std::vector<uint8_t> lastOptionsBytes_;
}
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, assign) BOOL syncing;
@property (nonatomic, assign) uint32_t segmentCount;
@property (nonatomic, assign) uint32_t disabledMask;
@property (nonatomic, assign) int32_t controlledIndex;
@property (nonatomic, assign) BOOL optionsSynced;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)syncSegmentedSelection:(NSSegmentedControl *)control;
- (void)handleSegmentedAction:(id)sender;
#else
- (void)syncSegmentedSelection:(UISegmentedControl *)control;
- (void)handleSegmentedAction:(UISegmentedControl *)sender;
#endif
@end

@implementation NvAppleSegmentedControlTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _controlledIndex = -1;
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _syncing = NO;
  _segmentCount = 0u;
  _disabledMask = 0u;
  _controlledIndex = -1;
  _optionsSynced = NO;
  lastOptionsBytes_.clear();
}

- (void)_dispatchSegmentIndex:(uint32_t)index {
  if (self.host == nil || self.nodeId == 0u || !self.interactive) return;
  [self.host dispatchTableEvent:NV_SEGMENTED_CONTROL_EVENT_CHANGE
                       forTable:NV_TABLE_SEGMENTED_CONTROL_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:&index
                   payloadCount:1u
                          bytes:nil];
}

#if TARGET_OS_OSX
- (void)syncSegmentedSelection:(NSSegmentedControl *)control {
  if (control == nil) return;
  self.syncing = YES;
  const int32_t idx = self.controlledIndex;
  if (idx >= 0 && static_cast<uint32_t>(idx) < self.segmentCount && idx < control.segmentCount) {
    if (control.selectedSegment != idx) {
      control.selectedSegment = idx;
    }
  } else {
    for (NSInteger i = 0; i < control.segmentCount; ++i) {
      if ([control isSelectedForSegment:i]) {
        [control setSelected:NO forSegment:i];
      }
    }
    if (control.selectedSegment != -1) {
      control.selectedSegment = -1;
    }
  }
  self.syncing = NO;
}

- (void)handleSegmentedAction:(id)sender {
  if (self.syncing) return;
  NSSegmentedControl *control =
      [sender isKindOfClass:[NSSegmentedControl class]] ? (NSSegmentedControl *)sender : nil;
  if (control == nil) return;
  const NSInteger chosen = control.selectedSegment;
  if (self.interactive && chosen >= 0 && static_cast<uint32_t>(chosen) < self.segmentCount &&
      static_cast<int32_t>(chosen) != self.controlledIndex &&
      (self.disabledMask & (1u << static_cast<uint32_t>(chosen))) == 0u) {
    [self _dispatchSegmentIndex:static_cast<uint32_t>(chosen)];
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledIndex` if Rust rejected/ignored the selection.
  [self syncSegmentedSelection:control];
}
#else
- (void)syncSegmentedSelection:(UISegmentedControl *)control {
  if (control == nil) return;
  self.syncing = YES;
  const int32_t idx = self.controlledIndex;
  const NSInteger targetIdx =
      (idx >= 0 && static_cast<uint32_t>(idx) < self.segmentCount &&
       static_cast<NSUInteger>(idx) < control.numberOfSegments)
          ? static_cast<NSInteger>(idx)
          : UISegmentedControlNoSegment;
  if (control.selectedSegmentIndex != targetIdx) {
    control.selectedSegmentIndex = targetIdx;
  }
  self.syncing = NO;
}

- (void)handleSegmentedAction:(UISegmentedControl *)sender {
  if (self.syncing || sender == nil) return;
  const NSInteger chosen = sender.selectedSegmentIndex;
  if (self.interactive && chosen >= 0 && static_cast<uint32_t>(chosen) < self.segmentCount &&
      static_cast<int32_t>(chosen) != self.controlledIndex &&
      (self.disabledMask & (1u << static_cast<uint32_t>(chosen))) == 0u) {
    [self _dispatchSegmentIndex:static_cast<uint32_t>(chosen)];
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledIndex` if Rust rejected/ignored the selection.
  [self syncSegmentedSelection:sender];
}
#endif

@end

namespace nv::segmented_control::apple {

namespace {

void apply_segmented_accessibility(NvPlatformView *view,
                                   const nv::apple::NodeSemantics *sem,
                                   const SegmentedControlProps &props,
                                   const SegmentedOptions &segs,
                                   bool interactive) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Radio;
  const std::optional<SegmentOptionView> selected =
      props.selected_index >= 0 ? segs.get(static_cast<size_t>(props.selected_index)) : std::nullopt;
  const std::string_view val_sv = selected.has_value() ? selected->label : std::string_view{};

#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityRadioGroupRole;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel =
        props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = interactive ? YES : NO;
  if (!hidden && !explicit_value) {
    view.accessibilityValue = val_sv.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(val_sv);
  }
#else
  // `UISegmentedControl` exposes individual segment buttons as accessibility children; only mark
  // composite `NvAppleContainerView`s as leaf accessibility elements.
  if (![view isKindOfClass:[UISegmentedControl class]]) {
    if (!hidden && !explicit_role && default_role) {
      view.isAccessibilityElement = YES;
    }
    if (!hidden) {
      UIAccessibilityTraits traits = view.accessibilityTraits;
      if (!interactive) traits |= UIAccessibilityTraitNotEnabled;
      else traits &= ~UIAccessibilityTraitNotEnabled;
      view.accessibilityTraits = traits;
    }
    if (!hidden && !explicit_value) {
      view.accessibilityValue = val_sv.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(val_sv);
    }
  } else {
    view.isAccessibilityElement = NO;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel =
        props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
#endif
}

std::string_view labels_of(const NvLeafMeasureInput &input) noexcept {
  return nv::host::leaf_row_str(input, NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS);
}

/// Border-box size of the real segmented control holding every `sizing_labels` line, measured on
/// a probe control. Main thread only (AppKit/UIKit); `false` elsewhere or without a size.
bool probe_native_segments(const NvLeafMeasureInput &input, float &out_w, float &out_h) {
  if (![NSThread isMainThread]) return false;
  NSMutableArray<NSString *> *labels = [NSMutableArray array];
  nv::host::leaf_for_each_line(labels_of(input), [&](std::string_view line) {
    [labels addObject:nv::host::apple::nsstring_from_utf8_or_empty(line)];
  });
  if (labels.count == 0) [labels addObject:@""];
  CGSize fit = CGSizeZero;
  @autoreleasepool {
#if TARGET_OS_OSX
    NSSegmentedControl *probe = [NSSegmentedControl segmentedControlWithLabels:labels
                                                                  trackingMode:NSSegmentSwitchTrackingSelectOne
                                                                        target:nil
                                                                        action:nil];
    probe.segmentDistribution = NSSegmentDistributionFillEqually;
    fit = probe.fittingSize;
#else
    UISegmentedControl *probe = [[UISegmentedControl alloc] initWithItems:labels];
    fit = [probe sizeThatFits:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
#endif
  }
  if (!(fit.width > 0.0 && fit.height > 0.0)) return false;
  out_w = static_cast<float>(std::ceil(fit.width));
  out_h = static_cast<float>(std::ceil(fit.height));
  return true;
}

class SegmentedControlViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_SEGMENTED_CONTROL_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  /// Sizes the control to the real `NSSegmentedControl` / `UISegmentedControl` holding the row's
  /// `sizing_labels` (every segment label), so segments never truncate and the frame keeps the
  /// toolkit's control height. Off the main thread it falls back to the shared content measure at
  /// the last native height.
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
    static std::atomic<float> s_native_h{0.0f};
    float native_w = 0.0f;
    float native_h = 0.0f;
    if (probe_native_segments(input, native_w, native_h)) {
      s_native_h.store(native_h, std::memory_order_relaxed);
      uint32_t count = 0u;
      nv::host::leaf_for_each_line(labels_of(input), [&](std::string_view) { ++count; });
      const float min_w = std::min(native_w, segment_widths(count, 0.0f).min);
      return nv::host::leaf_measure_clamped_box(input, native_w, native_h, min_w, out_w, out_h);
    }
    const float last_h = s_native_h.load(std::memory_order_relaxed);
    return nv::segmented_control::measure_segmented_control_leaf(
        input, out_w, out_h, last_h > 0.0f ? last_h : policy_default_height_px());
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_SEGMENTED_CONTROL_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  uint32_t resource_id(uint32_t node_index) const noexcept override {
    const nv::host::RowRef row = table_.at(node_index);
    return row.present() ? row.bits(NV_TABLE_SEGMENTED_CONTROL_OPTIONS) : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleSegmentedControlTarget *target =
        [[NvAppleSegmentedControlTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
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
    NvMacSegmentedControl *control = [[NvMacSegmentedControl alloc] initWithFrame:NSZeroRect];
    control.nvNodeId = ctx.node_id;
    control.nvFocusHost = ctx.host;
    control.trackingMode = NSSegmentSwitchTrackingSelectOne;
    control.segmentDistribution = NSSegmentDistributionFillEqually;
    control.target = target;
    control.action = @selector(handleSegmentedAction:);
    control.wantsLayer = YES;
    return control;
#else
    NvIosSegmentedControl *control = [[NvIosSegmentedControl alloc] initWithFrame:CGRectZero];
    control.tag = static_cast<NSInteger>(ctx.node_id);
    control.userInteractionEnabled = YES;
    [control addTarget:target
                action:@selector(handleSegmentedAction:)
      forControlEvents:UIControlEventValueChanged];
    return control;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    SegmentedOptions segs{};
    NSData *resData = nil;
    const uint32_t res_id = row.bits(NV_TABLE_SEGMENTED_CONTROL_OPTIONS);
    if (res_id != 0u && ctx.resources != nil) {
      resData = ctx.resources(res_id, NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND);
      if (resData != nil) {
        segs = SegmentedOptions::from_bytes(
                   std::span<const uint8_t>(static_cast<const uint8_t *>(resData.bytes), resData.length))
                   .value_or(SegmentedOptions{});
      }
    }
    const auto count = static_cast<uint32_t>(segs.size());

    SegmentedControlProps props{};
    props.selected_index = row.i32(NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = ctx.tables != nullptr
        ? nv::host::is_subtree_disabled(*ctx.scene, ctx.tables->interaction, ctx.node_index)
        : nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    const bool is_rtl = ctx.scene->layout_direction(ctx.node_index) == NV_LAYOUT_DIR_RTL;
    props.disabled = row.boolean(NV_TABLE_SEGMENTED_CONTROL_DISABLED) || core_disabled || subtree_disabled;
    props.label = row.str(NV_TABLE_SEGMENTED_CONTROL_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_SEGMENTED_CONTROL_TINT)) props.tint = c->packed;

    const bool interactive = !props.disabled;
    const int32_t valid_index =
        (props.selected_index >= 0 && static_cast<uint32_t>(props.selected_index) < count)
            ? props.selected_index
            : -1;

    NvAppleSegmentedControlTarget *target = nil;
    bool options_changed = true;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      options_changed = nv::apple::assign_nsdata_bytes(target->lastOptionsBytes_, resData) || !target.optionsSynced;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target.segmentCount = count;
      target.disabledMask = segs.disabled_mask();
      target.controlledIndex = valid_index;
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
      if (target != nil) target.optionsSynced = YES;
      apply_segmented_accessibility(container, sem, props, segs, interactive);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacSegmentedControl class]]) {
      NvMacSegmentedControl *control = (NvMacSegmentedControl *)view;
      control.nvNodeId = ctx.node_id;
      control.nvFocusHost = ctx.host;
      if (target != nil) {
        if (options_changed || static_cast<uint32_t>(control.segmentCount) != count) {
          target.syncing = YES;
          control.segmentCount = static_cast<NSInteger>(count);
          NSInteger i = 0;
          segs.for_each([&](SegmentOptionView opt) {
            [control setLabel:nv::host::apple::nsstring_from_utf8_or_empty(opt.label) forSegment:i];
            [control setEnabled:(opt.disabled ? NO : YES) forSegment:i];
            ++i;
          });
          target.optionsSynced = YES;
          target.syncing = NO;
        }
        [target syncSegmentedSelection:control];
      }
      control.enabled = interactive ? YES : NO;
      control.userInterfaceLayoutDirection = is_rtl ? NSUserInterfaceLayoutDirectionRightToLeft
                                                    : NSUserInterfaceLayoutDirectionLeftToRight;
      control.selectedSegmentBezelColor =
          props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      control.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_segmented_accessibility(control, sem, props, segs, interactive);
    }
#else
    if ([view isKindOfClass:[UISegmentedControl class]]) {
      UISegmentedControl *control = (UISegmentedControl *)view;
      control.tag = static_cast<NSInteger>(ctx.node_id);
      if (target != nil) {
        if (options_changed || static_cast<uint32_t>(control.numberOfSegments) != count) {
          target.syncing = YES;
          const bool same_count = static_cast<uint32_t>(control.numberOfSegments) == count;
          if (!same_count) [control removeAllSegments];
          NSUInteger i = 0;
          segs.for_each([&](SegmentOptionView opt) {
            if (same_count) {
              [control setTitle:nv::host::apple::nsstring_from_utf8_or_empty(opt.label) forSegmentAtIndex:i];
            } else {
              [control insertSegmentWithTitle:nv::host::apple::nsstring_from_utf8_or_empty(opt.label)
                                      atIndex:i
                                     animated:NO];
            }
            [control setEnabled:(opt.disabled ? NO : YES) forSegmentAtIndex:i];
            ++i;
          });
          target.optionsSynced = YES;
          target.syncing = NO;
        }
        [target syncSegmentedSelection:control];
      }
      control.enabled = interactive ? YES : NO;
      control.semanticContentAttribute = is_rtl ? UISemanticContentAttributeForceRightToLeft
                                                : UISemanticContentAttributeForceLeftToRight;
      control.selectedSegmentTintColor =
          props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      const BOOL hit =
          (ctx.view_data == nullptr ||
           (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      control.userInteractionEnabled = hit;
      apply_segmented_accessibility(control, sem, props, segs, interactive);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleSegmentedControlTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacSegmentedControl class]]) {
        NvMacSegmentedControl *control = (NvMacSegmentedControl *)view;
        control.target = nil;
        control.action = nullptr;
        control.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#else
      if ([view isKindOfClass:[UISegmentedControl class]]) {
        [(UISegmentedControl *)view removeTarget:target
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
  std::unordered_map<uint32_t, NvAppleSegmentedControlTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_segmented_control_view_component() {
  return std::make_shared<SegmentedControlViewComponent>();
}

bool measure_segmented_control_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return SegmentedControlViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::segmented_control::apple
