#import <nv/apple/keyboard_reveal.h>

#if !TARGET_OS_OSX && !TARGET_OS_TV

#import <nv/apple/keyboard_observer.h>

#include <algorithm>
#include <cmath>
#include <utility>
#include <vector>

namespace {

/// What a scroll view was before, to take it back.
struct Saved {
  __weak UIScrollView *scroll = nil;
  CGFloat added_inset = 0.0;
  CGFloat offset = 0.0;
  CGFloat revealed_offset = 0.0;
};

/// A scroll view around the field, in the coordinates of the surface.
struct Step {
  UIScrollView *scroll = nil;
  /// Where it ends, and its inset there without ours.
  CGFloat bottom = 0.0;
  CGFloat own_inset = 0.0;
  CGFloat added_inset = 0.0;
  CGFloat from = 0.0;
  CGFloat to = 0.0;
};

UIView *_Nullable first_responder(UIView *_Nullable root, int depth = 0) {
  if (root == nil || depth > 64) return nil;
  if (root.isFirstResponder) return root;
  for (UIView *sub in root.subviews) {
    if (UIView *found = first_responder(sub, depth + 1)) return found;
  }
  return nil;
}

bool scrolls_vertically(UIScrollView *scroll) {
  if (!scroll.scrollEnabled || [scroll isKindOfClass:[UITextView class]]) return false;
  const bool only_sideways = scroll.contentSize.width > scroll.bounds.size.width + 0.5 &&
                             scroll.contentSize.height <= scroll.bounds.size.height + 0.5 && !scroll.alwaysBounceVertical;
  return !only_sideways;
}

/// The last offset with this inset at the end.
CGFloat last_offset(UIScrollView *scroll, CGFloat bottom_inset) {
  return std::max<CGFloat>(-scroll.contentInset.top,
                           scroll.contentSize.height + bottom_inset - scroll.bounds.size.height);
}

void add_bottom_inset(UIScrollView *scroll, CGFloat added) {
  if (std::fabs(added) <= 0.01) return;
  UIEdgeInsets content = scroll.contentInset;
  content.bottom = std::max<CGFloat>(0.0, content.bottom + added);
  scroll.contentInset = content;
  UIEdgeInsets indicator = scroll.verticalScrollIndicatorInsets;
  indicator.bottom = std::max<CGFloat>(0.0, indicator.bottom + added);
  scroll.verticalScrollIndicatorInsets = indicator;
}

void animate(double seconds, void (^change)(void)) {
  if (seconds > 0.01 && !UIAccessibilityIsReduceMotionEnabled()) {
    [UIView animateWithDuration:seconds
                          delay:0.0
                        options:(UIViewAnimationOptionBeginFromCurrentState | UIViewAnimationOptionAllowUserInteraction)
                     animations:change
                     completion:nil];
  } else {
    change();
  }
}

void take_back(const Saved &saved, double seconds) {
  UIScrollView *scroll = saved.scroll;
  if (scroll == nil) return;
  animate(seconds, ^{
    add_bottom_inset(scroll, -saved.added_inset);
    const CGFloat now = scroll.contentOffset.y;
    // Where people have scrolled to since, they stay.
    const CGFloat wanted = std::fabs(now - saved.revealed_offset) <= 1.5 ? saved.offset : now;
    const CGFloat to = std::clamp(wanted, -scroll.contentInset.top, last_offset(scroll, scroll.contentInset.bottom));
    if (std::fabs(to - now) > 0.5) scroll.contentOffset = CGPointMake(scroll.contentOffset.x, to);
  });
}

}  // namespace

@implementation NvAppleKeyboardReveal {
  std::vector<Saved> _saved;
  float _height;
  CGSize _size;
  __weak UIView *_field;
}

- (void)takeBackWithDuration:(double)seconds {
  const std::vector<Saved> saved = std::exchange(_saved, {});
  for (const Saved &one : saved) take_back(one, seconds);
}

- (void)reset {
  _height = 0.0f;
  _size = CGSizeZero;
  _field = nil;
  [self takeBackWithDuration:0.0];
}

- (void)updateInView:(UIView *)view keyboardHeight:(float)height resizes:(BOOL)resizes {
  if (std::fabs(height - _height) <= 0.5f && std::fabs(view.bounds.size.width - _size.width) <= 0.5 &&
      std::fabs(view.bounds.size.height - _size.height) <= 0.5 && first_responder(view) == _field) {
    return;
  }
  [self revealInView:view keyboardHeight:height resizes:resizes duration:0.0];
}

