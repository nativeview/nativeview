#import "probe_keyboard.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import <nv/apple/component_host.h>
#import <nv/apple/keyboard_observer.h>
#import <nv/apple/keyboard_reveal.h>

#include <cmath>
#include <cstring>

/// Has the focus like a text field, and no keyboard comes with it.
@interface NvProbeField : UIView
@end

@implementation NvProbeField
- (BOOL)canBecomeFirstResponder { return YES; }
@end

/// As much of a host as the observer of the keyboard asks for.
@interface NvProbeKeyboardHost : NSObject
@property (nonatomic) BOOL isLayoutHeld;
/// The heights of the keyboard that the app heard of.
@property (nonatomic, readonly) NSMutableArray<NSNumber *> *heights;
@end

@implementation NvProbeKeyboardHost
- (instancetype)init {
  if ((self = [super init])) _heights = [NSMutableArray array];
  return self;
}
- (BOOL)pushHostEvent:(uint32_t)eventId serviceId:(uint32_t)serviceId bytes:(const uint8_t *)bytes length:(NSUInteger)length {
  if (serviceId != NV_SERVICE_WINDOW || eventId != NV_EVENT_WINDOW_KEYBOARD_INSETS || length != sizeof(NvKeyboardInsets)) return YES;
  NvKeyboardInsets insets{};
  std::memcpy(&insets, bytes, sizeof(insets));
  [_heights addObject:@(insets.height)];
  return YES;
}
@end

