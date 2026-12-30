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

#if !TARGET_OS_OSX
/// A line of a tree, as VoiceOver finds it. UIKit hides everything inside of an element, and such a line can have controls
/// inside. So its view is a container, and lists this before the controls (`-accessibilityElements`).
@interface NvTreeItemElement : UIAccessibilityElement
/// Makes the line the parent of these controls, and no longer that of others it has listed before.
- (void)nvList:(NSArray<UIView *> *)controls;
@end

/// Who VoiceOver takes for the parent of `view`; `nil` for the view it is in. iOS sets this for whatever an element lists and
/// never takes it back. Views are used again: a line that is in what was its checkbox before would be above and below itself,
/// and VoiceOver would look for its parents for ever.
static void nv_set_accessibility_parent(UIView *view, UIView *_Nullable parent) {
  if ([view respondsToSelector:@selector(setAccessibilityContainer:)]) {
    [(UIAccessibilityElement *)view setAccessibilityContainer:parent];
  }
}

@implementation NvTreeItemElement {
  NSHashTable<UIView *> *_listed;
}

- (void)nvList:(NSArray<UIView *> *)controls {
  UIView *line = self.accessibilityContainer;
  for (UIView *view in _listed) {
    if ([(UIAccessibilityElement *)view accessibilityContainer] == line) nv_set_accessibility_parent(view, nil);
  }
  _listed = controls.count > 0u ? [NSHashTable weakObjectsHashTable] : nil;
  for (UIView *view in controls) {
    [_listed addObject:view];
    nv_set_accessibility_parent(view, line);
  }
}

- (CGRect)accessibilityFrame {
  UIView *line = self.accessibilityContainer;
  return line != nil ? UIAccessibilityConvertFrameToScreenCoordinates(line.bounds, line) : CGRectZero;
}

- (BOOL)accessibilityActivate {
  if ((self.accessibilityTraits & UIAccessibilityTraitNotEnabled) != 0u) return NO;
  return [self.accessibilityContainer accessibilityActivate];
}
@end
#endif

