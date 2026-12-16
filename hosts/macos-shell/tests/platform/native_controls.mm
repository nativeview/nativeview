#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>

#import <nv/apple/component_host.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <nv/button/apple/plugin.h>
#import <nv/checkbox/apple/plugin.h>
#import <nv/color_picker/apple/plugin.h>
#import <nv/date_picker/apple/plugin.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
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
#include <cstring>

#define CHECK(expr)                                                                  \
  do {                                                                               \
    if (!(expr)) {                                                                   \
      std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
      std::abort();                                                                  \
    }                                                                                \
  } while (false)

namespace {

void pump_runloop(NSTimeInterval secs) {
  NSDate *until = [NSDate dateWithTimeIntervalSinceNow:secs];
  while ([until timeIntervalSinceNow] > 0.0) {
    [[NSRunLoop mainRunLoop] runMode:NSDefaultRunLoopMode
                          beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
}

void collect_views(NSView *root, Class cls, NSMutableArray *out) {
  if (root == nil) return;
  if ([root isKindOfClass:cls]) [out addObject:root];
  for (NSView *sub in root.subviews) {
    collect_views(sub, cls, out);
  }
}

NSArray *views_of_class(NSView *root, Class cls) {
  NSMutableArray *out = [NSMutableArray array];
  collect_views(root, cls, out);
  return out;
}

NSString *text_of_view(NSView *v) {
  if ([v isKindOfClass:[NvAppleStaticTextView class]]) return ((NvAppleStaticTextView *)v).stringValue;
  if ([v isKindOfClass:[NSTextField class]]) return ((NSTextField *)v).stringValue;
  return nil;
}

NSArray<NSView *> *all_label_views(NSView *root) {
  NSMutableArray<NSView *> *out = [NSMutableArray array];
  [out addObjectsFromArray:views_of_class(root, [NvAppleStaticTextView class])];
  [out addObjectsFromArray:views_of_class(root, [NSTextField class])];
  return out;
}

NSString *find_status_text(NSView *root) {
  for (NSView *tf in all_label_views(root)) {
    NSString *s = text_of_view(tf);
    if (s != nil && [s containsString:@"presses="] && [s containsString:@"switch="] &&
        [s containsString:@"checkbox="] && [s containsString:@"slider="]) {
      return s;
    }
  }
  return nil;
}

NSView *find_native_controls_card(NSView *root) {
  for (NSView *tf in all_label_views(root)) {
    if ([text_of_view(tf) isEqualToString:@"Native OS Controls vs. Styled Controls"]) {
      // Walk up two levels: header row -> Card container
      NSView *p = tf.superview;
      if (p != nil && p.superview != nil) return p.superview;
      return p;
    }
  }
  return nil;
}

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

  // Locate all 11 real AppKit native controls mounted inside Kitchen Sink Forms -> NativeControlsCard.
  NSButton *pushBtn = nil;
  NSButton *checkbox = nil;
  for (NSButton *b in views_of_class(root, [NSButton class])) {
    if ([b isKindOfClass:[NSPopUpButton class]]) continue;
    if ([b.title containsString:@"Native Action"]) {
      pushBtn = b;
    } else if (b.allowsMixedState) {
      checkbox = b;
    }
  }
  NSArray<NSSwitch *> *switches = views_of_class(root, [NSSwitch class]);
  NSArray<NSSlider *> *sliders = views_of_class(root, [NSSlider class]);
  NSArray<NSProgressIndicator *> *progressBars = views_of_class(root, [NSProgressIndicator class]);
  NSArray<NSPopUpButton *> *popUps = views_of_class(root, [NSPopUpButton class]);
  NSArray<NSDatePicker *> *datePickers = views_of_class(root, [NSDatePicker class]);
  NSArray<NSSegmentedControl *> *segmentedControls = views_of_class(root, [NSSegmentedControl class]);
  NSArray<NSColorWell *> *colorWells = views_of_class(root, [NSColorWell class]);
  NSArray<NSStepper *> *steppers = views_of_class(root, [NSStepper class]);

  NSSwitch *sw = switches.firstObject;
  NSSlider *slider = sliders.firstObject;
  NSPopUpButton *popUp = popUps.firstObject;
  NSDatePicker *datePicker = nil;
  NSDatePicker *timePicker = nil;
  for (NSDatePicker *dp in datePickers) {
    if ((dp.datePickerElements & NSDatePickerElementFlagYearMonthDay) != 0) datePicker = dp;
    else if ((dp.datePickerElements & NSDatePickerElementFlagHourMinute) != 0) timePicker = dp;
  }
  NSSegmentedControl *segmented = segmentedControls.firstObject;
  NSColorWell *colorWell = colorWells.firstObject;
  NSStepper *stepper = steppers.firstObject;
  NSProgressIndicator *detProg = nil;
  NSProgressIndicator *indetProg = nil;
  for (NSProgressIndicator *p in progressBars) {
    if (p.indeterminate) indetProg = p;
    else detProg = p;
  }

  auto log_view = [](const char *name, NSView *v) {
    if (v == nil) {
      std::printf("  %-24s: NIL!\n", name);
    } else {
      const NSRect f = v.frame;
      std::printf("  %-24s: class=%s frame=(%.1f, %.1f, %.1f x %.1f) hidden=%d\n",
                  name, NSStringFromClass([v class]).UTF8String,
                  f.origin.x, f.origin.y, f.size.width, f.size.height, v.hidden ? 1 : 0);
    }
  };
  std::printf("Mounted AppKit native controls in Kitchen Sink Forms:\n");
  log_view("NativeButton", pushBtn);
  log_view("NativeSwitch", sw);
  log_view("NativeCheckbox", checkbox);
  log_view("NativeSlider", slider);
  log_view("NativeProgress(det)", detProg);
  log_view("NativeProgress(indet)", indetProg);
  log_view("NativeSelect", popUp);
  log_view("NativeDatePicker", datePicker);
  log_view("NativeSegmentedControl", segmented);
  log_view("NativeColorPicker", colorWell);
  log_view("NativeTimePicker", timePicker);
  log_view("NativeStepper", stepper);

  CHECK(pushBtn != nil);
  CHECK(sw != nil);
  CHECK(checkbox != nil);
  CHECK(slider != nil);
  CHECK(detProg != nil);
  CHECK(indetProg != nil);
  CHECK(popUp != nil);
  CHECK(datePicker != nil);
  CHECK(segmented != nil);
  CHECK(colorWell != nil);
  CHECK(timePicker != nil);
  CHECK(stepper != nil);

  // Verify every single one received a real non-zero layout frame!
  auto check_non_zero = [](const char *name, NSView *v) {
    const NSRect f = v.frame;
    if (!(f.size.width > 0.0 && f.size.height > 0.0)) {
      std::fprintf(stderr, "FAIL: %s has zero/degenerate frame: %.1fx%.1f\n",
                   name, f.size.width, f.size.height);
      std::abort();
    }
  };
  check_non_zero("NativeButton", pushBtn);
  check_non_zero("NativeSwitch", sw);
  check_non_zero("NativeCheckbox", checkbox);
  check_non_zero("NativeSlider", slider);
  check_non_zero("NativeProgress(det)", detProg);
  check_non_zero("NativeProgress(indet)", indetProg);
  check_non_zero("NativeSelect", popUp);
  check_non_zero("NativeDatePicker", datePicker);
  check_non_zero("NativeSegmentedControl", segmented);
  check_non_zero("NativeColorPicker", colorWell);
  check_non_zero("NativeTimePicker", timePicker);
  {
    NSDatePicker *tpRef = [[NSDatePicker alloc] initWithFrame:NSZeroRect];
    tpRef.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
    tpRef.datePickerElements = NSDatePickerElementFlagHourMinute;
    CHECK(std::fabs(timePicker.frame.size.height - std::ceil(tpRef.fittingSize.height)) < 0.5f);
  }
  check_non_zero("NativeStepper", stepper);

  // Capture Dark Aqua PNG of the card + full view if NV_KS_QA_DIR is set.
  const char *qa_dir = std::getenv("NV_KS_QA_DIR");
  NSView *card = find_native_controls_card(root);
  if (qa_dir != nullptr && *qa_dir != '\0') {
    NSString *dir = @(qa_dir);
    save_view_png(card ?: root, [dir stringByAppendingPathComponent:@"macos-native-controls-dark.png"]);

    // Switch Kitchen Sink to Light theme via its "Theme: Auto" button + Aqua window appearance.
    auto click_theme_toggle = [&]() {
      NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:root];
      for (NSView *tf in all_label_views(root)) {
        if ([text_of_view(tf) hasPrefix:@"Theme:"]) {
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
    save_view_png(find_native_controls_card(root) ?: root,
                  [dir stringByAppendingPathComponent:@"macos-native-controls-light.png"]);
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    click_theme_toggle();  // Light -> Dark
    [root layoutSubtreeIfNeeded];
  }

  // Re-acquire controls after any prop refresh and verify REAL AppKit actions mutate Rust state!
  pushBtn = nil;
  checkbox = nil;
  for (NSButton *b in views_of_class(root, [NSButton class])) {
    if ([b isKindOfClass:[NSPopUpButton class]]) continue;
    if ([b.title containsString:@"Native Action"]) pushBtn = b;
    else if (b.allowsMixedState) checkbox = b;
  }
  sw = views_of_class(root, [NSSwitch class]).firstObject;
  slider = views_of_class(root, [NSSlider class]).firstObject;
  popUp = views_of_class(root, [NSPopUpButton class]).firstObject;
  datePicker = nil;
  timePicker = nil;
  for (NSDatePicker *dp in views_of_class(root, [NSDatePicker class])) {
    if ((dp.datePickerElements & NSDatePickerElementFlagYearMonthDay) != 0) datePicker = dp;
    else if ((dp.datePickerElements & NSDatePickerElementFlagHourMinute) != 0) timePicker = dp;
  }
  segmented = views_of_class(root, [NSSegmentedControl class]).firstObject;
  colorWell = views_of_class(root, [NSColorWell class]).firstObject;
  stepper = views_of_class(root, [NSStepper class]).firstObject;
  detProg = nil;
  for (NSProgressIndicator *p in views_of_class(root, [NSProgressIndicator class])) {
    if (!p.indeterminate) detProg = p;
  }

  // 1. NativeButton action
  [pushBtn performClick:nil];
  pump_runloop(0.05);
  NSString *st = find_status_text(root);
  std::printf("After NativeButton click: %s\n", st.UTF8String);
  CHECK([st containsString:@"presses=1"]);
  CHECK([pushBtn.title isEqualToString:@"Native Action (1)"]);

  // 2. NativeSwitch action
  [sw performClick:nil];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSwitch click: %s\n", st.UTF8String);
  CHECK([st containsString:@"switch=off"]);
  CHECK(sw.state == NSControlStateValueOff);

  // 3. NativeCheckbox action (Indeterminate -> Checked -> Unchecked)
  CHECK(checkbox.state == NSControlStateValueMixed);
  [checkbox performClick:nil];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeCheckbox click 1: %s\n", st.UTF8String);
  CHECK([st containsString:@"checkbox=checked"]);
  CHECK(checkbox.state == NSControlStateValueOn);

  [checkbox performClick:nil];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeCheckbox click 2: %s\n", st.UTF8String);
  CHECK([st containsString:@"checkbox=unchecked"]);
  CHECK(checkbox.state == NSControlStateValueOff);

  // 4 & 5. NativeSlider action -> updates Slider + NativeProgress(det)
  slider.doubleValue = 75.0;
  [slider sendAction:slider.action to:slider.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSlider 75: %s\n", st.UTF8String);
  CHECK([st containsString:@"slider=75 commits=1 progress=75%"]);
  CHECK(std::fabs(detProg.doubleValue - 0.75) < 0.02);

  // 6. NativeSelect action -> pick index 1 ("Linux (GTK4 / Qt 6)")
  [popUp selectItemAtIndex:1];
  [popUp sendAction:popUp.action to:popUp.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSelect linux: %s\n", st.UTF8String);
  CHECK([st containsString:@"select=linux"]);
  CHECK(popUp.indexOfSelectedItem == 1);
  CHECK([popUp.title isEqualToString:@"Linux (GTK4 / Qt 6)"]);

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
  datePicker.dateValue = [utc dateFromComponents:dc];
  [datePicker sendAction:datePicker.action to:datePicker.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeDatePicker 2026-07-04: %s\n", st.UTF8String);
  CHECK([st containsString:@"date=2026-07-04"]);

  // 8. NativeSegmentedControl action -> verify 4 segments (4th disabled), pick index 2 ("Month")
  CHECK(segmented.segmentCount == 4);
  CHECK(segmented.selectedSegment == 0);
  CHECK(![segmented isEnabledForSegment:3]);
  segmented.selectedSegment = 2;
  [segmented sendAction:segmented.action to:segmented.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeSegmentedControl Month: %s\n", st.UTF8String);
  CHECK([st containsString:@"segment=month"]);
  CHECK(segmented.selectedSegment == 2);

  // 9. NativeColorPicker action -> verify initial Theme::LIGHT accent (#294dc2), then pick Emerald (#10b981)
  NSColor *initColor = [colorWell.color colorUsingColorSpace:[NSColorSpace sRGBColorSpace]];
  CHECK(initColor != nil);
  CHECK(std::fabs(initColor.redComponent - (0x29 / 255.0)) < (2.0 / 255.0));
  CHECK(std::fabs(initColor.greenComponent - (0x4D / 255.0)) < (2.0 / 255.0));
  CHECK(std::fabs(initColor.blueComponent - (0xC2 / 255.0)) < (2.0 / 255.0));
  colorWell.color = [NSColor colorWithSRGBRed:(16.0 / 255.0)
                                        green:(185.0 / 255.0)
                                         blue:(129.0 / 255.0)
                                        alpha:1.0];
  [colorWell sendAction:colorWell.action to:colorWell.target];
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
  timePicker.dateValue = [utc dateFromComponents:tc];
  [timePicker sendAction:timePicker.action to:timePicker.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeTimePicker 14:45: %s\n", st.UTF8String);
  CHECK([st containsString:@"time=14:45"]);

  // 11. NativeStepper action -> virtual delta +1 (3 -> 4) then -1 (4 -> 3)
  stepper.doubleValue = 1.0;
  [stepper sendAction:stepper.action to:stepper.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeStepper +1: %s\n", st.UTF8String);
  CHECK([st containsString:@"stepper=4 stepper_commits=1"]);

  stepper.doubleValue = -1.0;
  [stepper sendAction:stepper.action to:stepper.target];
  pump_runloop(0.05);
  st = find_status_text(root);
  std::printf("After NativeStepper -1: %s\n", st.UTF8String);
  CHECK([st containsString:@"stepper=3 stepper_commits=2"]);

  if (qa_dir != nullptr && *qa_dir != '\0') {
    save_view_png(find_native_controls_card(root) ?: root,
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
      std::printf("nv_macos_native_controls_test: NV_TEST_KITCHEN_SINK_DYLIB unset, skipping live dylib QA\n");
      return 0;
    }
    run_live_kitchen_sink_native_controls_qa(dylib);
    std::printf("nv_macos_native_controls_test: PASS\n");
  }
  return 0;
}
