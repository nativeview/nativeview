// Native AppKit (`NSAccessibility`) / UIKit (`UIAccessibility`) projection with per-view diff
// caching and VoiceOver bidirectional actions, split out of `Support.mm`.
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/support.h>

#import <objc/runtime.h>

#include <nv/host/owned_events.hpp>
#include <nv/host/session.hpp>

#include <cmath>
#include <cstring>

@interface NvAppliedAccessibility : NSObject {
 @public
  nv::apple::NodeKind kind;
  nv::apple::NodeSemantics semantics;
#if !TARGET_OS_OSX
  bool hasSubviews;
  bool hasInteractiveDescendant;
#endif
}
@end

@implementation NvAppliedAccessibility
@end

namespace nv::apple {

namespace {

char kNvAppliedA11yKey;

#if TARGET_OS_OSX
NSAccessibilityRole appkit_role_for(A11yRole role) {
  switch (role) {
    case A11yRole::Button: return NSAccessibilityButtonRole;
    case A11yRole::Text: return NSAccessibilityStaticTextRole;
    // AppKit defines no constant; `AXHeading` matches WebKit and VoiceOver's heading rotor.
    case A11yRole::Header: return @"AXHeading";
    case A11yRole::TextBox: return NSAccessibilityTextFieldRole;
    case A11yRole::ScrollArea: return NSAccessibilityScrollAreaRole;
    case A11yRole::Image: return NSAccessibilityImageRole;
    case A11yRole::List: return NSAccessibilityListRole;
    case A11yRole::Tree: return NSAccessibilityOutlineRole;
    case A11yRole::TreeItem: return NSAccessibilityRowRole;
    case A11yRole::CheckBox:
    case A11yRole::Switch: return NSAccessibilityCheckBoxRole;
    case A11yRole::Radio: return NSAccessibilityRadioButtonRole;
    case A11yRole::Link: return NSAccessibilityLinkRole;
    case A11yRole::Slider: return NSAccessibilitySliderRole;
    case A11yRole::ProgressBar: return NSAccessibilityProgressIndicatorRole;
    default: return NSAccessibilityGroupRole;
  }
}
#else
bool uikit_has_interactive_descendant(UIView *view) {
  UIAccessibilityTraits kInteractiveTraits =
      UIAccessibilityTraitButton | UIAccessibilityTraitLink | UIAccessibilityTraitAdjustable;
  if (@available(iOS 17.0, tvOS 17.0, *)) kInteractiveTraits |= UIAccessibilityTraitToggleButton;
  for (UIView *child in view.subviews) {
    if (child.hidden || child.accessibilityElementsHidden) continue;
    if ([child isKindOfClass:[UIControl class]] ||
#if !TARGET_OS_TV
        ([child isKindOfClass:[UITextView class]] && ((UITextView *)child).editable) ||
#endif
        (child.isAccessibilityElement && (child.accessibilityTraits & kInteractiveTraits) != 0u)) {
      return true;
    }
    if (uikit_has_interactive_descendant(child)) return true;
  }
  return false;
}
#endif

bool dispatch_a11y_key(NvAppleComponentHost *host, uint32_t nodeId, std::string_view key,
                       std::string_view code) {
  if (host == nil || nodeId == 0u) return false;
  nv::host::OwnedEvents evs;
  const uint64_t ts = nv::host::EventFactory::now_us();
  if (!evs.push_key(host.surfaceId, nodeId, ts, NV_INTERACTION_EVENT_KEY_DOWN, key, code, 0u, 0u) ||
      !evs.push_key(host.surfaceId, nodeId, ts, NV_INTERACTION_EVENT_KEY_UP, key, code, 0u, 0u)) {
    return false;
  }
  [host dispatchOwnedEvents:std::move(evs)];
  return true;
}

}  // namespace

void clear_node_accessibility_cache(NvPlatformView *_Nullable view) {
  if (view == nil) return;
  if (objc_getAssociatedObject(view, &kNvAppliedA11yKey) != nil) {
    objc_setAssociatedObject(view, &kNvAppliedA11yKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
}

void reset_node_accessibility_for_recycle(NvPlatformView *_Nullable view) {
  if (view == nil) return;
  if (objc_getAssociatedObject(view, &kNvAppliedA11yKey) == nil) return;
#if TARGET_OS_OSX
  view.accessibilityElement = NO;
  view.accessibilityRole = NSAccessibilityGroupRole;
  if (view.accessibilitySubrole != nil) view.accessibilitySubrole = nil;
  view.accessibilityLabel = nil;
  view.accessibilityHelp = nil;
  view.accessibilityEnabled = YES;
  view.accessibilitySelected = NO;
  view.accessibilityDisclosed = NO;
  view.accessibilityRequired = NO;
  view.accessibilityMinValue = nil;
  view.accessibilityMaxValue = nil;
  if (![view isKindOfClass:[NSTextField class]]) view.accessibilityValue = nil;
#else
  view.isAccessibilityElement = NO;
  view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
  view.accessibilityElementsHidden = NO;
  view.accessibilityLabel = nil;
  view.accessibilityHint = nil;
  if (![view isKindOfClass:[UIControl class]]) view.accessibilityValue = nil;
  view.accessibilityTraits = UIAccessibilityTraitNone;
#endif
  objc_setAssociatedObject(view, &kNvAppliedA11yKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

void apply_node_accessibility(NvPlatformView *view, NodeKind kind, const NodeSemantics &sem) {
  if (view == nil) return;
  NvAppliedAccessibility *cached =
      static_cast<NvAppliedAccessibility *>(objc_getAssociatedObject(view, &kNvAppliedA11yKey));
  const bool hasLive = sem.live.has_value() && *sem.live != NV_ARIA_LIVE_OFF;
  const BOOL isElement = !sem.hidden && sem.role != A11yRole::None &&
      (sem.role != A11yRole::Group || sem.has_explicit_label || !sem.hint.empty() || sem.explicit_role ||
       sem.current.has_value() || sem.selected.has_value() || sem.expanded.has_value() || hasLive);
  // Fast path: pristine layout container with default non-element, non-live, non-hidden semantics
  // needs zero `setAccessibility*:` calls and zero `objc_setAssociatedObject` allocations.
  if (cached == nil && kind == NodeKind::Container && !isElement && !hasLive &&
      !sem.hidden && !sem.disabled && !sem.focusable && !sem.keep_focus_on_press &&
      [view isKindOfClass:[NvAppleContainerView class]]) {
    return;
  }
#if !TARGET_OS_OSX
  const bool needsSubviewCheck = (sem.role == A11yRole::Group || sem.role == A11yRole::ListItem);
  const bool hasSubviews = needsSubviewCheck ? (sem.has_children || view.subviews.count > 0u) : false;
  const bool needsInteractiveCheck = (sem.role == A11yRole::ListItem && sem.focusable && hasSubviews);
  const bool hasInteractiveDescendant = needsInteractiveCheck ? uikit_has_interactive_descendant(view) : false;
#endif
  if (cached != nil && cached->kind == kind && cached->semantics == sem
#if !TARGET_OS_OSX
      && (!needsSubviewCheck || cached->hasSubviews == hasSubviews) &&
      (!needsInteractiveCheck || cached->hasInteractiveDescendant == hasInteractiveDescendant)
#endif
  ) {
    if (sem.live.has_value() && *sem.live != NV_ARIA_LIVE_OFF) {
      update_live_region_announcement(view, sem);
    }
    return;
  }
  if (cached == nil) {
    cached = [[NvAppliedAccessibility alloc] init];
    objc_setAssociatedObject(view, &kNvAppliedA11yKey, cached, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  cached->kind = kind;
  cached->semantics = sem;
#if !TARGET_OS_OSX
  cached->hasSubviews = hasSubviews;
  cached->hasInteractiveDescendant = hasInteractiveDescendant;
#endif

  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)view).nvFocusable = sem.focusable;
    ((NvAppleContainerView *)view).nvKeepFocusOnPress = sem.keep_focus_on_press;
  }
  const bool isSelected = isElement && ((sem.selected.has_value() && *sem.selected == NV_ARIA_TRI_STATE_TRUE) || sem.current.has_value());
  NSString *hintStr = isElement ? nsstring_or_nil_from_utf8(sem.hint) : nil;
  NSString *expStr = (isElement && sem.expanded.has_value())
                         ? (*sem.expanded != NV_ARIA_TRI_STATE_FALSE ? @"expanded" : @"collapsed") : nil;
  NSString *combinedVal = (isElement && sem.has_explicit_value)
                              ? (expStr != nil ? [NSString stringWithFormat:@"%@, %@", nsstring_or_nil_from_utf8(sem.value) ?: @"", expStr]
                                               : (nsstring_or_nil_from_utf8(sem.value) ?: @""))
                              : expStr;
#if TARGET_OS_OSX
  NSString *labelStr = isElement ? nsstring_or_nil_from_utf8(sem.label) : nil;
  view.accessibilityElement = isElement;
  view.accessibilityRole = appkit_role_for(sem.role);
  if (sem.role == A11yRole::Switch) { view.accessibilitySubrole = NSAccessibilitySwitchSubrole; }
  else if ([view.accessibilitySubrole isEqualToString:NSAccessibilitySwitchSubrole]) { view.accessibilitySubrole = nil; }
  view.accessibilityLabel = labelStr;
  view.accessibilityHelp = hintStr;
  view.accessibilityEnabled = !sem.disabled;
  view.accessibilitySelected = isSelected ? YES : NO;
  view.accessibilityDisclosed = (isElement && sem.expanded.has_value() && *sem.expanded != NV_ARIA_TRI_STATE_FALSE) ? YES : NO;
  view.accessibilityRequired = (isElement && sem.required) ? YES : NO;
  view.accessibilityMinValue = (isElement && sem.value_min.has_value()) ? @(*sem.value_min) : nil;
  view.accessibilityMaxValue = (isElement && sem.value_max.has_value()) ? @(*sem.value_max) : nil;
  if (isElement && (sem.role == A11yRole::Slider || sem.role == A11yRole::ProgressBar) && sem.value_now.has_value() && !sem.has_explicit_value) {
    view.accessibilityValue = @(*sem.value_now);
  } else if (isElement && sem.checked.has_value() && !sem.has_explicit_value &&
             (sem.role == A11yRole::CheckBox || sem.role == A11yRole::Switch || sem.role == A11yRole::Radio)) {
    view.accessibilityValue = @(*sem.checked == NV_ARIA_TRI_STATE_TRUE ? 1 : *sem.checked == NV_ARIA_TRI_STATE_MIXED ? 2 : 0);
  } else if (combinedVal != nil) {
    view.accessibilityValue = combinedVal;
  } else if (kind == NodeKind::Text) {
    // Static text reports its value: the logical text, not the painted `text-overflow` cut.
    view.accessibilityValue = nsstring_or_nil_from_utf8(sem.text);
  } else if (![view isKindOfClass:[NSTextField class]]) view.accessibilityValue = nil;
#else
  const bool hasLeafSemantics = sem.has_explicit_label || !sem.hint.empty() || sem.focusable || isSelected || sem.expanded.has_value() || hasLive;
  const BOOL isAlwaysContainer =
      (kind == NodeKind::Scroll) || sem.role == A11yRole::None || sem.role == A11yRole::ScrollArea ||
      sem.role == A11yRole::List || sem.role == A11yRole::Tree || [view isKindOfClass:[UIScrollView class]];
  const BOOL isSemanticLeafGroup =
      sem.role == A11yRole::Group && !hasSubviews && hasLeafSemantics;
  const BOOL isLeafOrInteractiveListItem =
      sem.role == A11yRole::ListItem &&
      ((!hasSubviews && hasLeafSemantics) || (sem.focusable && !hasInteractiveDescendant));
  const BOOL isContainerRole =
      isAlwaysContainer ||
      (sem.role == A11yRole::Group && !isSemanticLeafGroup) ||
      (sem.role == A11yRole::ListItem && !isLeafOrInteractiveListItem);
  const BOOL isUiKitElement = !sem.hidden && !isContainerRole;
  view.isAccessibilityElement = isUiKitElement;
  if (!isUiKitElement && !sem.hidden) {
    if (sem.role == A11yRole::List || sem.role == A11yRole::Tree) view.accessibilityContainerType = UIAccessibilityContainerTypeList;
    else if (sem.has_explicit_label) view.accessibilityContainerType = UIAccessibilityContainerTypeSemanticGroup;
    else view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
  } else {
    view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
  }
  view.accessibilityElementsHidden = sem.hidden;
  view.accessibilityLabel = (!sem.hidden && (isUiKitElement || sem.has_explicit_label)) ? nsstring_or_nil_from_utf8(sem.label) : nil;
  view.accessibilityHint = isUiKitElement ? hintStr : nil;
  if (isUiKitElement && sem.role == A11yRole::ProgressBar && sem.value_now.has_value() && !sem.has_explicit_value) {
    view.accessibilityValue = [NSString stringWithFormat:@"%g", *sem.value_now];
  } else if (isUiKitElement && sem.checked.has_value() && !sem.has_explicit_value &&
             (sem.role == A11yRole::CheckBox || sem.role == A11yRole::Switch || sem.role == A11yRole::Radio)) {
    view.accessibilityValue = *sem.checked == NV_ARIA_TRI_STATE_TRUE ? @"1" : @"0";
  } else if (isUiKitElement && combinedVal != nil) {
    view.accessibilityValue = combinedVal;
  } else if (![view isKindOfClass:[UIControl class]]) view.accessibilityValue = nil;
  UIAccessibilityTraits traits = UIAccessibilityTraitNone;
  switch (sem.role) {
    case A11yRole::Button:
    case A11yRole::Radio: traits |= UIAccessibilityTraitButton; break;
    case A11yRole::CheckBox:
    case A11yRole::Switch:
      if (@available(iOS 17.0, tvOS 17.0, *)) traits |= UIAccessibilityTraitToggleButton;
      else traits |= UIAccessibilityTraitButton;
      break;
    case A11yRole::Header: traits |= UIAccessibilityTraitHeader; break;
    case A11yRole::Text: traits |= UIAccessibilityTraitStaticText; break;
    case A11yRole::Image: traits |= UIAccessibilityTraitImage; break;
    case A11yRole::Link: traits |= UIAccessibilityTraitLink; break;
    case A11yRole::Slider: traits |= UIAccessibilityTraitAdjustable; break;
    default: break;
  }
  if (sem.disabled) traits |= UIAccessibilityTraitNotEnabled;
  if (isSelected || (sem.role == A11yRole::Radio && sem.checked.has_value() && *sem.checked == NV_ARIA_TRI_STATE_TRUE)) {
    traits |= UIAccessibilityTraitSelected;
  }
  view.accessibilityTraits = traits;
  if ([view isKindOfClass:[UIControl class]]) ((UIControl *)view).enabled = !sem.disabled;
#endif
  update_live_region_announcement(view, sem);
}

}  // namespace nv::apple

@implementation NvAppleContainerView (NvAccessibilityActions)
#if TARGET_OS_OSX
- (BOOL)accessibilityPerformPress {
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || self.nvNodeId == 0u || !self.accessibilityEnabled) return NO;
  [host dispatchPressOnNodeId:self.nvNodeId
                            x:static_cast<float>(NSMidX(self.bounds))
                            y:static_cast<float>(NSMidY(self.bounds))];
  return YES;
}

- (BOOL)accessibilityPerformShowMenu {
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || self.nvNodeId == 0u || !self.accessibilityEnabled) return NO;
  nv::host::OwnedEvents evs;
  if (!evs.push_context_menu(host.surfaceId, self.nvNodeId, nv::host::EventFactory::now_us(),
                             static_cast<float>(NSMidX(self.bounds)),
                             static_cast<float>(NSMidY(self.bounds)))) {
    return NO;
  }
  [host dispatchOwnedEvents:std::move(evs)];
  return YES;
}

- (BOOL)accessibilityPerformIncrement {
  if (!self.accessibilityEnabled) return NO;
  return nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowRight", "ArrowRight") ? YES : NO;
}

- (BOOL)accessibilityPerformDecrement {
  if (!self.accessibilityEnabled) return NO;
  return nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowLeft", "ArrowLeft") ? YES : NO;
}

- (void)setAccessibilityValue:(id)value {
  [super setAccessibilityValue:value];
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || host.isReconciling || self.nvNodeId == 0u || !self.accessibilityEnabled) return;
  if (![self.accessibilityRole isEqualToString:NSAccessibilitySliderRole]) return;
  if (![value isKindOfClass:[NSNumber class]]) return;
  const double v = [(NSNumber *)value doubleValue];
  if (!std::isfinite(v)) return;
  nv::apple::clear_node_accessibility_cache(self);
  uint8_t bytes[8];
  std::memcpy(bytes, &v, sizeof(bytes));
  NSData *payload = [NSData dataWithBytes:bytes length:sizeof(bytes)];
  [host dispatchCustomEvent:@"setnumericvalue"
               payloadBytes:payload
                   onNodeId:self.nvNodeId
                      flags:NV_EVENT_FLAG_NO_BUBBLE];
}
#else
- (BOOL)accessibilityActivate {
  NvAppleComponentHost *host = self.nvFocusHost;
  if (host == nil || self.nvNodeId == 0u || (self.accessibilityTraits & UIAccessibilityTraitNotEnabled) != 0u) {
    return NO;
  }
  [host dispatchPressOnNodeId:self.nvNodeId
                            x:static_cast<float>(CGRectGetMidX(self.bounds))
                            y:static_cast<float>(CGRectGetMidY(self.bounds))];
  return YES;
}

- (void)accessibilityIncrement {
  if ((self.accessibilityTraits & UIAccessibilityTraitNotEnabled) != 0u) return;
  (void)nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowRight", "ArrowRight");
}

- (void)accessibilityDecrement {
  if ((self.accessibilityTraits & UIAccessibilityTraitNotEnabled) != 0u) return;
  (void)nv::apple::dispatch_a11y_key(self.nvFocusHost, self.nvNodeId, "ArrowLeft", "ArrowLeft");
}
#endif
@end
