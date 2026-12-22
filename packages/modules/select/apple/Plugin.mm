#import <nv/select/apple/plugin.h>

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/platform/apple_objc.hpp>
#include <nv/host/utf8.h>
#include <nv/paint_helpers.hpp>
#include <nv/select/nv_select_policy.generated.h>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::select::apple {

namespace {

/// Decoded `nv.select` + core disabled state applied to a native Apple select (`NSPopUpButton`/`UIButton`+`UIMenu`).
struct SelectProps {
  std::vector<SelectOption> options;
  int32_t selected_index{-1};
  std::string_view placeholder;
  bool disabled{false};
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
};

#if !TARGET_OS_OSX
/// The UIKit trigger's button configuration showing `title`: one source for the realized button and
/// the measuring probe, so the measured size is the drawn size.
API_AVAILABLE(ios(15.0))
UIButtonConfiguration *trigger_configuration(UIButtonConfiguration *_Nullable base, NSString *title) {
  UIButtonConfiguration *cfg = base != nil ? [base copy] : [UIButtonConfiguration grayButtonConfiguration];
  cfg.cornerStyle = UIButtonConfigurationCornerStyleMedium;
  cfg.title = title;
  cfg.titleLineBreakMode = NSLineBreakByTruncatingTail;
  UIImageSymbolConfiguration *symCfg = [UIImageSymbolConfiguration configurationWithScale:UIImageSymbolScaleSmall];
  cfg.image = [UIImage systemImageNamed:@"chevron.up.chevron.down" withConfiguration:symCfg];
  cfg.imagePlacement = NSDirectionalRectEdgeTrailing;
  cfg.imagePadding = 6.0;
  cfg.contentInsets = NSDirectionalEdgeInsetsMake(6.0, 12.0, 6.0, 12.0);
  return cfg;
}
#endif

/// Border-box size of the real trigger control fitting every row label (`for_each_trigger_label`),
/// measured on a cached probe control. Main thread only (AppKit/UIKit), `false` elsewhere.
bool probe_native_trigger(const NvLeafMeasureInput &input, float &out_w, float &out_h) {
  if (![NSThread isMainThread]) return false;
  CGFloat w = 0.0;
  CGFloat h = 0.0;
  @autoreleasepool {
#if TARGET_OS_OSX
    static NSPopUpButton *probe = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [probe removeAllItems];
    NSMenu *menu = probe.menu;
    for_each_trigger_label(input, [&](std::string_view label) {
      [menu addItem:[[NSMenuItem alloc] initWithTitle:nv::host::apple::nsstring_from_utf8_or_empty(label)
                                               action:nil
                                        keyEquivalent:@""]];
    });
    if (menu.numberOfItems == 0) [menu addItem:[[NSMenuItem alloc] initWithTitle:@"" action:nil keyEquivalent:@""]];
    const NSSize fit = probe.fittingSize;
    w = fit.width;
    h = fit.height;
#else
    if (@available(iOS 15.0, *)) {
      static UIButton *probe = [UIButton buttonWithType:UIButtonTypeSystem];
      const CGSize unbounded = CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX);
      const auto fit = [&](NSString *title) {
        probe.configuration = trigger_configuration(nil, title);
        const CGSize size = [probe sizeThatFits:unbounded];
        w = std::max(w, size.width);
        h = std::max(h, size.height);
      };
      for_each_trigger_label(input,
                             [&](std::string_view label) { fit(nv::host::apple::nsstring_from_utf8_or_empty(label)); });
      if (h <= 0.0) fit(@"");
    }
#endif
  }
  out_w = static_cast<float>(w);
  out_h = static_cast<float>(h);
  return true;
}

}  // namespace

}  // namespace nv::select::apple

#if TARGET_OS_OSX
/// Native `NSPopUpButton` subclass preserving first-click activation and runtime focus forwarding.
@interface NvMacPopUpButton : NSPopUpButton <NvNativePointerView>
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@end

@implementation NvMacPopUpButton

- (BOOL)nvOwnsNativePointer {
  return self.enabled && self.superview != nil && !self.hidden;
}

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
/// Native `UIButton` subclass owning primary touches directly when enabled so
/// `NvAppleTopLayerPressRecognizer` lets UIKit menu presentation through.
@interface NvUiSelectButton : UIButton <NvNativePointerView>
@end

