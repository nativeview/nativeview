#import "probe_press_focus.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import "nv_host_modules.generated.h"

#if defined(NV_MOD_TEXT_INPUT) && NV_MOD_TEXT_INPUT

#import "../RCTNvComponentView.h"
#import <UIKit/UIGestureRecognizerSubclass.h>
#import <nv/apple/component_host.h>
#import <nv/text_input/apple/plugin.h>

#include <nv/host/testing/press_focus_scene.hpp>

/// A finger where the probe says it is.
@interface NvProbeTouch : UITouch
@property (nonatomic, weak) UIView *nvView;
@property (nonatomic) CGPoint nvPoint;  // in the window
@property (nonatomic) NSTimeInterval nvTime;
@end

@implementation NvProbeTouch
- (UIView *)view { return self.nvView; }
- (UITouchType)type { return UITouchTypeDirect; }
- (NSTimeInterval)timestamp { return self.nvTime; }
- (CGFloat)force { return 0.0; }
- (CGFloat)maximumPossibleForce { return 0.0; }
- (CGPoint)locationInView:(UIView *)view {
  return view != nil ? [view convertPoint:self.nvPoint fromView:nil] : self.nvPoint;
}
@end

namespace nv::ios::e2e {
namespace {

using nv::host::testing::PressFocusScene;
using nv::host::testing::RecordedEvent;
using nv::host::testing::ScriptedApp;

/// One form in a window. Fingers go through the recognizer of the surface, as UIKit sends them.
struct Form {
  /// UIKit does not start to edit a field that is read only.
  static constexpr bool kFocusesReadOnly = false;
  ScriptedApp app;
  RCTNvComponentView *view;
  UIGestureRecognizer *recognizer = nil;
  NSTimeInterval now = 1000.0;

  explicit Form(UIWindow *window) {
    view = [[RCTNvComponentView alloc]
        initWithFrame:CGRectMake(0, 80, PressFocusScene::kWidth, PressFocusScene::kHeight)];
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    [window addSubview:view];
    PressFocusScene::build(app.w);
    [view attachNvInterface:&ScriptedApp::get_interface surfaceId:71u];
    [view renderNvFrame];
    [view layoutIfNeeded];
    Class type = NSClassFromString(@"NvAppleTopLayerPressRecognizer");
    for (UIGestureRecognizer *r in view.gestureRecognizers) if ([r isKindOfClass:type]) recognizer = r;
  }
  ~Form() {
    [view endEditing:YES];
    [view teardownNvSession];
    [view removeFromSuperview];
  }

  [[nodiscard]] UIView *native(uint32_t node) const { return [view nativeViewForNodeId:node]; }
  [[nodiscard]] uint32_t focused() const {
    for (uint32_t node = PressFocusScene::kField; node <= PressFocusScene::kEmpty; ++node) if (native(node).isFirstResponder) return node;
    return 0u;
  }
  [[nodiscard]] bool is_editing(uint32_t node) const {
    return [native(node) isKindOfClass:[UITextField class]] && ((UITextField *)native(node)).isEditing;
  }
  void focus(uint32_t node) {
    [view endEditing:YES];
    [native(node) becomeFirstResponder];
  }

