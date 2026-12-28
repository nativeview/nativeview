// Real Rust dylib mounts (`kitchen-sink` + `studio`), Apple accessibility (`aria-current` /
// `aria-selected`), CALayer style dirty-gating, and VoiceOver bidirectional actions tests for
// `nv_macos_shell_test`.
#include <nv/macos_shell/testing/harness.hpp>
#import <nv/image/apple/plugin.h>
#import <nv/apple/keyboard_observer.h>
#import <nv/apple/paint_host_view.h>
#import <nv/apple/text_layout.h>
#import <nv/svg/apple/plugin.h>

@interface NvA11yWriteSpyView : NvAppleContainerView
@property (nonatomic, assign) NSUInteger labelWriteCount;
@property (nonatomic, assign) NSUInteger roleWriteCount;
@end

@implementation NvA11yWriteSpyView
- (void)setAccessibilityLabel:(NSString *)accessibilityLabel {
  _labelWriteCount += 1u;
  [super setAccessibilityLabel:accessibilityLabel];
}
- (void)setAccessibilityRole:(NSAccessibilityRole)accessibilityRole {
  _roleWriteCount += 1u;
  [super setAccessibilityRole:accessibilityRole];
}
@end

/// Minimal test app recording VoiceOver accessibility action dispatches.
struct A11yActionSpy {
  struct Rec {
    uint64_t table{0u};
    uint32_t event{0u};
    uint32_t node{0u};
    bool is_custom{false};
    std::string key;
    std::string custom_name;
    std::vector<uint8_t> custom_data;
  };
  static inline std::vector<Rec> log;
  static inline std::vector<uint8_t> frame_buf;

  static NvAppHandle create(uint32_t) { return reinterpret_cast<NvAppHandle>(1); }
  static void destroy(NvAppHandle) {}
  static NvBufferSlice render(NvAppHandle, uint64_t) {
    return NvBufferSlice{frame_buf.data(), frame_buf.size()};
  }
  static uint32_t dispatch(NvAppHandle, NvEventBatch batch) {
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      Rec r{ev.table, ev.event, ev.node, nv::host::is_custom_event(ev), "", "", {}};
      if (nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_KEY_DOWN) ||
          nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_KEY_UP)) {
        r.key = std::string(nv::host::event_key(ev, batch));
      } else if (r.is_custom) {
        r.custom_name = std::string(nv::host::event_custom_name(ev, batch));
        const auto bytes = nv::host::event_custom_data(ev, batch);
        r.custom_data.assign(bytes.begin(), bytes.end());
      }
      log.push_back(std::move(r));
    }
    return 0u;
  }
  static NvIntrinsicSize measure(NvAppHandle, NvSizeConstraints) { return NvIntrinsicSize{320.0f, 240.0f}; }
  static uint8_t hit_test(NvAppHandle, float, float, uint8_t) { return 0u; }
  static uint32_t set_props(NvAppHandle, const NvMapEntry *, uint32_t) { return 0u; }
  static NvEventBatch drain_emitted(NvAppHandle) { return NvEventBatch{}; }
  static const void *get_interface(uint32_t id) {
    static constexpr NvSurfaceApi kSurf{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    static constexpr NvLayoutApi kLayout{&measure, &hit_test};
    static constexpr NvComponentApi kComp{&set_props, &drain_emitted};
    if (id == NV_IFACE_SURFACE) return &kSurf;
    if (id == NV_IFACE_LAYOUT) return &kLayout;
    if (id == NV_IFACE_COMPONENT) return &kComp;
    return nullptr;
  }
};

