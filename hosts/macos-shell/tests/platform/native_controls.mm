#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>

#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>
#import <nv/button/apple/plugin.h>
#import <nv/checkbox/apple/plugin.h>
#import <nv/color_picker/apple/plugin.h>
#import <nv/date_picker/apple/plugin.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
#import <nv/macos_shell/testing/views.hpp>
#import <nv/progress/apple/plugin.h>
#import <nv/segmented_control/apple/plugin.h>
#import <nv/select/apple/plugin.h>
#import <nv/slider/apple/plugin.h>
#import <nv/stepper/apple/plugin.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>
#import <nv/time_picker/apple/plugin.h>
#import <nv/toggle/apple/plugin.h>

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <string_view>
#include <utility>

#define CHECK(expr)                                                                  \
  do {                                                                               \
    if (!(expr)) {                                                                   \
      std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
      std::abort();                                                                  \
    }                                                                                \
  } while (false)

using macos_test::find_view;
using macos_test::label_views;
using macos_test::tagged_view;
using macos_test::text_view_string;

namespace {

void pump_runloop(NSTimeInterval secs) {
  NSDate *until = [NSDate dateWithTimeIntervalSinceNow:secs];
  while ([until timeIntervalSinceNow] > 0.0) {
    [[NSRunLoop mainRunLoop] runMode:NSDefaultRunLoopMode
                          beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
}

/// The control of class `cls` that draws the node with `test_id`. Every control of this card has a
/// styled twin beside it, and the cards above it have switches and sliders of their own: a host with
/// a native control draws those with the same AppKit classes.
template <class Control>
Control *control(NSView *root, std::string_view test_id, Class cls) {
  return (Control *)find_view(tagged_view(root, test_id), [cls](NSView *v) { return [v isKindOfClass:cls]; });
}

NSString *find_status_text(NSView *root) {
  NSView *label = find_view(tagged_view(root, "ks-native-controls-status"),
                            [](NSView *v) { return text_view_string(v).length > 0u; });
  return text_view_string(label);
}

NSView *find_native_controls_card(NSView *root) { return tagged_view(root, "ks-native-controls-card"); }

/// The card's native controls.
struct Controls {
  explicit Controls(NSView *root)
      : push(control<NSButton>(root, "ks-native-button", [NSButton class])),
        toggle(control<NSSwitch>(root, "ks-native-switch", [NSSwitch class])),
        checkbox(control<NSButton>(root, "ks-native-checkbox", [NSButton class])),
        slider(control<NSSlider>(root, "ks-native-slider", [NSSlider class])),
        determinate(control<NSProgressIndicator>(root, "ks-native-progress", [NSProgressIndicator class])),
        indeterminate(
            control<NSProgressIndicator>(root, "ks-native-progress-indeterminate", [NSProgressIndicator class])),
        select(control<NSPopUpButton>(root, "ks-native-select", [NSPopUpButton class])),
        date(control<NSDatePicker>(root, "ks-native-date-picker", [NSDatePicker class])),
        segmented(control<NSSegmentedControl>(root, "ks-native-segmented", [NSSegmentedControl class])),
        color(control<NSColorWell>(root, "ks-native-color-picker", [NSColorWell class])),
        time(control<NSDatePicker>(root, "ks-native-time-picker", [NSDatePicker class])),
        stepper(control<NSStepper>(root, "ks-native-stepper", [NSStepper class])) {}

  NSButton *push;
  NSSwitch *toggle;
  NSButton *checkbox;
  NSSlider *slider;
  NSProgressIndicator *determinate;
  NSProgressIndicator *indeterminate;
  NSPopUpButton *select;
  NSDatePicker *date;
  NSSegmentedControl *segmented;
  NSColorWell *color;
  NSDatePicker *time;
  NSStepper *stepper;
};

void save_view_png(NSView *view, NSString *path) {
  [view layoutSubtreeIfNeeded];
  NSBitmapImageRep *rep = [view bitmapImageRepForCachingDisplayInRect:view.bounds];
  CHECK(rep != nil);
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
  CHECK(png != nil && [png writeToFile:path atomically:YES]);
}

void log_native_fitting_sizes() {
  NSSwitch *sw = [[NSSwitch alloc] initWithFrame:NSZeroRect];
  NSButton *cb = [NSButton checkboxWithTitle:@"" target:nil action:nil];
  NSButton *btn = [NSButton buttonWithTitle:@"Native Action (0)" target:nil action:nil];
  NSSlider *sl = [NSSlider sliderWithValue:40 minValue:0 maxValue:100 target:nil action:nil];
  NSProgressIndicator *pi = [[NSProgressIndicator alloc] initWithFrame:NSZeroRect];
  pi.style = NSProgressIndicatorStyleBar;
  NSPopUpButton *pop = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
  [pop addItemWithTitle:@"Choose target platform"];
  NSDatePicker *dp = [[NSDatePicker alloc] initWithFrame:NSZeroRect];
  dp.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
  dp.datePickerElements = NSDatePickerElementFlagYearMonthDay;
  NSSegmentedControl *seg = [NSSegmentedControl segmentedControlWithLabels:@[@"Day", @"Week", @"Month", @"Year (disabled)"]
                                                              trackingMode:NSSegmentSwitchTrackingSelectOne
                                                                    target:nil
                                                                    action:nil];
  NSColorWell *well = [[NSColorWell alloc] initWithFrame:NSZeroRect];
  NSDatePicker *tp = [[NSDatePicker alloc] initWithFrame:NSZeroRect];
  tp.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
  tp.datePickerElements = NSDatePickerElementFlagHourMinute;
  NSStepper *st = [[NSStepper alloc] initWithFrame:NSZeroRect];

  auto tpComp = nv::time_picker::apple::make_time_picker_view_component();
  auto stComp = nv::stepper::apple::make_stepper_view_component();
  CHECK(tpComp->has_leaf_measurer());
  CHECK(stComp->has_leaf_measurer());
  NvLeafMeasureInput leafIn{};
  leafIn.known_width = NAN;
  leafIn.known_height = NAN;
  leafIn.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  leafIn.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  float lw = 0.0f, lh = 0.0f;
  CHECK(tpComp->measure_leaf(leafIn, lw, lh) && lw > 0.0f && lh > 0.0f);
  CHECK(std::fabs(lh - static_cast<float>(std::ceil(tp.fittingSize.height))) < 0.5f);
  CHECK(stComp->measure_leaf(leafIn, lw, lh) && lw > 0.0f && lh > 0.0f);
  leafIn.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  CHECK(!tpComp->measure_leaf(leafIn, lw, lh));
  CHECK(!stComp->measure_leaf(leafIn, lw, lh));

  std::printf("AppKit fittingSize reference (macOS runtime):\n");
  std::printf("  NSSwitch(regular): %.1fx%.1f\n", sw.fittingSize.width, sw.fittingSize.height);
  sw.controlSize = NSControlSizeSmall;
  std::printf("  NSSwitch(small):   %.1fx%.1f\n", sw.fittingSize.width, sw.fittingSize.height);
  std::printf("  NSButton(check):   %.1fx%.1f\n", cb.fittingSize.width, cb.fittingSize.height);
  std::printf("  NSButton(push):    %.1fx%.1f\n", btn.fittingSize.width, btn.fittingSize.height);
  std::printf("  NSSlider:          %.1fx%.1f\n", sl.fittingSize.width, sl.fittingSize.height);
  std::printf("  NSProgressBar:     %.1fx%.1f\n", pi.fittingSize.width, pi.fittingSize.height);
  std::printf("  NSPopUpButton:     %.1fx%.1f\n", pop.fittingSize.width, pop.fittingSize.height);
  std::printf("  NSDatePicker:      %.1fx%.1f\n", dp.fittingSize.width, dp.fittingSize.height);
  std::printf("  NSDatePicker(time):%.1fx%.1f\n", tp.fittingSize.width, tp.fittingSize.height);
  std::printf("  NSStepper:         %.1fx%.1f\n", st.fittingSize.width, st.fittingSize.height);
  std::printf("  NSSegmentedControl:%.1fx%.1f\n", seg.fittingSize.width, seg.fittingSize.height);
  std::printf("  NSColorWell:       %.1fx%.1f\n", well.fittingSize.width, well.fittingSize.height);
}

void run_live_kitchen_sink_native_controls_qa(const char *dylib_path) {
  log_native_fitting_sizes();

  NSWindow *window = [[NSWindow alloc]
      initWithContentRect:NSMakeRect(0, 0, 1280, 2500)
                styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskResizable)
                  backing:NSBackingStoreBuffered
                    defer:NO];
  window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];

  RCTNvMacComponentView *root =
      [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 1280, 2500)];
  [root registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
  [root registerTablePlugin:nv::image::apple::make_image_view_component()];
  [root registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  [root registerTablePlugin:nv::button::apple::make_button_view_component()];
  [root registerTablePlugin:nv::toggle::apple::make_toggle_view_component()];
  [root registerTablePlugin:nv::progress::apple::make_progress_view_component()];
  [root registerTablePlugin:nv::checkbox::apple::make_checkbox_view_component()];
  [root registerTablePlugin:nv::slider::apple::make_slider_view_component()];
  [root registerTablePlugin:nv::select::apple::make_select_view_component()];
  [root registerTablePlugin:nv::date_picker::apple::make_date_picker_view_component()];
  [root registerTablePlugin:nv::time_picker::apple::make_time_picker_view_component()];
  [root registerTablePlugin:nv::stepper::apple::make_stepper_view_component()];
  [root registerTablePlugin:nv::segmented_control::apple::make_segmented_control_view_component()];
  [root registerTablePlugin:nv::color_picker::apple::make_color_picker_view_component()];

  window.contentView = root;

  NSError *err = nil;
  CHECK([root loadNvDylibAtPath:@(dylib_path) surfaceId:1u error:&err]);
  for (int i = 0; i < 200 && root.nvNodeCount <= 10u; ++i) {
    pump_runloop(0.01);
  }
  CHECK(root.nvNodeCount > 10u);

  // Navigate directly to Kitchen Sink's Forms section via launch props.
  CHECK([root applyPropsDictionary:@{@"section" : @"forms"}]);
  NSString *initialStatus = nil;
  for (int i = 0; i < 200 && initialStatus == nil; ++i) {
    pump_runloop(0.01);
    initialStatus = find_status_text(root);
  }
  CHECK(initialStatus != nil);
  std::printf("Initial Kitchen Sink status: %s\n", initialStatus.UTF8String);

  [root layoutSubtreeIfNeeded];

  // All 11 native controls are mounted as real AppKit controls with a layout frame.
  std::printf("Mounted AppKit native controls in Kitchen Sink Forms:\n");
  const Controls mounted(root);
  const std::pair<const char *, NSView *> named[] = {
      {"NativeButton", mounted.push},
      {"NativeSwitch", mounted.toggle},
      {"NativeCheckbox", mounted.checkbox},
      {"NativeSlider", mounted.slider},
      {"NativeProgress(det)", mounted.determinate},
      {"NativeProgress(indet)", mounted.indeterminate},
      {"NativeSelect", mounted.select},
      {"NativeDatePicker", mounted.date},
      {"NativeSegmentedControl", mounted.segmented},
      {"NativeColorPicker", mounted.color},
      {"NativeTimePicker", mounted.time},
      {"NativeStepper", mounted.stepper},
  };
  for (const auto &[name, v] : named) {
    const NSRect f = v != nil ? v.frame : NSZeroRect;
    std::printf("  %-24s: class=%s frame=(%.1f, %.1f, %.1f x %.1f) hidden=%d\n", name,
                v != nil ? NSStringFromClass([v class]).UTF8String : "none", f.origin.x, f.origin.y,
                f.size.width, f.size.height, v.hidden ? 1 : 0);
    CHECK(v != nil && f.size.width > 0.0 && f.size.height > 0.0);
  }
  CHECK(mounted.checkbox.allowsMixedState);
  CHECK(!mounted.determinate.indeterminate && mounted.indeterminate.indeterminate);
  CHECK((mounted.date.datePickerElements & NSDatePickerElementFlagYearMonthDay) != 0);
  CHECK((mounted.time.datePickerElements & NSDatePickerElementFlagHourMinute) != 0);
  {
    NSDatePicker *tpRef = [[NSDatePicker alloc] initWithFrame:NSZeroRect];
    tpRef.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
    tpRef.datePickerElements = NSDatePickerElementFlagHourMinute;
    CHECK(std::fabs(mounted.time.frame.size.height - std::ceil(tpRef.fittingSize.height)) < 0.5f);
  }

  // Capture Dark Aqua PNG of the card + full view if NV_KS_QA_DIR is set.
  const char *qa_dir = std::getenv("NV_KS_QA_DIR");
  if (qa_dir != nullptr && *qa_dir != '\0') {
    NSString *dir = @(qa_dir);
    save_view_png(find_native_controls_card(root), [dir stringByAppendingPathComponent:@"macos-native-controls-dark.png"]);

    // Switch Kitchen Sink to Light theme via its "Theme: Auto" button + Aqua window appearance.
    auto click_theme_toggle = [&]() {
      NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:root];
      for (NSView *tf in label_views(root)) {
        if ([text_view_string(tf) hasPrefix:@"Theme:"]) {
          for (NSView *v = tf.superview; v != nil && v != root; v = v.superview) {
            const uint32_t nid = [host nodeIdForNativeView:v];
            if (nid != 0u) {
              nv::apple::dispatch_control_press(host, nid, YES, CGPointZero);
              pump_runloop(0.05);
              return;
            }
          }
        }
      }
    };
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    click_theme_toggle();  // Auto -> Light
    [root layoutSubtreeIfNeeded];
    save_view_png(find_native_controls_card(root),
                  [dir stringByAppendingPathComponent:@"macos-native-controls-light.png"]);
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    click_theme_toggle();  // Light -> Dark
    [root layoutSubtreeIfNeeded];
  }

  // Re-acquire controls after any prop refresh and verify REAL AppKit actions mutate Rust state!
  const Controls live(root);

  // 1. NativeButton action
  [live.push performClick:nil];
  pump_runloop(0.05);
  NSString *st = find_status_text(root);
  std::printf("After NativeButton click: %s\n", st.UTF8String);
  CHECK([st containsString:@"presses=1"]);
  CHECK([live.push.title isEqualToString:@"Native Action (1)"]);

  // 2. NativeSwitch action
  [live.toggle performClick:nil];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSwitch click: %s\n", st.UTF8String);
  CHECK([st containsString:@"switch=off"]);
  CHECK(live.toggle.state == NSControlStateValueOff);

  // 3. NativeCheckbox action (Indeterminate -> Checked -> Unchecked)
  CHECK(live.checkbox.state == NSControlStateValueMixed);
  [live.checkbox performClick:nil];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeCheckbox click 1: %s\n", st.UTF8String);
  CHECK([st containsString:@"checkbox=checked"]);
  CHECK(live.checkbox.state == NSControlStateValueOn);

  [live.checkbox performClick:nil];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeCheckbox click 2: %s\n", st.UTF8String);
  CHECK([st containsString:@"checkbox=unchecked"]);
  CHECK(live.checkbox.state == NSControlStateValueOff);

  // 4 & 5. NativeSlider action -> updates Slider + NativeProgress(det)
  live.slider.doubleValue = 75.0;
  [live.slider sendAction:live.slider.action to:live.slider.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSlider 75: %s\n", st.UTF8String);
  CHECK([st containsString:@"slider=75 commits=1 progress=75%"]);
  CHECK(std::fabs(live.determinate.doubleValue - 0.75) < 0.02);

  // 6. NativeSelect action -> pick index 1 ("Linux (GTK4 / Qt 6)")
  [live.select selectItemAtIndex:1];
  [live.select sendAction:live.select.action to:live.select.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSelect linux: %s\n", st.UTF8String);
  CHECK([st containsString:@"select=linux"]);
  CHECK(live.select.indexOfSelectedItem == 1);
  CHECK([live.select.title isEqualToString:@"Linux (GTK4 / Qt 6)"]);

  // 7. NativeDatePicker action -> pick 2026-07-04
  NSCalendar *utc = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
  utc.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  NSDateComponents *dc = [[NSDateComponents alloc] init];
  dc.calendar = utc;
  dc.timeZone = utc.timeZone;
  dc.era = 1;
  dc.year = 2026;
  dc.month = 7;
  dc.day = 4;
  dc.hour = 12;
  live.date.dateValue = [utc dateFromComponents:dc];
  [live.date sendAction:live.date.action to:live.date.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeDatePicker 2026-07-04: %s\n", st.UTF8String);
  CHECK([st containsString:@"date=2026-07-04"]);

  // 8. NativeSegmentedControl action -> verify 4 segments (4th disabled), pick index 2 ("Month")
  CHECK(live.segmented.segmentCount == 4);
  CHECK(live.segmented.selectedSegment == 0);
  CHECK(![live.segmented isEnabledForSegment:3]);
  live.segmented.selectedSegment = 2;
  [live.segmented sendAction:live.segmented.action to:live.segmented.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSegmentedControl Month: %s\n", st.UTF8String);
  CHECK([st containsString:@"segment=month"]);
  CHECK(live.segmented.selectedSegment == 2);

  // 9. NativeColorPicker action -> verify initial Theme::LIGHT accent (#294dc2), then pick Emerald (#10b981)
  NSColor *initColor = [live.color.color colorUsingColorSpace:[NSColorSpace sRGBColorSpace]];
  CHECK(initColor != nil);
  CHECK(std::fabs(initColor.redComponent - (0x29 / 255.0)) < (2.0 / 255.0));
  CHECK(std::fabs(initColor.greenComponent - (0x4D / 255.0)) < (2.0 / 255.0));
  CHECK(std::fabs(initColor.blueComponent - (0xC2 / 255.0)) < (2.0 / 255.0));
  live.color.color = [NSColor colorWithSRGBRed:(16.0 / 255.0)
                                        green:(185.0 / 255.0)
                                         blue:(129.0 / 255.0)
                                        alpha:1.0];
  [live.color sendAction:live.color.action to:live.color.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeColorPicker #10b981: %s\n", st.UTF8String);
  CHECK([st containsString:@"color=#10b981"]);
  CHECK([st containsString:@"color_commits=1"]);

  // 10. NativeTimePicker action -> set 14:45 UTC (anchored to 2000-01-01 to stay inside minDate..maxDate)
  NSDateComponents *tc = [[NSDateComponents alloc] init];
  tc.calendar = utc;
  tc.timeZone = utc.timeZone;
  tc.era = 1;
  tc.year = 2000;
  tc.month = 1;
  tc.day = 1;
  tc.hour = 14;
  tc.minute = 45;
  tc.second = 0;
  live.time.dateValue = [utc dateFromComponents:tc];
  [live.time sendAction:live.time.action to:live.time.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeTimePicker 14:45: %s\n", st.UTF8String);
  CHECK([st containsString:@"time=14:45"]);

  // 11. NativeStepper action -> virtual delta +1 (3 -> 4) then -1 (4 -> 3)
  live.stepper.doubleValue = 1.0;
  [live.stepper sendAction:live.stepper.action to:live.stepper.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeStepper +1: %s\n", st.UTF8String);
  CHECK([st containsString:@"stepper=4 stepper_commits=1"]);

  live.stepper.doubleValue = -1.0;
  [live.stepper sendAction:live.stepper.action to:live.stepper.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeStepper -1: %s\n", st.UTF8String);
  CHECK([st containsString:@"stepper=3 stepper_commits=2"]);

  if (qa_dir != nullptr && *qa_dir != '\0') {
    save_view_png(find_native_controls_card(root),
                  [@(qa_dir) stringByAppendingPathComponent:@"macos-native-controls-interacted-dark.png"]);
  }

  window.contentView = nil;
}

}  // namespace

int main(void) {
  @autoreleasepool {
    [NSApplication sharedApplication];
    const char *dylib = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
    if (dylib == nullptr || *dylib == '\0') {
      std::printf("SKIP: NV_TEST_KITCHEN_SINK_DYLIB unset\n");
      return 0;
    }
    run_live_kitchen_sink_native_controls_qa(dylib);
    std::printf("nv_macos_native_controls_test: PASS\n");
  }
  return 0;
}