- (void)revealInView:(UIView *)view keyboardHeight:(float)height resizes:(BOOL)resizes duration:(double)seconds {
  if (view.window == nil) return;
  _height = height;
  _size = view.bounds.size;
  _field = height > 0.5f ? first_responder(view) : nil;
  if (height <= 0.5f) {
    [self takeBackWithDuration:seconds];
    return;
  }
  UIView *field = _field;
  const float surface = std::max(0.0f, static_cast<float>(_size.height) - (resizes ? height : 0.0f));
  const CGFloat limit = nv::apple::keyboard_reveal_limit(surface, height, true, resizes);
  if (field == nil || field == view || !std::isfinite(limit)) return;

  std::vector<Step> steps;
  for (UIView *next = field.superview; next != nil; next = next == view ? nil : next.superview) {
    if ([next isKindOfClass:[UIScrollView class]] && scrolls_vertically((UIScrollView *)next)) {
      steps.push_back(Step{.scroll = (UIScrollView *)next});
    }
  }
  // The field before was in other scroll views.
  std::erase_if(_saved, [&](const Saved &saved) {
    UIScrollView *scroll = saved.scroll;
    const bool stays = scroll != nil && std::any_of(steps.begin(), steps.end(), [&](const Step &s) { return s.scroll == scroll; });
    if (!stays) take_back(saved, seconds);
    return !stays;
  });

  // From the inside out: each scrolls as little as it takes, and what is around it does the rest.
  const CGFloat keyboard_top = CGRectGetMaxY(view.bounds) - (resizes ? 0.0 : static_cast<CGFloat>(height));
  const CGRect at = [field convertRect:field.bounds toView:view];
  CGFloat field_top = CGRectGetMinY(at), field_bottom = CGRectGetMaxY(at);
  for (Step &step : steps) {
    UIScrollView *scroll = step.scroll;
    for (const Saved &saved : _saved) {
      if (saved.scroll == scroll) step.added_inset = saved.added_inset;
    }
    const CGRect frame = [scroll convertRect:scroll.bounds toView:view];
    step.bottom = CGRectGetMaxY(frame);
    step.own_inset = std::max<CGFloat>(0.0, scroll.contentInset.bottom - step.added_inset);
    step.from = step.to = scroll.contentOffset.y;
    if (scroll.isDragging || scroll.isTracking || scroll.isDecelerating) continue;
    const CGFloat top = CGRectGetMinY(frame) + scroll.contentInset.top, bottom = step.bottom - step.own_inset;
    // One that begins below the limit shows the field in itself, and what is around it lifts both.
    const CGFloat visible_bottom = limit > top ? std::min(bottom, limit) : bottom;
    const CGFloat by = nv::apple::reveal_delta(static_cast<float>(field_top), static_cast<float>(field_bottom),
                                               static_cast<float>(top), static_cast<float>(visible_bottom));
    if (std::fabs(by) <= 0.5) continue;
    const CGFloat most = last_offset(scroll, std::max(step.own_inset, resizes ? 0.0 : step.bottom - limit));
    step.to = std::clamp(step.from + by, -scroll.contentInset.top, most);
    field_top -= step.to - step.from;
    field_bottom -= step.to - step.from;
  }

  // From the outside in: how much of each the keyboard covers once everything around it has moved. With more room than that,
  // iOS takes the field for covered and scrolls it away.
  CGFloat lifted = 0.0;
  for (auto step = steps.rbegin(); step != steps.rend(); ++step) {
    UIScrollView *scroll = step->scroll;
    const bool moves = std::fabs(step->to - step->from) > 0.5;
    const CGFloat covered = step->bottom - lifted - keyboard_top;
    const CGFloat scrolled_into = moves ? step->to - last_offset(scroll, 0.0) : 0.0;
    const CGFloat added = std::max<CGFloat>(0.0, std::max(covered, scrolled_into) - step->own_inset);
    lifted += step->to - step->from;

    auto saved = std::find_if(_saved.begin(), _saved.end(), [&](const Saved &s) { return s.scroll == scroll; });
    if (saved == _saved.end()) {
      if (added <= 0.5 && !moves) continue;
      saved = _saved.insert(_saved.end(), Saved{.scroll = scroll, .offset = step->from, .revealed_offset = step->to});
    } else if (moves) {
      saved->revealed_offset = step->to;
    }
    const CGFloat change = added - step->added_inset, to = step->to;
    saved->added_inset = added;
    animate(seconds, ^{
      add_bottom_inset(scroll, change);
      if (moves) scroll.contentOffset = CGPointMake(scroll.contentOffset.x, to);
    });
  }
}

@end

#endif