@implementation NvUiSelectButton

- (BOOL)nvOwnsNativePointer {
  return self.enabled && self.userInteractionEnabled && self.superview != nil && !self.hidden;
}

@end
#endif

@interface NvAppleSelectTarget : NSObject {
 @public
  std::vector<nv::select::SelectOption> options_;
}
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, assign) BOOL syncing;
@property (nonatomic, assign) int32_t controlledIndex;
@property (nonatomic, copy) NSString *placeholderText;
#if !TARGET_OS_OSX
@property (nonatomic, assign) BOOL menuBuilt;
@property (nonatomic, assign) int32_t lastAppliedIndex;
@property (nonatomic, copy, nullable) NSString *lastAppliedPlaceholder;
@property (nonatomic, assign) BOOL hasTint;
@property (nonatomic, assign) uint32_t controlledTint;
@property (nonatomic, assign) BOOL lastAppliedHasTint;
@property (nonatomic, assign) uint32_t lastAppliedTint;
#endif

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
- (void)syncPopUpSelection:(NSPopUpButton *)popUp;
- (void)handleSelectAction:(id)sender;
#else
- (void)syncButtonAppearanceAndMenu:(UIButton *)button;
- (void)handleSelectOptionIndex:(uint32_t)index fromButton:(UIButton *)button;
#endif
@end

@implementation NvAppleSelectTarget

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _controlledIndex = -1;
    _placeholderText = @"";
#if !TARGET_OS_OSX
    _menuBuilt = NO;
    _lastAppliedIndex = -2;
    _lastAppliedPlaceholder = nil;
#endif
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  _syncing = NO;
#if !TARGET_OS_OSX
  _menuBuilt = NO;
  _lastAppliedIndex = -2;
  _lastAppliedPlaceholder = nil;
#endif
  options_.clear();
}

- (void)_dispatchSelectIndex:(uint32_t)index {
  if (self.host == nil || self.nodeId == 0u || !self.interactive) return;
  [self.host dispatchTableEvent:NV_SELECT_EVENT_CHANGE
                       forTable:NV_TABLE_SELECT_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:&index
                   payloadCount:1u
                          bytes:nil];
}

#if TARGET_OS_OSX
- (void)syncPopUpSelection:(NSPopUpButton *)popUp {
  if (popUp == nil) return;
  self.syncing = YES;
  NSPopUpButtonCell *cell = [popUp.cell isKindOfClass:[NSPopUpButtonCell class]] ? (NSPopUpButtonCell *)popUp.cell : nil;
  const int32_t idx = self.controlledIndex;
  if (idx >= 0 && static_cast<size_t>(idx) < options_.size() && idx < popUp.numberOfItems) {
    const BOOL wasPlaceholder = (cell != nil && !cell.usesItemFromMenu);
    if (cell != nil) cell.usesItemFromMenu = YES;
    if (wasPlaceholder && popUp.indexOfSelectedItem == idx) {
      [popUp selectItemAtIndex:-1];
    }
    [popUp selectItemAtIndex:idx];
    [popUp synchronizeTitleAndSelectedItem];
    [popUp setNeedsDisplay:YES];
  } else {
    [popUp selectItemAtIndex:-1];
    if (cell != nil) {
      cell.usesItemFromMenu = NO;
      NSString *ph = self.placeholderText != nil ? self.placeholderText : @"";
      cell.menuItem = [[NSMenuItem alloc] initWithTitle:ph action:nil keyEquivalent:@""];
    }
    [popUp setNeedsDisplay:YES];
  }
  self.syncing = NO;
}