  [[nodiscard]] NvProbeTouch *finger(float x, float y) {
    NvProbeTouch *touch = [[NvProbeTouch alloc] init];
    touch.nvPoint = [view convertPoint:CGPointMake(x, y) toView:nil];
    touch.nvView = [view hitTest:CGPointMake(x, y) withEvent:nil];
    touch.nvTime = now;
    return touch;
  }
  void down(NvProbeTouch *touch) { [recognizer touchesBegan:[NSSet setWithObject:touch] withEvent:[[UIEvent alloc] init]]; }
  void move(NvProbeTouch *touch, float dx, float dy) {
    touch.nvPoint = CGPointMake(touch.nvPoint.x + dx, touch.nvPoint.y + dy);
    touch.nvTime += 0.016;
    [recognizer touchesMoved:[NSSet setWithObject:touch] withEvent:[[UIEvent alloc] init]];
  }
  void lift(NvProbeTouch *touch, NSTimeInterval after = 0.06) {
    touch.nvTime += after;
    now = touch.nvTime + 1.0;
    [recognizer touchesEnded:[NSSet setWithObject:touch] withEvent:[[UIEvent alloc] init]];
    // UIKit starts to edit the field a finger has tapped, at the end of the tap.
    UIView *hit = touch.nvView;
    if ([hit isKindOfClass:[UITextField class]] && !hit.isFirstResponder) [hit becomeFirstResponder];
  }
  void press(float x, float y) {
    NvProbeTouch *touch = finger(x, y);
    down(touch);
    lift(touch);
    [recognizer reset];
  }
  void press(uint32_t node) { press(PressFocusScene::box(node).mid_x(), PressFocusScene::box(node).mid_y()); }
};

}  // namespace

bool run_press_focus_probe(UIWindow *window, std::string &outFailReason) {
  const auto expect = [&](bool is_true, const std::string &what) {
    if (!is_true && outFailReason.empty()) outFailReason = "press focus: " + what;
  };
  constexpr uint32_t kField = PressFocusScene::kField;
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  @autoreleasepool {
    Form form(window);
    expect(form.recognizer != nil, "the surface has no recognizer");
    if (form.recognizer == nil) return false;
    PressFocusScene::check(form.app, form, expect);

    // What is no press: a drag, a finger that rests, a second finger, and a touch that something else takes.
    form.focus(kField);
    NvProbeTouch *a = form.finger(empty.mid_x(), empty.mid_y());
    form.down(a);
    form.move(a, 0.0f, -40.0f);
    form.lift(a);
    expect(form.is_editing(kField), "a drag ends the edit");
    [form.recognizer reset];
    a = form.finger(empty.mid_x(), empty.mid_y());
    form.down(a);
    form.lift(a, 0.9);
    expect(form.is_editing(kField), "a finger that rests ends the edit");
    [form.recognizer reset];
    a = form.finger(empty.x + 20.0f, empty.mid_y());
    NvProbeTouch *b = form.finger(empty.x + 120.0f, empty.mid_y());
    form.down(a);
    form.down(b);
    form.lift(a);
    form.lift(b);
    expect(form.is_editing(kField), "two fingers end the edit");
    [form.recognizer reset];
    a = form.finger(empty.mid_x(), empty.mid_y());
    form.down(a);
    [form.recognizer reset];  // a list scrolls with it
    expect(form.is_editing(kField), "a touch that a list takes ends the edit");
    form.press(PressFocusScene::kEmpty);
    expect(form.focused() == 0u, "a press after all of that does not end the edit");

    // The button moves away when the field loses the focus, as under a keyboard that goes. The press still belongs to it.
    form.app.on_event = [](ScriptedApp &app, const RecordedEvent &e) {
      if (e.ev.table != NV_TABLE_INTERACTION || e.ev.event != NV_INTERACTION_EVENT_BLUR || e.ev.node != kField) return;
      (void)app.w.set(PressFocusScene::kButton, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(400.0f));
    };
    form.focus(kField);
    form.app.events.clear();
    form.press(PressFocusScene::kButton);
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    expect(form.app.count(NV_INTERACTION_EVENT_PRESS, PressFocusScene::kButton) == 1u, "a button that moves away loses the press");
    expect(std::fabs(CGRectGetMinY(form.native(PressFocusScene::kButton).frame) - 400.0) < 0.5, "the frame of the blur is lost");
  }

  // The app takes the field away when it loses the focus.
  @autoreleasepool {
    Form form(window);
    form.app.on_event = [](ScriptedApp &app, const RecordedEvent &e) {
      if (e.ev.table != NV_TABLE_INTERACTION || e.ev.event != NV_INTERACTION_EVENT_BLUR || e.ev.node != kField) return;
      app.w.set_children(PressFocusScene::kRoot, std::vector<uint32_t>{PressFocusScene::kOther, PressFocusScene::kEmpty});
      for (const uint32_t gone : {kField, PressFocusScene::kButtonLabel, PressFocusScene::kButton, PressFocusScene::kKeeperLabel,
                                  PressFocusScene::kKeeper, PressFocusScene::kDisabled, PressFocusScene::kReadOnly}) {
        app.w.remove(gone);
      }
    };
    form.focus(kField);
    form.press(PressFocusScene::kEmpty);
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    expect(form.native(kField) == nil && form.focused() == 0u, "a field that goes away with its focus");
    expect(form.app.count(NV_INTERACTION_EVENT_BLUR, kField) == 1u, "a field that goes away tells of its blur once");
    form.focus(PressFocusScene::kOther);
    form.press(PressFocusScene::kEmpty);
    expect(form.focused() == 0u, "the next edit after a field that went away");
  }

  // The app opens a field in answer to the press: a cell of a table becomes its editor. The keyboard stays on the screen.
  @autoreleasepool {
    Form form(window);
    __block uint32_t hides = 0u;
    id observer = [NSNotificationCenter.defaultCenter addObserverForName:UIKeyboardWillHideNotification
                                                                  object:nil
                                                                   queue:nil
                                                              usingBlock:^(NSNotification *) { ++hides; }];
    form.app.on_event = [](ScriptedApp &app, const RecordedEvent &e) {
      if (e.ev.table != NV_TABLE_INTERACTION || e.ev.event != NV_INTERACTION_EVENT_PRESS || e.ev.node != PressFocusScene::kButton) return;
      (void)app.w.set(PressFocusScene::kOther, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_AUTOFOCUS, 1u);
    };
    form.focus(kField);
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.5]];
    hides = 0u;
    form.app.events.clear();
    form.press(PressFocusScene::kButton);
    expect(hides == 0u, "the keyboard goes down on its way to the next field");
    expect(form.is_editing(PressFocusScene::kOther) && !form.is_editing(kField), "the field that the app opens has the focus");
    expect(form.app.count(NV_INTERACTION_EVENT_BLUR, kField) == 1u && form.app.count(NV_INTERACTION_EVENT_FOCUS, PressFocusScene::kButton) == 1u &&
               form.app.count(NV_INTERACTION_EVENT_BLUR, PressFocusScene::kButton) == 1u &&
               form.app.count(NV_INTERACTION_EVENT_FOCUS, PressFocusScene::kOther) == 1u,
           "each move of the focus is told once");
    form.press(PressFocusScene::kEmpty);
    expect(form.focused() == 0u && hides == 1u, "a press on an empty place lets the keyboard go");
    form.focus(kField);
    form.app.on_event = nullptr;
    form.press(PressFocusScene::kButton);
    expect(form.focused() == PressFocusScene::kButton, "a button that opens no field keeps the focus");
    for (UIView *sub in window.subviews) expect(![sub conformsToProtocol:@protocol(UIKeyInput)], "something still holds the keyboard");
    [NSNotificationCenter.defaultCenter removeObserver:observer];
  }
  return outFailReason.empty();
}

}  // namespace nv::ios::e2e

#else

namespace nv::ios::e2e {
bool run_press_focus_probe(UIWindow *, std::string &) { return true; }
}  // namespace nv::ios::e2e

#endif

#endif