void run_basic_runtime_a11y_tests() {
  NSError *err = nil;

  // 9. Real Rust apps (`check-all.sh`: kitchen-sink + studio `cdylib`s) mount, render text, and
  //    reload with state.
  for (const char *env : {"NV_TEST_KITCHEN_SINK_DYLIB", "NV_TEST_STUDIO_DYLIB"}) {
    const char *dylib = std::getenv(env);
    if (dylib == nullptr || *dylib == '\0') continue;
    RCTNvMacComponentView *real = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 768)];
    [real registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
    [real registerTablePlugin:nv::image::apple::make_image_view_component()];
    CHECK([real loadNvDylibAtPath:@(dylib) surfaceId:11u error:&err]);
    // Async apps (reactive tasks) render after a runtime wake, delivered through the main queue.
    for (int i = 0; i < 200 && real.nvNodeCount <= 10u; ++i) {
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
    }
    CHECK(real.nvNodeCount > 10u);
    NSUInteger labels = 0;
    for (NSView *field in label_views(real)) labels += text_view_string(field).length > 0 ? 1u : 0u;
    CHECK(labels > 0u);
    // No label's text exceeds the frame layout gave it, and no pill loses its background.
    const auto check_fit = [&](const char *section) {
      [real layoutSubtreeIfNeeded];
      NSArray<NSString *> *clipped = clipped_labels(real);
      for (NSString *c in clipped) std::fprintf(stderr, "  clipped label (%s, %s): %s\n", env, section, c.UTF8String);
      CHECK(clipped.count == 0u);
      CHECK(oversized_corner_radii(real) == 0u);
    };
    check_fit("initial");
    if (std::strcmp(env, "NV_TEST_KITCHEN_SINK_DYLIB") == 0) {
      // Vector Graphics section (the shell around it draws icons of its own): 36 `nv.svg` nodes (10 icons, 5 tones, 3 mixed, 2 tint,
      // 4 fill-rule, 3 curves, 6 sizes, 3 meet boxes), each a CoreGraphics view holding its
      // picture bytes.
      CHECK([real applyPropsDictionary:@{@"section" : @"vector"}]);
      NSArray *svgs = @[];
      for (int i = 0; i < 200 && svgs.count < 36u; ++i) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
        svgs = views_of_class(tagged_view(real, "section-vector"), [NvApplePaintHostView class]);
      }
      CHECK(svgs.count == 36u);
      NSUInteger icons = 0, meetWide = 0;
      for (NvApplePaintHostView *svg in svgs) {
        CHECK(svg.hasPaintPayload && svg.paintPayloadLength > 16u && svg.redrawCount >= 1u);
        icons += NSEqualSizes(svg.bounds.size, NSMakeSize(24, 24)) ? 1u : 0u;
        meetWide += NSEqualSizes(svg.bounds.size, NSMakeSize(168, 56)) ? 1u : 0u;
      }
      CHECK(icons == 11u && meetWide == 1u);  // 10 icons + the 24 pt size tile
      check_fit("vector");
      // Opt-in QA snapshot (same `NV_KS_QA_DIR` as the web E2E), drawn in-process.
      if (const char *qa = std::getenv("NV_KS_QA_DIR"); qa != nullptr && *qa != '\0') {
        NSBitmapImageRep *rep = [real bitmapImageRepForCachingDisplayInRect:real.bounds];
        [real cacheDisplayInRect:real.bounds toBitmapImageRep:rep];
        NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        CHECK([png writeToFile:[@(qa) stringByAppendingPathComponent:@"macos-vector.png"] atomically:YES]);
      }
      std::printf("  kitchen-sink vector section: %lu NvApplePaintHostView\n", static_cast<unsigned long>(svgs.count));
      // Edge-to-edge hosts (iOS) report the system bars as safe-area insets; the shell keeps its
      // text out of them (its toolbar's background still bleeds under the status bar).
      const NSEdgeInsets unsafe = NSEdgeInsetsMake(59.0, 44.0, 34.0, 44.0);
      nv::apple::WindowRecordSlot<NvSafeAreaInsets> safeArea;
      CHECK(safeArea.push(real.nvHost, NV_EVENT_WINDOW_SAFE_AREA_INSETS, {59.0f, 44.0f, 34.0f, 44.0f}));
      NSArray<NSString *> *unsafeLabels = labels_in_unsafe_area(real, unsafe);
      for (int i = 0; i < 200 && unsafeLabels.count > 0u; ++i) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
        [real layoutSubtreeIfNeeded];
        unsafeLabels = labels_in_unsafe_area(real, unsafe);
      }
      for (NSString *l in unsafeLabels) std::fprintf(stderr, "  label under a system bar: %s\n", l.UTF8String);
      CHECK(unsafeLabels.count == 0u);
      CHECK(safeArea.push(real.nvHost, NV_EVENT_WINDOW_SAFE_AREA_INSETS, {0.0f, 0.0f, 0.0f, 0.0f}));
    }
    const uint32_t before = real.nvNodeCount;
    CHECK([real reloadNvDylibAtPath:@(dylib) error:&err]);
    for (int i = 0; i < 200 && real.nvNodeCount < before; ++i) {
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
    }
    CHECK(real.nvNodeCount == before);
    std::printf("  real app %s: %u nodes, %lu labels\n", env, real.nvNodeCount, static_cast<unsigned long>(labels));
  }

  // 10. Apple accessibility: `aria-current` and `aria-selected` expose element + selected state,
  //     and clearing `aria-current` across frames clears both `accessibilitySelected` and element exposure.
  {
    NSView *v = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 80, 32)];
    nv::apple::NodeSemantics sem{};
    sem.role = nv::apple::A11yRole::Group;
    sem.current = NV_ARIA_CURRENT_PAGE;
    nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
    CHECK(v.accessibilityElement == YES);
    CHECK(v.accessibilitySelected == YES);

    // Frame 2: clear `current` -> accessibilitySelected clears back to NO and plain Group hides.
    sem.current.reset();
    nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
    CHECK(v.accessibilitySelected == NO);
    CHECK(v.accessibilityElement == NO);

    // Frame 3: explicit `selected = TRUE` without `current` exposes element + selected=YES;
    // `selected = FALSE` clears selected back to NO while staying exposed.
    sem.selected = NV_ARIA_TRI_STATE_TRUE;
    nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
    CHECK(v.accessibilityElement == YES);
    CHECK(v.accessibilitySelected == YES);

    sem.selected = NV_ARIA_TRI_STATE_FALSE;
    nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
    CHECK(v.accessibilityElement == YES);
    CHECK(v.accessibilitySelected == NO);

    // Frame 4: `expanded` exposes element, `accessibilityDisclosed`, and collapsed/expanded value;
    // clearing `expanded` resets cleanly.
    sem.selected.reset();
    sem.expanded = NV_ARIA_TRI_STATE_FALSE;
    nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
    CHECK(v.accessibilityElement == YES);
    CHECK(v.accessibilityDisclosed == NO);
    CHECK([v.accessibilityValue isEqual:@"collapsed"]);

    sem.expanded = NV_ARIA_TRI_STATE_TRUE;
    nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
    CHECK(v.accessibilityDisclosed == YES);
    CHECK([v.accessibilityValue isEqual:@"expanded"]);

    sem.expanded.reset();
    nv::apple::apply_node_accessibility(v, nv::apple::NodeKind::Container, sem);
    CHECK(v.accessibilityDisclosed == NO);
    CHECK(v.accessibilityValue == nil);

    // Frame 5: `live` region announces polite/assertive text changes, suppresses duplicates,
    // suppresses under hidden ancestors, and re-announces repeated text after hide or unmount reset.
    static std::vector<std::pair<std::string, bool>> announcements;
    announcements.clear();
    nv::apple::set_live_announcement_observer([](const char *msg, bool assertive) {
      announcements.emplace_back(msg != nullptr ? msg : "", assertive);
    });
    NSView *parent = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 120, 40)];
    NSView *liveView = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 120, 40)];
    [parent addSubview:liveView];
    nv::apple::NodeSemantics liveSem{};
    liveSem.role = nv::apple::A11yRole::Text;
    liveSem.live = NV_ARIA_LIVE_POLITE;
    liveSem.label = "April 2026";
    liveSem.has_explicit_label = true;
    nv::apple::apply_node_accessibility(liveView, nv::apple::NodeKind::Text, liveSem);
    CHECK(liveView.accessibilityElement == YES);
    CHECK(announcements.size() == 1u && announcements[0].first == "April 2026" && !announcements[0].second);

    // Repeated re-apply with identical text & politeness does not spam.
    nv::apple::apply_node_accessibility(liveView, nv::apple::NodeKind::Text, liveSem);
    CHECK(announcements.size() == 1u);

    // Text update announces; switching to assertive announces with high priority.
    liveSem.label = "May 2026";
    nv::apple::apply_node_accessibility(liveView, nv::apple::NodeKind::Text, liveSem);
    CHECK(announcements.size() == 2u && announcements[1].first == "May 2026" && !announcements[1].second);

    liveSem.live = NV_ARIA_LIVE_ASSERTIVE;
    liveSem.label = "Invalid email";
    nv::apple::apply_node_accessibility(liveView, nv::apple::NodeKind::Text, liveSem);
    CHECK(announcements.size() == 3u && announcements[2].first == "Invalid email" && announcements[2].second);

    // Hidden ancestor (`aria-hidden="true"`) suppresses announcements and resets tracked state,
    // so un-hiding with the same repeated value announces again.
    nv::apple::NodeSemantics hiddenParent{};
    hiddenParent.hidden = true;
    nv::apple::apply_node_accessibility(parent, nv::apple::NodeKind::Container, hiddenParent);
    liveSem.label = "Hidden error";
    nv::apple::apply_node_accessibility(liveView, nv::apple::NodeKind::Text, liveSem);
    CHECK(announcements.size() == 3u);

    hiddenParent.hidden = false;
    nv::apple::apply_node_accessibility(parent, nv::apple::NodeKind::Container, hiddenParent);
    liveSem.label = "Invalid email";
    nv::apple::apply_node_accessibility(liveView, nv::apple::NodeKind::Text, liveSem);
    CHECK(announcements.size() == 4u && announcements[3].first == "Invalid email" && announcements[3].second);

    // Unmount reset allows repeated value on remount.
    nv::apple::reset_live_announcement_tracking(liveView);
    nv::apple::apply_node_accessibility(liveView, nv::apple::NodeKind::Text, liveSem);
    CHECK(announcements.size() == 5u && announcements[4].first == "Invalid email" && announcements[4].second);

    nv::apple::set_live_announcement_observer(nullptr);
  }

  // 11. Apple layer style dirty-gating: opacity-only update keeps outline CGPath & layer colors intact.
  {
    CALayer *parent = [CALayer layer];
    CALayer *layer = [CALayer layer];
    layer.frame = CGRectMake(10, 10, 100, 50);
    [parent addSublayer:layer];
    nv::apple::NodeStyle st{};
    st.background_rgba = 0xFF336699u;
    st.border_rgba = 0xFF112233u;
    st.border_width = 2.0f;
    st.border_radius = 8.0f;
    st.outline_rgba = 0xFF0000FFu;
    st.outline_width = 2.0f;
    st.outline_offset = 2.0f;
    st.clips_children = true;
    st.visible = true;
    st.opacity = 1.0f;
    nv::apple::apply_common_layer_style(layer, st, CGSizeMake(100, 50));
    CAShapeLayer *outline = nil;
    for (CALayer *sub in parent.sublayers) {
      if ([sub isKindOfClass:[CAShapeLayer class]]) { outline = static_cast<CAShapeLayer *>(sub); break; }
    }
    CHECK(outline != nil);
    CGPathRef initialPath = outline.path;
    CGColorRef initialBg = layer.backgroundColor;
    CHECK(initialPath != nullptr);
    CHECK(initialBg != nullptr);

    // Opacity-only change must update layer + sibling outline opacity without recreating outline.path or bg color.
    st.opacity = 0.4f;
    nv::apple::apply_common_layer_style(layer, st, CGSizeMake(100, 50));
    CHECK(std::fabs(layer.opacity - 0.4f) < 1e-4f);
    CHECK(std::fabs(outline.opacity - 0.4f) < 1e-4f);
    CHECK(outline.path == initialPath);
    CHECK(layer.backgroundColor == initialBg);

    // Geometry change (box resize) updates outline.path.
    nv::apple::apply_common_layer_style(layer, st, CGSizeMake(140, 50));
    CHECK(outline.path != initialPath);
    nv::apple::remove_outline_layer(layer);

    // Unified private-API gate (`NV_ALLOW_PRIVATE_APIS`): disables CABackdropLayer cleanly at runtime.
    auto has_backdrop = [](CALayer *l) {
      for (CALayer *sub in l.sublayers) {
        if ([sub.name isEqualToString:@"nv.backdrop_filter"]) return true;
      }
      return false;
    };
    CALayer *bdHost = [CALayer layer];
    nv::apple::NodeStyle bdStyle;
    nv::host::FilterStage blur{};
    blur.kind = NV_FILTER_STAGE_BLUR;
    blur.f[0] = 8.0f;
    bdStyle.backdrop_filter.items[0] = blur;
    bdStyle.backdrop_filter.count = 1u;

    ::setenv("NV_ALLOW_PRIVATE_APIS", "0", 1);
    nv::apple::apply_layer_filters(bdHost, bdStyle, CGSizeMake(100, 50));
    CHECK(!has_backdrop(bdHost));

    ::unsetenv("NV_ALLOW_PRIVATE_APIS");
    nv::apple::apply_layer_filters(bdHost, bdStyle, CGSizeMake(120, 50));
    if (NSClassFromString(@"CABackdropLayer") != nil && NSClassFromString(@"CAFilter") != nil) {
      CHECK(has_backdrop(bdHost));
    }

    ::setenv("NV_ALLOW_PRIVATE_APIS", "0", 1);
    nv::apple::apply_layer_filters(bdHost, bdStyle, CGSizeMake(140, 50));
    CHECK(!has_backdrop(bdHost));
    ::unsetenv("NV_ALLOW_PRIVATE_APIS");
    nv::apple::apply_layer_filters(bdHost, nv::apple::NodeStyle{}, CGSizeMake(140, 50));
  }

  // 12. VoiceOver bidirectional actions on NvAppleContainerView (Press, ShowMenu, Increment, Decrement, Slider value, disabled guard).
  {
    A11yActionSpy::log.clear();
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    auto f32_bits = [](float f) {
      uint32_t b = 0u;
      std::memcpy(&b, &f, sizeof b);
      return b;
    };
    Nv02FrameBuilder b;
    b.declare_core_tables();
    b.create_nodes({1u, 2u, 3u, 4u, 5u});
    b.set_children(1u, {2u, 3u, 4u, 5u});
    const uint32_t btn = 2u, slider = 3u, disabled = 4u, sw = 5u;

    auto set_size = [&](uint32_t id, float w, float h) {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), id,
              set_field(lay, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(w)) |
                  set_field(lay, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(h)),
              lay);
    };
    set_size(btn, 100.0f, 40.0f);
    set_size(slider, 120.0f, 30.0f);
    set_size(disabled, 80.0f, 30.0f);
    set_size(sw, 60.0f, 30.0f);

    std::array<uint32_t, NV_TABLE_ACCESSIBILITY_WORDS> a11y{};
    std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), btn, set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON), a11y);
    b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), btn, NV_TABLE_ACCESSIBILITY_LABEL.word, "Run");

    std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), slider,
            set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_SLIDER) |
                set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_MIN, f32_bits(0.0f)) |
                set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_MAX, f32_bits(100.0f)) |
                set_field(a11y, NV_TABLE_ACCESSIBILITY_VALUE_NOW, f32_bits(40.0f)),
            a11y);
    b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), slider, NV_TABLE_ACCESSIBILITY_LABEL.word, "Volume");

    std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), disabled, set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON), a11y);
    b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), disabled, NV_TABLE_ACCESSIBILITY_LABEL.word, "Disabled");

    std::copy(std::begin(NV_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NV_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
    b.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), sw,
            set_field(a11y, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_SWITCH) |
                set_field(a11y, NV_TABLE_ACCESSIBILITY_CHECKED, NV_ARIA_TRI_STATE_TRUE),
            a11y);
    b.set_string(slot(NV_TABLE_ACCESSIBILITY_KEY), sw, NV_TABLE_ACCESSIBILITY_LABEL.word, "Dark mode");

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    inter[NV_TABLE_INTERACTION_EVENTS_WORD] = 1u << NV_INTERACTION_EVENT_PRESS;
    b.patch(slot(NV_TABLE_INTERACTION_KEY), btn, 1u << NV_TABLE_INTERACTION_EVENTS_WORD, inter);
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    inter[NV_TABLE_INTERACTION_EVENTS_WORD] = 1u << NV_INTERACTION_EVENT_PRESS;
    b.patch(slot(NV_TABLE_INTERACTION_KEY), disabled,
            (1u << NV_TABLE_INTERACTION_EVENTS_WORD) | set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u),
            inter);
    A11yActionSpy::frame_buf = b.finish();

    RCTNvMacComponentView *sv = make_view();
    CHECK([sv attachNvInterface:&A11yActionSpy::get_interface surfaceId:1u]);
    NSView *btnView = [sv nativeViewForNodeId:btn];
    NSView *sliderView = [sv nativeViewForNodeId:slider];
    NSView *disView = [sv nativeViewForNodeId:disabled];
    NSView *swView = [sv nativeViewForNodeId:sw];
    CHECK(btnView != nil && sliderView != nil && disView != nil && swView != nil);
    CHECK([sliderView.accessibilityRole isEqualToString:NSAccessibilitySliderRole]);
    CHECK([sliderView.accessibilityMinValue isEqual:@0.0f]);
    CHECK([sliderView.accessibilityMaxValue isEqual:@100.0f]);
    CHECK([sliderView.accessibilityValue isEqual:@40.0f]);
    CHECK([swView.accessibilitySubrole isEqualToString:NSAccessibilitySwitchSubrole]);
    CHECK([swView.accessibilityValue isEqual:@1]);

    // Verify custom plugin accessibilitySubrole is never clobbered on non-Switch nodes.
    NSView *pluginView = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 40, 20)];
    pluginView.accessibilitySubrole = NSAccessibilitySearchFieldSubrole;
    nv::apple::NodeSemantics textSem{};
    textSem.role = nv::apple::A11yRole::TextBox;
    nv::apple::apply_node_accessibility(pluginView, nv::apple::NodeKind::Container, textSem);
    CHECK([pluginView.accessibilitySubrole isEqualToString:NSAccessibilitySearchFieldSubrole]);

    CHECK([btnView accessibilityPerformPress]);
    CHECK([btnView accessibilityPerformShowMenu]);
    CHECK([sliderView accessibilityPerformIncrement]);
    CHECK([sliderView accessibilityPerformDecrement]);
    [sliderView setAccessibilityValue:@72.5];
    CHECK(![disView accessibilityPerformPress]);
    CHECK(![disView accessibilityPerformShowMenu]);

    bool saw_press = false, saw_menu = false, saw_inc = false, saw_dec = false, saw_num = false, saw_disabled = false;
    for (const auto &r : A11yActionSpy::log) {
      if (r.node == disabled) saw_disabled = true;
      if (r.node == btn && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_PRESS) saw_press = true;
      if (r.node == btn && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_CONTEXT_MENU) saw_menu = true;
      if (r.node == slider && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_KEY_DOWN && r.key == "ArrowRight") saw_inc = true;
      if (r.node == slider && r.table == NV_TABLE_INTERACTION_KEY && r.event == NV_INTERACTION_EVENT_KEY_DOWN && r.key == "ArrowLeft") saw_dec = true;
      if (r.node == slider && r.is_custom && r.custom_name == "setnumericvalue" && r.custom_data.size() == 8u) {
        double v = 0.0;
        std::memcpy(&v, r.custom_data.data(), sizeof(v));
        if (std::fabs(v - 72.5) < 1e-6) saw_num = true;
      }
    }
    CHECK(saw_press && saw_menu && saw_inc && saw_dec && saw_num && !saw_disabled);
  }

  // 13. `updateSurfaceWidth:height:scaleFactor:` is a no-op when viewport is unchanged.
  {
    RCTNvMacComponentView *vpView = make_view();
    CHECK([vpView attachNvInterface:&A11yActionSpy::get_interface surfaceId:1u]);
    [vpView.nvHost updateSurfaceWidth:640.0f height:480.0f scaleFactor:2.0f];
    __block NSUInteger frames = 0u;
    vpView.nvHost.onBeforeFrame = ^{ ++frames; };
    for (int i = 0; i < 8; ++i) {
      [vpView.nvHost updateSurfaceWidth:640.0f height:480.0f scaleFactor:2.0f];
    }
    [vpView.nvHost updateSurfaceWidth:640.0004f height:480.0004f scaleFactor:2.0f];
    CHECK(frames == 0u);
    [vpView.nvHost updateSurfaceWidth:641.0f height:480.0f scaleFactor:2.0f];
    CHECK(frames == 1u);
    [vpView.nvHost updateSurfaceWidth:641.0f height:480.0f scaleFactor:1.0f];
    CHECK(frames == 2u);
    vpView.nvHost.onBeforeFrame = nil;
    [vpView teardownNvSession];
  }

  // 14. `native_paragraph_measure` min-content probing must not pollute `SharedLayoutCache` with
  //     per-word entries or evict cached full paragraphs.
  {
    [NvAppleTextLayout clearSharedCache];
    [NvAppleTextLayout resetCacheStats];
    nv::apple::TextSpec spec{};
    spec.font_size = 14.0f;
    NSAttributedString *cachedPara = nv::apple::attributed_text("Full paragraph that must stay cached.", spec);
    NvAppleTextLayout *orig = [NvAppleTextLayout cachedLayoutForText:cachedPara width:300.0 maxLines:0u];
    CHECK(orig != nil);
    uint64_t hitsBefore = 0u, missesBefore = 0u;
    NSUInteger entriesBefore = 0u;
    [NvAppleTextLayout getCacheStatsHits:&hitsBefore misses:&missesBefore entries:&entriesBefore];
    CHECK(entriesBefore == 1u);

    std::string manyWords;
    for (int i = 0; i < 60; ++i) {
      if (i > 0) manyWords.push_back(' ');
      manyWords += "uniqueWord" + std::to_string(i);
    }
    NvTextRun run{};
    run.text_off = 0u;
    run.text_len = static_cast<uint32_t>(manyWords.size());
    run.node_id = 1u;
    run.color = 0xFF000000u;
    run.font_size = 14.0f;
    run.font_weight = 400u;
    NvTextParagraphView pv{};
    pv.run_count = 1u;
    pv.text = NvStrSlice{reinterpret_cast<const uint8_t *>(manyWords.data()), manyWords.size()};
    pv.runs = &run;
    float minW = 0.0f, minH = 0.0f;
    nv::apple::native_paragraph_measure(nullptr, &pv, 0.0f, &minW, &minH);
    CHECK(minW > 0.0f && minH > 0.0f);

    uint64_t hitsMid = 0u, missesMid = 0u;
    NSUInteger entriesMid = 0u;
    [NvAppleTextLayout getCacheStatsHits:&hitsMid misses:&missesMid entries:&entriesMid];
    // At most the full paragraph itself may be inserted; none of the 60 individual words.
    CHECK(entriesMid <= entriesBefore + 1u);

    NvAppleTextLayout *again = [NvAppleTextLayout cachedLayoutForText:cachedPara width:300.0 maxLines:0u];
    uint64_t hitsAfter = 0u, missesAfter = 0u;
    [NvAppleTextLayout getCacheStatsHits:&hitsAfter misses:&missesAfter entries:nullptr];
    CHECK(again == orig && hitsAfter == hitsMid + 1u);
  }

  // 15. `apply_node_accessibility` diff cache skips redundant AppKit accessibility writes.
  {
    NvA11yWriteSpyView *spy = [[NvA11yWriteSpyView alloc] initWithFrame:NSMakeRect(0, 0, 100, 40)];
    nv::apple::NodeSemantics sem{};
    sem.role = nv::apple::A11yRole::Button;
    sem.label = "Save";
    sem.has_explicit_label = true;
    nv::apple::apply_node_accessibility(spy, nv::apple::NodeKind::Container, sem);
    CHECK(spy.labelWriteCount == 1u && spy.roleWriteCount == 1u);

    for (int i = 0; i < 5; ++i) {
      nv::apple::apply_node_accessibility(spy, nv::apple::NodeKind::Container, sem);
    }
    CHECK(spy.labelWriteCount == 1u && spy.roleWriteCount == 1u);

    sem.label = "Saved";
    nv::apple::apply_node_accessibility(spy, nv::apple::NodeKind::Container, sem);
    CHECK(spy.labelWriteCount == 2u && spy.roleWriteCount == 2u);

    nv::apple::clear_node_accessibility_cache(spy);
    nv::apple::apply_node_accessibility(spy, nv::apple::NodeKind::Container, sem);
    CHECK(spy.labelWriteCount == 3u && spy.roleWriteCount == 3u);
  }

  // 16. List & ListItem set-position semantics on AppKit + UIKit decision/value helper.
  {
    NSView *listView = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 200, 100)];
    nv::apple::NodeSemantics listSem{};
    listSem.role = nv::apple::A11yRole::List;
    listSem.list_item_count = 3u;
    nv::apple::apply_node_accessibility(listView, nv::apple::NodeKind::Container, listSem);
    CHECK(listView.accessibilityRowCount == 3);

    NSView *itemView = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 200, 30)];
    nv::apple::NodeSemantics itemSem{};
    itemSem.role = nv::apple::A11yRole::ListItem;
    itemSem.label = "Second item";
    itemSem.has_children = true;
    itemSem.pos_in_set = 2u;
    itemSem.set_size = 3u;
    nv::apple::apply_node_accessibility(itemView, nv::apple::NodeKind::Container, itemSem);
    CHECK(itemView.accessibilityIndex == 1);
    CHECK(NSEqualRanges(itemView.accessibilityRowIndexRange, NSMakeRange(1u, 1u)));
    nv::apple::reset_node_accessibility_for_recycle(itemView);
    CHECK(itemView.accessibilityIndex == 0);
    CHECK(NSEqualRanges(itemView.accessibilityRowIndexRange, NSMakeRange(0u, 0u)));

    // UIKit: non-focusable `<li>` with marker + text subviews becomes an element and formats "X of Y".
    CHECK(nv::apple::uikit_list_item_is_element(itemSem, false));
    CHECK(nv::apple::format_uikit_list_item_value(itemSem, "") == "2 of 3");
    CHECK(nv::apple::format_uikit_list_item_value(itemSem, "expanded") == "expanded, 2 of 3");
    // UIKit: `<li>` containing interactive control or nested list stays a container.
    CHECK(!nv::apple::uikit_list_item_is_element(itemSem, true));
  }

  // 17. `key_shortcuts` exposes via AppKit `accessibilityHelp` without clobbering author `hint`.
  {
    NSView *btn = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 120, 36)];
    nv::apple::NodeSemantics sem{};
    sem.role = nv::apple::A11yRole::Button;
    sem.label = "Search";
    sem.has_explicit_label = true;
    sem.key_shortcuts = "Meta+K";
    nv::apple::apply_node_accessibility(btn, nv::apple::NodeKind::Container, sem);
    CHECK([btn.accessibilityLabel isEqualToString:@"Search"]);
    CHECK([btn.accessibilityHelp isEqualToString:@"Shortcut: Meta+K"]);

    // Combining author hint and key_shortcuts keeps both intact.
    sem.hint = "Open command palette";
    nv::apple::apply_node_accessibility(btn, nv::apple::NodeKind::Container, sem);
    CHECK([btn.accessibilityHelp isEqualToString:@"Open command palette, Shortcut: Meta+K"]);

    // Clearing key_shortcuts restores plain author hint.
    sem.key_shortcuts.clear();
    nv::apple::apply_node_accessibility(btn, nv::apple::NodeKind::Container, sem);
    CHECK([btn.accessibilityHelp isEqualToString:@"Open command palette"]);

    // Plain Group with only key_shortcuts is still exposed as an element.
    NSView *grp = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 80, 30)];
    nv::apple::NodeSemantics grpSem{};
    grpSem.role = nv::apple::A11yRole::Group;
    grpSem.key_shortcuts = "Shift+?";
    nv::apple::apply_node_accessibility(grp, nv::apple::NodeKind::Container, grpSem);
    CHECK(grp.accessibilityElement == YES);
    CHECK([grp.accessibilityHelp isEqualToString:@"Shortcut: Shift+?"]);

    // WAI-ARIA §5.2.8.1: `aria-keyshortcuts` defeats `role="presentation"`.
    nv::host::NodeData presNode{};
    presNode.a11y.present = true;
    presNode.a11y.role = static_cast<uint8_t>(NV_ARIA_ROLE_PRESENTATION);
    CHECK(nv::host::is_effective_presentation(presNode));
    presNode.a11y.key_shortcuts = "Shift+?";
    CHECK(nv::host::presentational_role_conflict(presNode));
    CHECK(!nv::host::is_effective_presentation(presNode));
  }
}
