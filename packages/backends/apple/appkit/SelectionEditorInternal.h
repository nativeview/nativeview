#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/support.h>

#include <algorithm>
#include <cmath>

namespace nv::apple {

inline NSRect sanitize_editor_box(NSRect r) noexcept {
  const CGFloat x = std::isfinite(r.origin.x) ? r.origin.x : 0.0;
  const CGFloat y = std::isfinite(r.origin.y) ? r.origin.y : 0.0;
  const CGFloat w = (std::isfinite(r.size.width) && r.size.width > 0.0) ? r.size.width : 0.0;
  const CGFloat h = (std::isfinite(r.size.height) && r.size.height > 0.0) ? r.size.height : 0.0;
  return NSMakeRect(x, y, w, h);
}

inline NSRange clamp_composed_range(NSString *str, NSRange r) {
  const NSUInteger len = str.length;
  if (len == 0u) return NSMakeRange(0, 0);
  NSUInteger loc = std::min(r.location, len);
  if (loc < len) {
    const NSRange cluster = [str rangeOfComposedCharacterSequenceAtIndex:loc];
    if (cluster.location < loc) loc = cluster.location;
  }
  const NSUInteger rawLen = std::min(r.length, len - loc);
  if (rawLen == 0u) return NSMakeRange(loc, 0);
  return [str rangeOfComposedCharacterSequencesForRange:NSMakeRange(loc, rawLen)];
}

inline bool is_selection_nav_key_event(NSEvent *event) {
  const NSEventModifierFlags mods = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
  if ((mods & (NSEventModifierFlagCommand | NSEventModifierFlagControl)) != 0u) return true;
  NSString *chars = event.charactersIgnoringModifiers;
  if (chars.length != 1u) return false;
  switch ([chars characterAtIndex:0u]) {
    case NSTabCharacter:
    case NSBackTabCharacter:
    case 0x1Bu:  // Escape
    case NSUpArrowFunctionKey:
    case NSDownArrowFunctionKey:
    case NSLeftArrowFunctionKey:
    case NSRightArrowFunctionKey:
    case NSHomeFunctionKey:
    case NSEndFunctionKey:
    case NSPageUpFunctionKey:
    case NSPageDownFunctionKey:
      return true;
    default:
      return false;
  }
}

}  // namespace nv::apple