namespace nv::ios::e2e {

namespace {

constexpr CGFloat kHeight = 874.0, kKeyboard = 336.0, kKeyboardTop = kHeight - kKeyboard, kLimit = kKeyboardTop - 8.0;

UIScrollView *scroll_in(UIView *parent, CGRect frame, CGFloat content) {
  UIScrollView *scroll = [[UIScrollView alloc] initWithFrame:frame];
  scroll.contentInsetAdjustmentBehavior = UIScrollViewContentInsetAdjustmentNever;
  scroll.contentSize = CGSizeMake(frame.size.width, content);
  [parent addSubview:scroll];
  return scroll;
}

NvProbeField *field_in(UIView *parent, CGFloat y) {
  NvProbeField *field = [[NvProbeField alloc] initWithFrame:CGRectMake(36, y, 280, 32)];
  [parent addSubview:field];
  return field;
}

}  // namespace

bool run_keyboard_probe(UIWindow *window, std::string &outFailReason) {
  UIView *root = [[UIView alloc] initWithFrame:CGRectMake(0, 0, 402, kHeight)];
  [window addSubview:root];
  NvAppleKeyboardReveal *reveal = [[NvAppleKeyboardReveal alloc] init];
  const auto expect = [&](bool is_true, NSString *what) {
    if (!is_true && outFailReason.empty()) outFailReason = std::string("keyboard: ") + what.UTF8String;
  };
  const auto same = [&](CGFloat found, CGFloat expected, NSString *what) {
    expect(std::fabs(found - expected) <= 0.5, [NSString stringWithFormat:@"%@: %g instead of %g", what, found, expected]);
  };
  const auto open = [&] { [reveal revealInView:root keyboardHeight:kKeyboard resizes:NO duration:0.0]; };
  const auto close = [&] { [reveal revealInView:root keyboardHeight:0.0f resizes:NO duration:0.0]; };
  const auto in_root = [&](UIView *view) { return [view convertRect:view.bounds toView:root]; };
  const auto begin = [&] {
    [reveal reset];
    for (UIView *view in root.subviews) [view removeFromSuperview];
  };
  // The field is above the keyboard and not cut by what it is in. iOS looks for it as well, when it gets the focus and when the
  // keyboard is there, and has nothing left to do.
  const auto shows = [&](UIView *field, NSArray<UIScrollView *> *around, NSString *what) {
    const CGRect at = in_root(field);
    expect(CGRectGetMaxY(at) <= kLimit + 0.5 && CGRectGetMinY(at) >= -0.5,
           [NSString stringWithFormat:@"%@: the field is at %g to %g", what, CGRectGetMinY(at), CGRectGetMaxY(at)]);
    for (UIScrollView *scroll in around) {
      expect(CGRectContainsRect(CGRectInset(in_root(scroll), 0, -0.5), at), [what stringByAppendingString:@": the list cuts the field"]);
      const CGFloat before = scroll.contentOffset.y;
      [scroll scrollRectToVisible:[field convertRect:field.bounds toView:scroll] animated:NO];
      same(scroll.contentOffset.y, before, [what stringByAppendingString:@": iOS scrolls again"]);
    }
  };

  // A list that begins below the keyboard's top, at the end of what is in sight, and a new row in its last line.
  UIScrollView *page = scroll_in(root, root.bounds, 3000);
  UIScrollView *list = scroll_in(page, CGRectMake(36, 658, 330, 484), 15000);
  list.contentOffset = CGPointMake(0, 2908);
  UIView *row = field_in(list, 3345);
  [row becomeFirstResponder];
  open();
  shows(row, @[list, page], @"a list below the keyboard");
  same(list.contentOffset.y, 2908, @"the list stays where it was");
  same(page.contentOffset.y, 658 + 3345 - 2908 + 32 - kLimit, @"the page moves up");
  same(list.contentInset.bottom, 658 + 484 - page.contentOffset.y - kKeyboardTop, @"the keyboard covers only this much of the list");
  same(list.verticalScrollIndicatorInsets.bottom, list.contentInset.bottom, @"the scroll indicator ends there as well");

  // The next field in the same list.
  const CGFloat lifted = page.contentOffset.y;
  UIView *next = field_in(list, 3345 + 62);
  [next becomeFirstResponder];
  [reveal updateInView:root keyboardHeight:kKeyboard resizes:NO];
  shows(next, @[list, page], @"the next field");
  expect(page.contentOffset.y >= lifted - 0.5, @"the page does not go back for the next field");
  const CGFloat list_now = list.contentOffset.y, page_now = page.contentOffset.y;
  [reveal updateInView:root keyboardHeight:kKeyboard resizes:NO];
  open();
  same(list.contentOffset.y, list_now, @"nothing new, so the list stays");
  same(page.contentOffset.y, page_now, @"nothing new, so the page stays");
  close();
  same(list.contentOffset.y, 2908, @"the list goes back");
  same(page.contentOffset.y, 0, @"the page goes back");
  same(list.contentInset.bottom, 0, @"the list ends as before");
  same(page.contentInset.bottom, 0, @"the page ends as before");
  same(list.verticalScrollIndicatorInsets.bottom, 0, @"the scroll indicator ends as before");

  // A field further down in such a list, which nobody has scrolled to yet.
  begin();
  page = scroll_in(root, root.bounds, 3000);
  list = scroll_in(page, CGRectMake(36, 658, 330, 484), 15000);
  row = field_in(list, 5000);
  [row becomeFirstResponder];
  open();
  shows(row, @[list, page], @"a field out of sight in a list below the keyboard");

  // The keyboard covers the end of a list. It scrolls itself, and the page stays.
  begin();
  page = scroll_in(root, root.bounds, 3000);
  list = scroll_in(page, CGRectMake(36, 200, 330, 400), 15000);
  row = field_in(list, 360);
  [row becomeFirstResponder];
  open();
  shows(row, @[list, page], @"a list behind the keyboard");
  same(page.contentOffset.y, 0, @"the page has no need to move");
  same(list.contentOffset.y, 200 + 360 + 32 - kLimit, @"the list moves as little as it takes");
  same(list.contentInset.bottom, 600 - kKeyboardTop, @"the part behind the keyboard");

  // The last row at the end of its content: only the added room lets it scroll that far. The app's own room stays.
  for (const CGFloat own : {0.0, 40.0, 400.0}) {
    begin();
    list = scroll_in(root, root.bounds, 1500);
    list.contentInset = UIEdgeInsetsMake(0, 0, own, 0);
    list.contentOffset = CGPointMake(0, 1500 + own - kHeight);
    row = field_in(list, 1500 - 32);
    [row becomeFirstResponder];
    open();
    shows(row, @[list], [NSString stringWithFormat:@"the last row with %g points below it", own]);
    same(list.contentInset.bottom, std::max(own, kHeight - kLimit), @"the room below the last row");
    close();
    same(list.contentInset.bottom, own, @"the app's own room");
    same(list.contentOffset.y, 1500 + own - kHeight, @"the end of the list");
  }

  // The end of a list in a page: the list gives what it can, and the page the rest. The room the list has scrolled into stays.
  begin();
  page = scroll_in(root, root.bounds, 3000);
  list = scroll_in(page, CGRectMake(36, 500, 330, 300), 1000);
  list.contentOffset = CGPointMake(0, 700);
  row = field_in(list, 1000 - 32);
  [row becomeFirstResponder];
  open();
  shows(row, @[list, page], @"the end of a list in a page");
  close();
  same(list.contentOffset.y, 700, @"the end of the list in the page");
  same(page.contentOffset.y, 0, @"the page around it");

  // Where people have scrolled to while the keyboard was open, they stay.
  begin();
  list = scroll_in(root, root.bounds, 15000);
  row = field_in(list, 700);
  [row becomeFirstResponder];
  open();
  list.contentOffset = CGPointMake(0, 4000);
  close();
  same(list.contentOffset.y, 4000, @"where people have scrolled to");
  same(list.contentInset.bottom, 0, @"the end after that");

  // A field that is in sight moves nothing, and neither does a surface that ends above the keyboard.
  list.contentOffset = CGPointZero;
  UIView *high = field_in(list, 100);
  [high becomeFirstResponder];
  open();
  same(list.contentOffset.y, 0, @"a field in sight");
  [reveal reset];
  same(list.contentInset.bottom, 0, @"after a reset");
  [row becomeFirstResponder];
  [reveal revealInView:root keyboardHeight:kKeyboard resizes:YES duration:0.0];
  same(list.contentInset.bottom, 0, @"a surface that ends above the keyboard");
  begin();
  [root removeFromSuperview];

  // While a press on a native control holds the layout, notices of the keyboard wait. Those after them do not overtake them.
  UIView *surface = [[UIView alloc] initWithFrame:window.bounds];
  [window addSubview:surface];
  NvProbeKeyboardHost *host = [[NvProbeKeyboardHost alloc] init];
  NvAppleKeyboardObserver *observer = [[NvAppleKeyboardObserver alloc] initWithView:surface host:(NvAppleComponentHost *)host];
  const CGRect screen = window.screen.bounds;
  const auto notice = [&](NSNotificationName name, CGFloat height) {
    const CGRect end = CGRectMake(0, CGRectGetMaxY(screen) - height, CGRectGetWidth(screen), kKeyboard);
    [NSNotificationCenter.defaultCenter postNotificationName:name object:nil userInfo:@{UIKeyboardFrameEndUserInfoKey : @(end)}];
  };
  host.isLayoutHeld = YES;
  notice(UIKeyboardWillShowNotification, kKeyboard);
  expect(host.heights.count == 0, @"a notice while the layout is held");
  host.isLayoutHeld = NO;
  notice(UIKeyboardWillHideNotification, 0);
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
  expect([host.heights isEqualToArray:@[@(kKeyboard), @0]], @"the order of the notices");
  notice(UIKeyboardWillShowNotification, kKeyboard);
  expect(host.heights.lastObject.doubleValue == kKeyboard, @"a notice comes at once again");
  notice(UIKeyboardWillHideNotification, 0);
  [observer invalidate];
  [surface removeFromSuperview];
  return outFailReason.empty();
}

}  // namespace nv::ios::e2e

#endif