@interface NvAppliedAccessibility : NSObject {
 @public
  nv::apple::NodeKind kind;
  nv::apple::NodeSemantics semantics;
#if !TARGET_OS_OSX
  bool hasSubviews;
  bool hasInteractiveDescendant;
  NvTreeItemElement *treeItem;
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
/// Whether people can do something with this view, or with what it lists. An item must not hide it.
bool uikit_is_control(UIView *view) {
  if (view.accessibilityContainerType == UIAccessibilityContainerTypeList) return true;
  if (NvAppliedAccessibility *applied = static_cast<NvAppliedAccessibility *>(
          objc_getAssociatedObject(view, &kNvAppliedA11yKey));
      applied != nil) {
    const A11yRole r = applied->semantics.role;
    if (r == A11yRole::List || r == A11yRole::Tree || r == A11yRole::ListItem || r == A11yRole::TreeItem ||
        r == A11yRole::Button || r == A11yRole::Link || r == A11yRole::TextBox ||
        r == A11yRole::CheckBox || r == A11yRole::Switch || r == A11yRole::Radio ||
        r == A11yRole::Slider || applied->semantics.focusable) {
      return true;
    }
  }
  UIAccessibilityTraits interactive =
      UIAccessibilityTraitButton | UIAccessibilityTraitLink | UIAccessibilityTraitAdjustable;
  if (@available(iOS 17.0, tvOS 17.0, *)) interactive |= UIAccessibilityTraitToggleButton;
  return [view isKindOfClass:[UIControl class]] ||
#if !TARGET_OS_TV
         ([view isKindOfClass:[UITextView class]] && ((UITextView *)view).editable) ||
#endif
         (view.isAccessibilityElement && (view.accessibilityTraits & interactive) != 0u);
}

/// Whether there is a control in this view. With `all`, it adds every one that is not in another.
bool uikit_find_controls(UIView *view, NSMutableArray *_Nullable all) {
  bool found = false;
  for (UIView *child in view.subviews) {
    if (child.hidden || child.accessibilityElementsHidden) continue;
    if (uikit_is_control(child)) {
      if (all == nil) return true;
      [all addObject:child];
      found = true;
    } else if (uikit_find_controls(child, all)) {
      if (all == nil) return true;
      found = true;
    }
  }
  return found;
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

/// Whether a node is one of a set in a list or a tree.
static bool uikit_is_item(A11yRole role) noexcept { return role == A11yRole::ListItem || role == A11yRole::TreeItem; }

bool uikit_list_item_is_element(const NodeSemantics &sem, bool has_blocking_descendant) noexcept {
  if (sem.hidden || sem.role != A11yRole::ListItem || has_blocking_descendant) return false;
  const bool hasLive = sem.live.has_value() && *sem.live != NV_ARIA_LIVE_OFF;
  const bool isSelected =
      (sem.selected.has_value() && *sem.selected == NV_ARIA_TRI_STATE_TRUE) || sem.current.has_value();
  return sem.has_explicit_label || !sem.label.empty() || !sem.hint.empty() || !sem.key_shortcuts.empty() ||
         sem.focusable || isSelected || sem.expanded.has_value() || hasLive ||
         (sem.pos_in_set > 0u && sem.set_size > 0u);
}

static NSString *_Nullable nsstring_hint_with_key_shortcuts(const std::string &hint,
                                                            const std::string &key_shortcuts) {
  if (key_shortcuts.empty()) return nsstring_or_nil_from_utf8(hint);
  NSString *ks = nsstring_or_nil_from_utf8(key_shortcuts);
  if (ks == nil) return nsstring_or_nil_from_utf8(hint);
  NSString *h = nsstring_or_nil_from_utf8(hint);
  if (h == nil || h.length == 0u) return [NSString stringWithFormat:@"Shortcut: %@", ks];
  return [NSString stringWithFormat:@"%@, Shortcut: %@", h, ks];
}

std::string format_uikit_item_value(const NodeSemantics &sem, std::string_view combined_value) {
  if (!uikit_is_item(sem.role) || sem.pos_in_set == 0u || sem.set_size == 0u) {
    return std::string(combined_value);
  }
  std::string posStr = std::to_string(sem.pos_in_set) + " of " + std::to_string(sem.set_size);
  if (combined_value.empty()) return posStr;
  std::string out;
  out.reserve(combined_value.size() + 2u + posStr.size());
  out.append(combined_value);
  out.append(", ");
  out.append(posStr);
  return out;
}

#if !TARGET_OS_OSX
/// The view is no line of a tree any more.
static void drop_tree_item(NvAppliedAccessibility *applied) {
  [applied->treeItem nvList:@[]];
  applied->treeItem = nil;
}
#endif

void clear_node_accessibility_cache(NvPlatformView *_Nullable view) {
  if (view == nil) return;
  NvAppliedAccessibility *applied =
      static_cast<NvAppliedAccessibility *>(objc_getAssociatedObject(view, &kNvAppliedA11yKey));
  if (applied == nil) return;
#if !TARGET_OS_OSX
  drop_tree_item(applied);
#endif
  objc_setAssociatedObject(view, &kNvAppliedA11yKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

void reset_node_accessibility_for_recycle(NvPlatformView *_Nullable view) {
  if (view == nil) return;
#if !TARGET_OS_OSX
  nv_set_accessibility_parent(view, nil);
#endif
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
  view.accessibilityRowCount = 0;
  view.accessibilityIndex = 0;
  view.accessibilityRowIndexRange = NSMakeRange(0, 0);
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
  clear_node_accessibility_cache(view);
}

void apply_node_accessibility(NvPlatformView *view, NodeKind kind, const NodeSemantics &sem) {
  if (view == nil) return;
  NvAppliedAccessibility *cached =
      static_cast<NvAppliedAccessibility *>(objc_getAssociatedObject(view, &kNvAppliedA11yKey));
  const bool hasLive = sem.live.has_value() && *sem.live != NV_ARIA_LIVE_OFF;
  const BOOL isElement = !sem.hidden && sem.role != A11yRole::None &&
      (sem.role != A11yRole::Group || sem.has_explicit_label || !sem.hint.empty() || !sem.key_shortcuts.empty() ||
       sem.explicit_role || sem.current.has_value() || sem.selected.has_value() || sem.expanded.has_value() || hasLive);
  // Fast path: pristine layout container with default non-element, non-live, non-hidden semantics
  // needs zero `setAccessibility*:` calls and zero `objc_setAssociatedObject` allocations.
  if (cached == nil && kind == NodeKind::Container && !isElement && !hasLive &&
      !sem.hidden && !sem.disabled && !sem.focusable && !sem.keep_focus_on_press &&
      [view isKindOfClass:[NvAppleContainerView class]]) {
    return;
  }
#if !TARGET_OS_OSX
  const bool needsSubviewCheck = (sem.role == A11yRole::Group || sem.role == A11yRole::ListItem);
  const bool isSelectableWrapper = [view isKindOfClass:[NvIosSelectableTextView class]];
  const bool hasSubviews = needsSubviewCheck
                               ? (sem.has_children || (!isSelectableWrapper && view.subviews.count > 0u))
                               : false;
  const bool needsInteractiveCheck = (sem.role == A11yRole::ListItem && hasSubviews);
  const bool hasInteractiveDescendant =
      needsInteractiveCheck ? (sem.has_blocking_list_descendant || uikit_find_controls(view, nil))
                            : sem.has_blocking_list_descendant;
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
  NSString *hintStr = isElement ? nsstring_hint_with_key_shortcuts(sem.hint, sem.key_shortcuts) : nil;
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
  view.accessibilityRowCount = (isElement && sem.role == A11yRole::List) ? static_cast<NSInteger>(sem.list_item_count) : 0;
  if (isElement && sem.role == A11yRole::ListItem && sem.pos_in_set > 0u) {
    view.accessibilityIndex = static_cast<NSInteger>(sem.pos_in_set - 1u);
    view.accessibilityRowIndexRange = NSMakeRange(sem.pos_in_set - 1u, 1u);
  } else {
    view.accessibilityIndex = 0;
    view.accessibilityRowIndexRange = NSMakeRange(0, 0);
  }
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
  const bool hasLeafSemantics = sem.has_explicit_label || !sem.hint.empty() || !sem.key_shortcuts.empty() || sem.focusable || isSelected || sem.expanded.has_value() || hasLive;
  const BOOL isAlwaysContainer =
      (kind == NodeKind::Scroll) || sem.role == A11yRole::None || sem.role == A11yRole::ScrollArea ||
      sem.role == A11yRole::List || sem.role == A11yRole::Tree || [view isKindOfClass:[UIScrollView class]];
  const BOOL isSemanticLeafGroup =
      sem.role == A11yRole::Group && !hasSubviews && hasLeafSemantics;
  const BOOL isLeafOrInteractiveListItem =
      uikit_list_item_is_element(sem, hasInteractiveDescendant) ? YES : NO;
  const BOOL isContainerRole =
      isAlwaysContainer ||
      (sem.role == A11yRole::Group && !isSemanticLeafGroup) ||
      (sem.role == A11yRole::ListItem && !isLeafOrInteractiveListItem);
  const BOOL isUiKitElement = !sem.hidden && !isContainerRole;
  // When a selectable text wrapper has materialized its child `UITextView`, route semantics to
  // that child as the single stable accessibility owner instead of flipping the wrapper back on.
  NSObject *a11yTarget = view;
  if ([view isKindOfClass:[NvIosSelectableTextView class]]) {
    if (UITextView *childTv = ((NvIosSelectableTextView *)view).nvMaterializedTextView; childTv != nil) {
      view.isAccessibilityElement = NO;
      view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
      view.accessibilityElementsHidden = sem.hidden;
      a11yTarget = childTv;
    }
  }
  if (sem.role == A11yRole::TreeItem && !sem.hidden && [view isKindOfClass:[NvAppleContainerView class]]) {
    if (cached->treeItem == nil) cached->treeItem = [[NvTreeItemElement alloc] initWithAccessibilityContainer:view];
    view.isAccessibilityElement = NO;
    view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
    view.accessibilityElementsHidden = NO;
    // It says what the element in it says. Without this, it would keep what it said as something else.
    view.accessibilityLabel = view.accessibilityHint = view.accessibilityValue = nil;
    view.accessibilityTraits = UIAccessibilityTraitNone;
    a11yTarget = cached->treeItem;
  } else {
    drop_tree_item(cached);
  }
  a11yTarget.isAccessibilityElement = isUiKitElement;
  if (a11yTarget == view) {
    if (!isUiKitElement && !sem.hidden) {
      if (sem.role == A11yRole::List || sem.role == A11yRole::Tree) view.accessibilityContainerType = UIAccessibilityContainerTypeList;
      else if (sem.has_explicit_label) view.accessibilityContainerType = UIAccessibilityContainerTypeSemanticGroup;
      else view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
    } else {
      view.accessibilityContainerType = UIAccessibilityContainerTypeNone;
    }
    view.accessibilityElementsHidden = sem.hidden;
  }
  a11yTarget.accessibilityLabel = (!sem.hidden && (isUiKitElement || sem.has_explicit_label)) ? nsstring_or_nil_from_utf8(sem.label) : nil;
  a11yTarget.accessibilityHint = isUiKitElement ? hintStr : nil;
  if (isUiKitElement && sem.role == A11yRole::ProgressBar && sem.value_now.has_value() && !sem.has_explicit_value) {
    a11yTarget.accessibilityValue = [NSString stringWithFormat:@"%g", *sem.value_now];
  } else if (isUiKitElement && sem.checked.has_value() && !sem.has_explicit_value &&
             (sem.role == A11yRole::CheckBox || sem.role == A11yRole::Switch || sem.role == A11yRole::Radio)) {
    a11yTarget.accessibilityValue = *sem.checked == NV_ARIA_TRI_STATE_TRUE ? @"1" : @"0";
  } else if (isUiKitElement && uikit_is_item(sem.role) && sem.pos_in_set > 0u && sem.set_size > 0u) {
    const std::string formatted = format_uikit_item_value(
        sem, combinedVal != nil ? std::string_view(combinedVal.UTF8String) : std::string_view{});
    a11yTarget.accessibilityValue = nsstring_or_nil_from_utf8(formatted);
  } else if (isUiKitElement && combinedVal != nil) {
    a11yTarget.accessibilityValue = combinedVal;
  } else if (![a11yTarget isKindOfClass:[UIControl class]]) a11yTarget.accessibilityValue = nil;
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
  a11yTarget.accessibilityTraits = traits;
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
- (NSArray *)accessibilityElements {
  NvAppliedAccessibility *applied =
      static_cast<NvAppliedAccessibility *>(objc_getAssociatedObject(self, &nv::apple::kNvAppliedA11yKey));
  if (applied == nil || applied->treeItem == nil) return [super accessibilityElements];
  // Asked for when somebody listens. So it always has the controls that are there now, and costs nothing otherwise.
  NSMutableArray *elements = [NSMutableArray array];
  (void)nv::apple::uikit_find_controls(self, elements);
  // Views lie in the order that they are painted in. People hear them in the order that they are read in.
  const bool is_rtl = self.effectiveUserInterfaceLayoutDirection == UIUserInterfaceLayoutDirectionRightToLeft;
  [elements sortWithOptions:NSSortStable usingComparator:^NSComparisonResult(UIView *a, UIView *b) {
    const CGRect one = [a convertRect:a.bounds toView:self], other = [b convertRect:b.bounds toView:self];
    if (CGRectGetMaxY(one) <= CGRectGetMinY(other)) return NSOrderedAscending;
    if (CGRectGetMaxY(other) <= CGRectGetMinY(one)) return NSOrderedDescending;
    const CGFloat by = is_rtl ? CGRectGetMaxX(other) - CGRectGetMaxX(one) : CGRectGetMinX(one) - CGRectGetMinX(other);
    return by < 0.0 ? NSOrderedAscending : by > 0.0 ? NSOrderedDescending : NSOrderedSame;
  }];
  [applied->treeItem nvList:elements];
  [elements insertObject:applied->treeItem atIndex:0u];
  return elements;
}

- (id)accessibilityHitTest:(CGPoint)point withEvent:(UIEvent *)event API_AVAILABLE(ios(18.0), tvos(18.0), visionos(2.0)) {
  NvAppliedAccessibility *applied =
      static_cast<NvAppliedAccessibility *>(objc_getAssociatedObject(self, &nv::apple::kNvAppliedA11yKey));
  if (applied != nil && applied->treeItem != nil) {
    // UIKit takes the first element that is there, and that is the line with everything in it. A finger is to find what it
    // would press.
    NSMutableArray *controls = [NSMutableArray array];
    (void)nv::apple::uikit_find_controls(self, controls);
    for (UIView *view = [self hitTest:point withEvent:event]; view != nil && view != self; view = view.superview) {
      if ([controls containsObject:view]) {
        return [view accessibilityHitTest:[view convertPoint:point fromView:self] withEvent:event];
      }
    }
  }
  return [super accessibilityHitTest:point withEvent:event];
}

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