- (void)handleSelectAction:(id)sender {
  if (self.syncing) return;
  NSPopUpButton *popUp = [sender isKindOfClass:[NSPopUpButton class]] ? (NSPopUpButton *)sender : nil;
  if (popUp == nil) return;
  const NSInteger chosen = popUp.indexOfSelectedItem;
  if (self.interactive && chosen >= 0 && static_cast<size_t>(chosen) < options_.size() &&
      !options_[static_cast<size_t>(chosen)].disabled) {
    [self _dispatchSelectIndex:static_cast<uint32_t>(chosen)];
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledIndex` if Rust rejected/ignored the selection.
  [self syncPopUpSelection:popUp];
}
#else
- (void)syncButtonAppearanceAndMenu:(UIButton *)button {
  if (button == nil) return;
  self.syncing = YES;
  const int32_t sel = self.controlledIndex;
  const bool hasValid = sel >= 0 && static_cast<size_t>(sel) < options_.size();
  NSString *ph = self.placeholderText != nil ? self.placeholderText : @"";
  NSString *displayTitle = hasValid
      ? nv::host::apple::nsstring_from_utf8_or_empty(options_[static_cast<size_t>(sel)].label)
      : ph;

  UIColor *validColor = self.hasTint ? nv::apple::color_from_rgba(self.controlledTint) : [UIColor labelColor];
  if (@available(iOS 15.0, *)) {
    UIButtonConfiguration *cfg = nv::select::apple::trigger_configuration(button.configuration, displayTitle);
    cfg.baseForegroundColor = hasValid ? validColor : [UIColor secondaryLabelColor];
    button.configuration = cfg;
    button.contentHorizontalAlignment = UIControlContentHorizontalAlignmentLeading;
    button.changesSelectionAsPrimaryAction = NO;
  } else {
    [button setTitle:displayTitle forState:UIControlStateNormal];
    [button setTitleColor:(hasValid ? validColor : [UIColor secondaryLabelColor]) forState:UIControlStateNormal];
  }

  if (@available(iOS 14.0, *)) {
    NSMutableArray<UIAction *> *actions = [NSMutableArray arrayWithCapacity:options_.size()];
    __weak NvAppleSelectTarget *weakSelf = self;
    __weak UIButton *weakButton = button;
    for (size_t i = 0u; i < options_.size(); ++i) {
      const auto &opt = options_[i];
      NSString *title = nv::host::apple::nsstring_from_utf8_or_empty(opt.label);
      const uint32_t optIdx = static_cast<uint32_t>(i);
      UIAction *act = [UIAction actionWithTitle:title
                                          image:nil
                                     identifier:nil
                                        handler:^(__kindof UIAction *action) {
                                          (void)action;
                                          NvAppleSelectTarget *strongSelf = weakSelf;
                                          UIButton *strongBtn = weakButton;
                                          if (strongSelf != nil && strongBtn != nil) {
                                            [strongSelf handleSelectOptionIndex:optIdx fromButton:strongBtn];
                                          }
                                        }];
      if (opt.disabled) act.attributes = UIMenuElementAttributesDisabled;
      act.state = (hasValid && static_cast<size_t>(sel) == i) ? UIMenuElementStateOn : UIMenuElementStateOff;
      [actions addObject:act];
    }
    button.menu = [UIMenu menuWithTitle:@"" children:actions];
    button.showsMenuAsPrimaryAction = YES;
  }
  self.menuBuilt = YES;
  self.lastAppliedIndex = sel;
  self.lastAppliedPlaceholder = ph;
  self.lastAppliedHasTint = self.hasTint;
  self.lastAppliedTint = self.controlledTint;
  self.syncing = NO;
}

- (void)handleSelectOptionIndex:(uint32_t)index fromButton:(UIButton *)button {
  if (self.syncing || !self.interactive) return;
  if (static_cast<size_t>(index) < options_.size() && !options_[index].disabled) {
    [self _dispatchSelectIndex:index];
  }
  if (self.nodeId == 0u) return;
  // Controlled snapback: restore `controlledIndex` title & checkmark state if Rust rejected the update.
  [self syncButtonAppearanceAndMenu:button];
}
#endif

@end

namespace nv::select::apple {

namespace {

void apply_select_accessibility(NvPlatformView *view,
                                const nv::apple::NodeSemantics *sem,
                                const SelectProps &props,
                                bool interactive) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::Button;
  const bool valid_sel = props.selected_index >= 0 &&
                         static_cast<size_t>(props.selected_index) < props.options.size();
  const std::string_view val_sv = valid_sel
      ? std::string_view(props.options[static_cast<size_t>(props.selected_index)].label)
      : props.placeholder;

#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityPopUpButtonRole;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  view.accessibilityEnabled = interactive ? YES : NO;
  if (!hidden && !explicit_value) {
    view.accessibilityValue = val_sv.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(val_sv);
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
    view.accessibilityLabel = props.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(props.label);
  }
  if (!hidden && !explicit_value) {
    view.accessibilityValue = val_sv.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(val_sv);
  }
#endif
}

class SelectViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_SELECT_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  /// Sizes the trigger to the real control (`NSPopUpButton` / configured `UIButton`) fitting its
  /// placeholder and longest option label, so AppKit and UIKit draw it at their own control height
  /// with the native bezel. Off the main thread it falls back to the shared content measure at the
  /// last native height.
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    static nv::host::LeafNativeHeight s_native_h;
    return measure_native_select_leaf(
        input, s_native_h, [&](float &w, float &h) { return probe_native_trigger(input, w, h); }, out_w, out_h);
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_SELECT_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    return (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) ? 1u : 0u;
  }

  uint32_t resource_id(uint32_t node_index) const noexcept override {
    const nv::host::RowRef row = table_.at(node_index);
    return row.present() ? row.bits(NV_TABLE_SELECT_OPTIONS) : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const bool composite = ctx.scene != nullptr && nv::host::has_visual_children(*ctx.scene, ctx.node_index);
    NvAppleSelectTarget *target = [[NvAppleSelectTarget alloc] initWithHost:ctx.host nodeId:ctx.node_id];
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
    NvMacPopUpButton *popUp = [[NvMacPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    popUp.nvNodeId = ctx.node_id;
    popUp.nvFocusHost = ctx.host;
    popUp.autoenablesItems = NO;
    popUp.target = target;
    popUp.action = @selector(handleSelectAction:);
    popUp.wantsLayer = YES;
    return popUp;
#else
    NvUiSelectButton *btn = [NvUiSelectButton buttonWithType:UIButtonTypeSystem];
    btn.tag = static_cast<NSInteger>(ctx.node_id);
    btn.userInteractionEnabled = YES;
    if (@available(iOS 14.0, *)) {
      btn.showsMenuAsPrimaryAction = YES;
    }
    if (@available(iOS 15.0, *)) {
      btn.changesSelectionAsPrimaryAction = NO;
    }
    return btn;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    SelectProps props{};
    const uint32_t res_id = row.bits(NV_TABLE_SELECT_OPTIONS);
    if (res_id != 0u && ctx.resources != nil) {
      NSData *resData = ctx.resources(res_id, NV_TABLE_SELECT_OPTIONS_RESOURCE_KIND);
      if (resData != nil) {
        (void)decode_select_options(
            std::span<const uint8_t>(static_cast<const uint8_t *>(resData.bytes), resData.length), props.options);
      }
    }
    props.selected_index = row.i32(NV_TABLE_SELECT_SELECTED_INDEX);
    props.placeholder = row.str(NV_TABLE_SELECT_PLACEHOLDER, *ctx.scene);
    const bool core_disabled = ctx.view_data != nullptr && ctx.view_data->semantics.disabled;
    const bool subtree_disabled = ctx.tables != nullptr
        ? nv::host::is_subtree_disabled(*ctx.scene, ctx.tables->interaction, ctx.node_index)
        : nv::host::is_subtree_disabled(*ctx.scene, ctx.node_index);
    const bool is_rtl = ctx.scene->layout_direction(ctx.node_index) == NV_LAYOUT_DIR_RTL;
    props.disabled = row.boolean(NV_TABLE_SELECT_DISABLED) || core_disabled || subtree_disabled;
    props.label = row.str(NV_TABLE_SELECT_LABEL, *ctx.scene);
    if (const auto c = row.opt_color(NV_TABLE_SELECT_TINT)) props.tint = c->packed;

    const bool interactive = !props.disabled;
    const int32_t valid_index = (props.selected_index >= 0 &&
                                 static_cast<size_t>(props.selected_index) < props.options.size())
                                    ? props.selected_index
                                    : -1;

    NvAppleSelectTarget *target = nil;
    bool options_changed = true;
    if (const auto it = targets_.find(ctx.node_id); it != targets_.end()) {
      target = it->second;
      options_changed = target->options_ != props.options;
      if (options_changed) target->options_ = props.options;
      target.host = ctx.host;
      target.nodeId = ctx.node_id;
      target.interactive = interactive ? YES : NO;
      target.controlledIndex = valid_index;
      target.placeholderText = nv::host::apple::nsstring_from_utf8_or_empty(props.placeholder);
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
      apply_select_accessibility(container, sem, props, interactive);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacPopUpButton class]]) {
      NvMacPopUpButton *popUp = (NvMacPopUpButton *)view;
      popUp.nvNodeId = ctx.node_id;
      popUp.nvFocusHost = ctx.host;
      popUp.autoenablesItems = NO;
      if (target != nil) {
        if (options_changed || static_cast<size_t>(popUp.numberOfItems) != target->options_.size()) {
          target.syncing = YES;
          [popUp removeAllItems];
          NSMenu *menu = popUp.menu;
          menu.autoenablesItems = NO;
          for (size_t i = 0u; i < target->options_.size(); ++i) {
            const auto &opt = target->options_[i];
            NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:nv::host::apple::nsstring_from_utf8_or_empty(opt.label)
                                                          action:nil
                                                   keyEquivalent:@""];
            item.enabled = opt.disabled ? NO : YES;
            item.tag = static_cast<NSInteger>(i);
            [menu addItem:item];
          }
          target.syncing = NO;
        }
        [target syncPopUpSelection:popUp];
      }
      popUp.enabled = interactive ? YES : NO;
      popUp.userInterfaceLayoutDirection = is_rtl ? NSUserInterfaceLayoutDirectionRightToLeft
                                                  : NSUserInterfaceLayoutDirectionLeftToRight;
      popUp.contentTintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      popUp.refusesFirstResponder = (sem != nullptr && !sem->focusable) ? YES : NO;
      apply_select_accessibility(popUp, sem, props, interactive);
    }
#else
    if ([view isKindOfClass:[NvUiSelectButton class]]) {
      NvUiSelectButton *btn = (NvUiSelectButton *)view;
      btn.tag = static_cast<NSInteger>(ctx.node_id);
      btn.enabled = interactive ? YES : NO;
      btn.semanticContentAttribute = is_rtl ? UISemanticContentAttributeForceRightToLeft
                                            : UISemanticContentAttributeForceLeftToRight;
      btn.tintColor = props.tint.has_value() ? nv::apple::color_from_rgba(*props.tint) : nil;
      const BOOL hit =
          (ctx.view_data == nullptr || (!ctx.view_data->style.pointer_events_none && ctx.view_data->style.visible))
              ? YES
              : NO;
      btn.userInteractionEnabled = hit;
      if (target != nil) {
        const BOOL hasTint = props.tint.has_value() ? YES : NO;
        const uint32_t tintPacked = props.tint.value_or(0u);
        target.hasTint = hasTint;
        target.controlledTint = tintPacked;
        const bool placeholder_changed = target.lastAppliedPlaceholder == nil ||
                                         ![target.lastAppliedPlaceholder isEqualToString:target.placeholderText];
        const bool tint_changed =
            target.lastAppliedHasTint != hasTint || (hasTint && target.lastAppliedTint != tintPacked);
        if (options_changed || !target.menuBuilt || target.lastAppliedIndex != valid_index ||
            placeholder_changed || tint_changed) {
          [target syncButtonAppearanceAndMenu:btn];
        }
      }
      apply_select_accessibility(btn, sem, props, interactive);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if (const auto it = targets_.find(node_id); it != targets_.end()) {
      NvAppleSelectTarget *target = it->second;
#if TARGET_OS_OSX
      if ([view isKindOfClass:[NvMacPopUpButton class]]) {
        NvMacPopUpButton *popUp = (NvMacPopUpButton *)view;
        popUp.target = nil;
        popUp.action = nullptr;
        popUp.nvFocusHost = nil;
      } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
        ((NvAppleContainerView *)view).nvFocusHost = nil;
      }
#else
      if ([view isKindOfClass:[NvUiSelectButton class]]) {
        NvUiSelectButton *btn = (NvUiSelectButton *)view;
        if (@available(iOS 14.0, *)) btn.menu = nil;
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
  std::unordered_map<uint32_t, NvAppleSelectTarget *> targets_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_select_view_component() {
  return std::make_shared<SelectViewComponent>();
}

bool measure_select_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return SelectViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::select::apple
